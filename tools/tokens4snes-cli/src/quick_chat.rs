//! Controller-only, read-only quick tools for the chat keyboard.
use super::{key_at, script};
use crate::{chat_font, emu, flag_path, rombuild, scratch::Scratch, sfc};
use std::{fmt::Write, path::Path};

#[path = "quick_cards.rs"]
mod cards;
#[path = "quick_math.rs"]
mod math;
pub(crate) use cards::install;

const ARITHMETIC: &str = include_str!("../../../test/assist/quick-math.tsv");
const LOOKUP: &str = include_str!("../../../test/assist/quick-search.tsv");
const CHAT: &str = include_str!("../../../test/assist/chat-pad.tsv");

#[derive(Debug, Default)]
struct Answer {
    kind: u8,
    card: u8,
    receipt: [u8; 7],
    mask: u64,
    text: String,
}

impl Answer {
    fn resolve(deck: &[cards::Card<'_>], request: &str) -> Self {
        if let Some(calc) = math::parse(request) {
            let kind = if calc.receipt[0] == 4 && calc.receipt[2] == 0 {
                2
            } else {
                1
            };
            return Self {
                kind,
                receipt: calc.receipt,
                text: calc.text,
                ..Self::default()
            };
        }
        let mask = cards::search(deck, request);
        if mask.count_ones() != 1 {
            return Self {
                kind: 4,
                mask,
                ..Self::default()
            };
        }
        let n = mask.trailing_zeros() as usize;
        Self {
            kind: 3,
            card: (n + 1) as u8,
            mask,
            text: deck[n].answer.into(),
            ..Self::default()
        }
    }
    fn heading(&self) -> String {
        match self.kind {
            0 => cards::LABELS[1].into(),
            1 | 2 => cards::LABELS[2].into(),
            3 => format!("REFERENCE CARD {:02}", self.card),
            _ => cards::LABELS[4].into(),
        }
    }
    fn proof(&self, ram: &[u8], request: &str) -> Result<(), String> {
        if ram.len() < 0x531
            || ram[0x24] as usize != request.len()
            || ram[0x440..0x440 + request.len()] != cards::tiles(request)?[..request.len()]
        {
            return Err(format!("wrong quick draft {request:?}"));
        }
        if ram[0x527] != self.kind
            || ram[0x528] != self.card
            || ram[0x520..0x527] != self.receipt
            || ram[0x529..0x531] != self.mask.to_le_bytes()
            || ram[0x500..0x51e] != cards::tiles(&self.text)?
        {
            return Err(format!(
                "quick result differs on {request:?}: expected {self:?}, got receipt {:?}, text {:?}",
                &ram[0x520..0x531],
                &ram[0x500..0x51e]
            ));
        }
        Ok(())
    }
    fn picture(&self, frame: &emu::EmuFrame, request: &str) -> Result<(), String> {
        use crate::chat_desk::{Page, check_pose, color, compare};
        check_pose(frame, 0)?;
        let image = emu::crop_black(frame);
        if (image.width, image.height) != (256, 224) {
            return Err("bad quick framebuffer".into());
        }
        let heading = self.heading();
        let content = if self.text.is_empty() {
            cards::LABELS[5]
        } else {
            &self.text
        };
        for (row, line) in [
            (3, request),
            (19, cards::LABELS[0]),
            (21, &heading),
            (23, content),
            (25, cards::LABELS[6]),
        ] {
            for (i, cell) in cards::tiles(line)?.into_iter().enumerate() {
                let glyph = chat_font::rows(cell).ok_or("missing quick glyph")?;
                for (y, bits) in glyph.into_iter().enumerate() {
                    for dx in 0..8 {
                        let (x, y) = ((1 + i) * 8 + dx, 8 * row + y);
                        let px = image.rgb[y * 256 + x];
                        let expected = if bits & (0x80 >> dx) == 0 {
                            color(Page::Tools, x, y)
                        } else if row == 21 {
                            0x129f
                        } else {
                            0x433d
                        };
                        compare(x, y, expected, &px)
                            .map_err(|e| format!("quick screen for {request:?}: {e}"))?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn recorded_division(frame: &emu::EmuFrame) -> Result<(), String> {
    let answer = Answer {
        kind: 1,
        text: "3 R 1".into(),
        ..Answer::default()
    };
    answer.picture(frame, "SEVEN DIVIDED BY TWO")
}

fn replay(
    core: &Path,
    rom: &[u8],
    request: &str,
    answer: &Answer,
    capture: Option<&Path>,
) -> Result<u32, String> {
    let mut keys = script(request, 40)?;
    // The final pad event is normally Start. X invokes the independent tools.
    *keys.last_mut().ok_or("empty quick script")? = 1 << 9;
    let press = keys.len() as u32 * 12;
    keys.push(1); // B deletes one letter after the result.
    let mut fields: Vec<_> = (press..=press + 8).collect();
    fields.push(press + 22);
    let mut ready = None;
    let mut captured = None;
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| key_at(&keys, f),
        &fields,
        0x531,
        |run| {
            let ram = run.wram_prefix(0x531)?;
            let frame = run.frame.as_ref().ok_or("missing quick framebuffer")?;
            if run.frames == press || run.frames == press + 22 {
                let draft = if run.frames == press {
                    request
                } else {
                    &request[..request.len() - 1]
                };
                Answer::default().proof(ram, draft)?;
                return Answer::default().picture(frame, draft);
            }
            if run.frames == press + 8 || ready.is_some() {
                answer.proof(ram, request)?;
                answer.picture(frame, request)?;
            } else if answer.proof(ram, request).is_err() || answer.picture(frame, request).is_err()
            {
                return Ok(());
            }
            ready.get_or_insert(run.frames - press);
            if capture.is_some() && run.frames == press + 8 {
                captured = Some(emu::encode_png(&emu::crop_black(frame))?);
            }
            Ok(())
        },
    )?;
    if let Some(out) = capture {
        rombuild::publish_file(out, &captured.ok_or("quick frame was not captured")?, false)?;
    }
    ready.ok_or_else(|| "no verified quick response".into())
}

fn examples<'a>(
    raw: &'a str,
    deck: &[cards::Card<'_>],
    search: bool,
) -> Result<Vec<(&'a str, Answer)>, String> {
    let mut rows = Vec::new();
    for row in raw.lines() {
        let (request, expected) = row.split_once('\t').ok_or("invalid quick example")?;
        script(request, 40)?;
        let answer = Answer::resolve(deck, request);
        let actual = match answer.kind {
            1 | 2 if !search => answer.text.as_str(),
            3 if search => deck[answer.card as usize - 1].id,
            4 => "?",
            _ => return Err(format!("unexpected quick route for {request:?}")),
        };
        if actual != expected {
            return Err(format!(
                "quick label mismatch {request:?}: {actual} vs {expected}"
            ));
        }
        rows.push((request, answer));
    }
    Ok(rows)
}

fn shortcuts(core: &Path, rom: &[u8], deck: &[cards::Card<'_>]) -> Result<(), String> {
    let (l, r, y, x) = (1 << 10, 1 << 11, 1 << 1, 1 << 9);
    let keys = [l, y, x, l | r, r, r, y, x, r, y, x];
    let fields = [44, 56, 104, 140];
    emu::drive_pad_checkpoints(
        core,
        rom,
        |f| key_at(&keys, f),
        &fields,
        0x531,
        |run| {
            let (draft, result) = match run.frames {
                44 | 140 => ("MARS", Answer::resolve(deck, "MARS")),
                56 => ("", Answer::default()),
                104 => ("SIX TIMES NINE", Answer::resolve(deck, "SIX TIMES NINE")),
                _ => return Err("unexpected starter checkpoint".into()),
            };
            result.proof(run.wram_prefix(0x531)?, draft)?;
            result.picture(run.frame.as_ref().ok_or("missing starter screen")?, draft)
        },
    )?;
    Ok(())
}

pub(super) fn synthetic(rom: &[u8], core: &Path) -> Result<String, String> {
    let deck = cards::cards()?;
    shortcuts(core, rom, &deck)?;
    for request in [
        "NINETY NINE TIMES NINETY NINE",
        "SEVEN DIVIDED BY TWO",
        "ONE MINUS TWO",
        "ZERO DIVIDED BY ZERO",
        "MARS RED",
        "COMPASS NEEDLE",
        "OCEAN",
        "NOT MERCURY",
    ] {
        replay(core, rom, request, &Answer::resolve(&deck, request), None)?;
    }
    Ok(format!(
        "T0 quick tools: starters, clear, 8 controller results, pixels and edits matched. ROM {}",
        sfc::sha256_hex(rom)
    ))
}

// A parity check can pass on an unhelpful result. Score its label separately
// and only after the full controller replay succeeds.
fn card_score(
    raw: &str,
    deck: &[cards::Card<'_>],
    mut verify: impl FnMut(&str, &Answer) -> Result<(), String>,
) -> Result<String, String> {
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::new();
    for line in raw.lines() {
        let (request, target) = line
            .split_once('\t')
            .ok_or("expected request and card ID or ?")?;
        script(request, 40)?;
        if !seen.insert(request) || request.trim() != request || request.contains("  ") {
            return Err(format!("duplicate or noncanonical request {request:?}"));
        }
        if target != "?" && !deck.iter().any(|c| c.id == target) {
            return Err(format!("unknown card {target:?}"));
        }
        let answer = Answer::resolve(deck, request);
        if !matches!(answer.kind, 3 | 4) {
            return Err(format!("calculator request in card probes: {request:?}"));
        }
        rows.push((request, target, answer));
    }
    if !(1..=256).contains(&rows.len()) {
        return Err("expected 1 to 256 card probes".into());
    }
    let mut known = 0;
    let mut exact = 0;
    let mut wrong = 0;
    let mut unsupported = 0;
    let mut rejected = 0;
    for (request, target, answer) in rows {
        verify(request, &answer)?;
        if target == "?" {
            unsupported += 1;
            rejected += usize::from(answer.kind == 4);
        } else {
            known += 1;
            if answer.kind == 3 {
                if deck[usize::from(answer.card) - 1].id == target {
                    exact += 1;
                } else {
                    wrong += 1;
                }
            }
        }
    }
    Ok(format!(
        "Supported {known}, exact {exact}, wrong card {wrong}, declined {}. Unsupported {unsupported}, declined {rejected}, false answers {}.",
        known - exact - wrong,
        unsupported - rejected
    ))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("quick-check needs --core")?;
    let request = crate::flag_value(args, "--request").map(|s| s.to_ascii_uppercase());
    let capture = flag_path(args, "--capture");
    if capture
        .as_ref()
        .is_some_and(|p| request.is_none() || p.extension().and_then(|x| x.to_str()) != Some("png"))
    {
        return Err("quick capture needs --request and a .png path".into());
    }
    let scratch = Scratch::new("quick-check")?;
    let (rom, _, model, _) = crate::chat_v1::verify_image(repo, args, scratch.path())?;
    let deck = cards::cards()?;
    let mut out = format!(
        "T0 quick tool parity on {}. Chat checkpoint {model}, ROM {}. X uses the calculator and index only.\n",
        core.display(),
        sfc::sha256_hex(&rom)
    );
    let mut gaps = Vec::new();
    let mut verify = |request: &str, answer: &Answer| -> Result<(), String> {
        let fields = replay(&core, &rom, request, answer, capture.as_deref())?;
        gaps.push(fields);
        writeln!(
            out,
            "{request:?} {} {:?} receipt {:?}, {fields} fields from X",
            answer.heading(),
            answer.text,
            answer.receipt
        )
        .unwrap();
        Ok(())
    };
    if let Some(path) = flag_path(args, "--card-probes") {
        let data = sfc::read_capped(&path, 64 * 1024)?;
        let raw = std::str::from_utf8(&data).map_err(|_| "card probes need UTF-8")?;
        let score = card_score(raw, &deck, verify)?;
        writeln!(out, "Card probes {}. {score}", sfc::sha256_hex(&data)).unwrap();
        return Ok(out);
    }
    if let Some(request) = request {
        verify(&request, &Answer::resolve(&deck, &request))?;
        return Ok(out);
    }
    shortcuts(&core, &rom, &deck)?;
    let mut stats = Vec::new();
    for (raw, search) in [(ARITHMETIC, false), (LOOKUP, true)] {
        let rows = examples(raw, &deck, search)?;
        let accepted = rows.iter().filter(|(_, a)| a.kind != 4).count();
        stats.push((accepted, rows.len() - accepted));
        for (request, answer) in rows {
            verify(request, &answer)?;
        }
    }
    let mut hits = 0;
    let mut answered = 0;
    for line in CHAT.lines() {
        let mut parts = line.split('\t');
        let (Some(_), Some(request), Some(words), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err("bad chat panel".into());
        };
        let answer = Answer::resolve(&deck, request);
        verify(request, &answer)?;
        answered += usize::from(answer.kind != 4);
        hits += usize::from(
            answer
                .text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| words.split('|').any(|t| t.eq_ignore_ascii_case(w))),
        );
    }
    let n = CHAT.lines().count();
    gaps.sort_unstable();
    writeln!(out,"{} native replays, arithmetic {} results (including zero-divisor notices) and {} refusals, search {} cards and {} refusals. Chat panel {answered}/{n} answered, {hits}/{n} keyword hits. T0 verified fields from X {}..{} including display, excluding entry.",gaps.len(),stats[0].0,stats[0].1,stats[1].0,stats[1].1,gaps[0],gaps[gaps.len()-1]).unwrap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_labels_measure_coverage_independently_of_parity() {
        let deck = cards::cards().unwrap();
        let panel = include_str!("../../../test/assist/quick-questions.tsv");
        let mut calls = 0;
        let score = card_score(panel, &deck, |_, _| {
            calls += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(calls, 64);
        assert_eq!(
            score,
            "Supported 32, exact 6, wrong card 0, declined 26. Unsupported 32, declined 32, false answers 0."
        );
        let labels = "MARS\tvenus\nVENUS\t?";
        assert_eq!(
            card_score(labels, &deck, |_, _| Ok(())).unwrap(),
            "Supported 1, exact 0, wrong card 1, declined 0. Unsupported 1, declined 0, false answers 1."
        );
        assert!(card_score(labels, &deck, |_, _| Err("bad core".into())).is_err());
        for bad in [
            "",
            "MARS",
            "MARS\tno",
            "MARS\t?\nMARS\tmars",
            "ONE PLUS TWO\t?",
            "A  B\t?",
            " HI\t?",
        ] {
            assert!(card_score(bad, &deck, |_, _| panic!("invalid panel reached core")).is_err());
        }
    }

    #[test]
    fn fixtures_pin_every_card_and_keep_unknowns() {
        let deck = cards::cards().unwrap();
        let search = examples(LOOKUP, &deck, true).unwrap();
        assert_eq!(search.len(), 82);
        assert_eq!(search.iter().filter(|(_, a)| a.kind == 4).count(), 18);
        assert_eq!(
            search
                .iter()
                .filter(|(_, a)| a.kind == 3)
                .fold(0u64, |m, (_, a)| m | a.mask),
            u64::MAX
        );
        assert_eq!(examples(ARITHMETIC, &deck, false).unwrap().len(), 40);
        assert!(examples("MARS\twrong", &deck, true).is_err());
        assert!(examples("MARS\tmars", &deck, false).is_err());
        assert!(examples("HELLO", &deck, true).is_err());
    }

    #[test]
    fn full_receipt_required_even_if_answer_text_matches() {
        let deck = cards::cards().unwrap();
        for request in [
            "MARS",
            "COMPASS NEEDLE",
            "TWO TIMES TWO",
            "NINE DIVIDED BY ZERO",
            "OCEAN",
            "UNLISTED",
        ] {
            let a = Answer::resolve(&deck, request);
            let mut ram = vec![0; 0x531];
            ram[0x24] = request.len() as u8;
            ram[0x440..0x45e].copy_from_slice(&cards::tiles(request).unwrap());
            ram[0x500..0x51e].copy_from_slice(&cards::tiles(&a.text).unwrap());
            ram[0x520..0x527].copy_from_slice(&a.receipt);
            ram[0x527] = a.kind;
            ram[0x528] = a.card;
            ram[0x529..].copy_from_slice(&a.mask.to_le_bytes());
            a.proof(&ram, request).unwrap();
            for i in [0x24, 0x440, 0x502, 0x520, 0x527, 0x528, 0x530] {
                ram[i] ^= 1;
                assert!(a.proof(&ram, request).is_err());
                ram[i] ^= 1;
            }
        }
    }
}
