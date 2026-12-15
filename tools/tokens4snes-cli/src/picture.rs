//! Learn both SNES palette-index bits of each postcard cell from text features.
use crate::{emu, flag_path, flag_value, rombuild, scene_tiles, sfc};
use std::path::Path;

const PRINTS: &str = include_str!("../../../test/painter/prints.txt");
const MARKER: &[u8] = b"TOKENS4SNES-PICTURE\0";
const CELLS: usize = 16 * 12;

fn features(prompt: &str) -> Vec<usize> {
    let mut previous = 0u8;
    let mut ids = vec![0]; // Intercept.
    for byte in prompt.bytes().map(|b| b.to_ascii_lowercase()) {
        ids.push(usize::from((previous.wrapping_mul(3) ^ byte) & 63));
        previous = byte;
    }
    ids
}

fn score(row: &[i8], input: &[usize]) -> i16 {
    input.iter().map(|&i| i16::from(row[i])).sum()
}

// The two labels select complete, original SNES CGRAM palettes.
pub(crate) const INKS: [[u16; 4]; 2] = [
    [0x571c, 0x3e5b, 0x35ac, 0x18c7],
    [0x732c, 0x6627, 0x48e5, 0x2463],
];

// An explicit caption convention lets the shape decoder keep every subject byte.
const LIGHT_SUFFIXES: [&str; 6] = [
    " at dawn",
    " at dusk",
    " in sunlight",
    " in moonlight",
    " in amber light",
    " in blue light",
];

fn subject_text(prompt: &str) -> &str {
    for suffix in LIGHT_SUFFIXES {
        if let Some(subject_len) = prompt.len().checked_sub(suffix.len())
            && subject_len > 0
            && prompt.as_bytes()[subject_len..].eq_ignore_ascii_case(suffix.as_bytes())
        {
            return &prompt[..subject_len];
        }
    }
    prompt
}

fn fit_lighting() -> [i8; 64] {
    let mut row = [0i8; 64];
    for _ in 0..32 {
        let mut misses = 0;
        for subject in ["a ferry", "the forest", "a cottage", "a bird"] {
            for (light, cool) in [
                ("at dawn", false),
                ("in sunlight", false),
                ("in amber light", false),
                ("at dusk", true),
                ("in moonlight", true),
                ("in blue light", true),
            ] {
                let input = features(&format!("{subject} {light}"));
                if (score(&row, &input) >= 0) != cool {
                    for id in input {
                        row[id] = row[id].saturating_add(if cool { 1 } else { -1 });
                    }
                    misses += 1;
                }
            }
        }
        if misses == 0 {
            break;
        }
    }
    row
}

#[derive(Debug, PartialEq)]
struct ShapeModel {
    rows: Vec<i8>,
    ordered: bool,
}

fn shape_features(prompt: &str, ordered: bool) -> Vec<usize> {
    let mut ids = features(prompt);
    if ordered {
        // Keep the intercept and first half. Fold the second half into a
        // different set of bins using the same 64 signed weights per row.
        let second = 1 + prompt.len().div_ceil(2);
        for id in &mut ids[second..] { *id ^= 32; }
    }
    ids
}

fn fit(prints: &str, augment: bool) -> Result<ShapeModel, String> {
    fit_encoding(prints, augment, false)
}

fn fit_encoding(prints: &str, augment: bool, ordered: bool) -> Result<ShapeModel, String> {
    let mut samples = Vec::new();
    let normalized = prints.replace("\r\n", "\n");
    for (prompt, cells) in print_examples(&normalized)? {
        samples.push((shape_features(prompt, ordered), cells.clone()));
        if augment {
            for light in ["at dawn", "at dusk", "in sunlight", "in moonlight"] {
                samples.push((shape_features(&format!("{prompt} {light}"), ordered), cells.clone()));
            }
        }
    }
    let mut weights = vec![0i8; CELLS * 2 * 64];
    for _ in 0..16 {
        let mut misses = 0;
        for (input, cells) in &samples {
            for (index, row) in weights.as_chunks_mut::<64>().0.iter_mut().enumerate() {
                let bit = (cells[index / 2] >> (index % 2)) & 1;
                if u8::from(score(row, input) >= 0) != bit {
                    let delta = if bit == 1 { 1 } else { -1 };
                    for &id in input {
                        row[id] = row[id].saturating_add(delta);
                    }
                    misses += 1;
                }
            }
        }
        if misses == 0 {
            break;
        }
    }
    Ok(ShapeModel { rows: weights, ordered })
}

fn decode(weights: &ShapeModel, prompt: &str) -> Vec<u8> {
    let input = shape_features(prompt, weights.ordered);
    weights.rows
        .as_chunks::<128>()
        .0
        .iter()
        .map(|row| {
            u8::from(score(&row[..64], &input) >= 0)
                | (u8::from(score(&row[64..], &input) >= 0) << 1)
        })
        .collect()
}

// The cartridge takes the first interior ASCII conjunction after removing lighting.
fn postcard(weights: &ShapeModel, prompt: &str) -> Vec<u8> {
    let subject = subject_text(prompt);
    let split =
        subject.as_bytes().windows(5).enumerate().find(|(i, word)| {
            *i > 0 && *i + 5 < subject.len() && word.eq_ignore_ascii_case(b" and ")
        });
    let Some((at, _)) = split else {
        return decode(weights, subject);
    };
    let left = decode(weights, &subject[..at]);
    let right = decode(weights, &subject[at + 5..]);
    let mut cells = Vec::with_capacity(CELLS);
    for (a, b) in left
        .as_chunks::<16>()
        .0
        .iter()
        .zip(right.as_chunks::<16>().0)
    {
        cells.extend_from_slice(&a[4..12]);
        cells.extend_from_slice(&b[4..12]);
    }
    cells
}

fn pack_rows(weights: &[i8]) -> Result<(Vec<[i8; 64]>, Vec<u8>), String> {
    let mut rows: Vec<[i8; 64]> = Vec::new();
    let mut slots = Vec::new();
    for row in weights.as_chunks::<64>().0 {
        let index = match rows.iter().position(|existing| existing == row) {
            Some(i) => i,
            None => {
                rows.push(*row);
                rows.len() - 1
            }
        };
        slots
            .push(u8::try_from(index).map_err(|_| "picture exceeds 256 distinct classifier rows")?);
    }
    Ok((rows, slots))
}

fn image(repo: &Path, prompt: &str, weights: &ShapeModel, turn: bool, probe: bool) -> Result<Vec<u8>, String> {
    if prompt.trim().is_empty() || prompt.len() > 64 || prompt.contains('\0') {
        return Err("picture needs a nonempty prompt up to 64 UTF-8 bytes".into());
    }
    let (rows, slots) = pack_rows(&weights.rows)?;
    let mut size = format!(
        "PICTURE_ROWS = {}\n.macro emit_light_suffixes\n",
        rows.len()
    );
    for suffix in LIGHT_SUFFIXES {
        size.push_str(&format!(".byte {}, \"{}\"\n", suffix.len(), suffix));
    }
    size.push_str(".byte 0\n.endmacro\n");
    let mut flags = Vec::new();
    if weights.ordered { flags.push("ORDERED_SHAPE=1"); }
    if turn { flags.push("POSTCARD_TURN=1"); }
    if probe { flags.push("TURN_PROBE=1"); }
    let mut rom = rombuild::diagnostic_with_include(
        repo,
        "bench_picture.s",
        &flags,
        MARKER,
        Some(("picture_size.inc", &size)),
    )?;
    let at = rom
        .windows(MARKER.len())
        .position(|s| s == MARKER)
        .ok_or("missing picture slot")?
        + MARKER.len();
    let slot = &mut rom[at..at + 65];
    slot.fill(0);
    slot[..prompt.len()].copy_from_slice(prompt.as_bytes());
    rom[at + 65..at + 65 + slots.len()].copy_from_slice(&slots);
    for (to, &from) in rom[at + 65 + slots.len()..]
        .iter_mut()
        .zip(rows.iter().flatten())
    {
        *to = (i16::from(from) + 128) as u8;
    }
    let lighting_offset = at + 65 + slots.len() + rows.len() * 64;
    for (to, weight) in rom[lighting_offset..].iter_mut().zip(fit_lighting()) {
        *to = (i16::from(weight) + 128) as u8;
    }
    let font_offset = lighting_offset + 64;
    for (index, glyph) in scene_tiles::lettering().iter().enumerate() {
        rom[font_offset + index * 16..font_offset + (index + 1) * 16].copy_from_slice(glyph);
    }
    crate::rune::install(&mut rom)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    sfc::BoardProfile::PostcardHarbor.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let prompt = flag_value(args, "--prompt").unwrap_or_else(|| "a little sailboat".into());
    let custom = if args.iter().any(|s| s == "--prints") {
        let path = flag_path(args, "--prints").ok_or("--prints needs a training file")?;
        Some(read_prints(&path)?)
    } else {
        None
    };
    let prints = custom.as_deref().unwrap_or(PRINTS);
    let weights = fit_encoding(prints, false, args.iter().any(|a| a == "--ordered-features"))?;
    let turn = args.iter().any(|s| s == "--turntable");
    let rom = image(repo, &prompt, &weights, turn, false)?;
    let training = sfc::sha256_hex(prints.as_bytes());
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/picture.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!(
            "{} picture ROM {}, training SHA-256 {training}",
            out.display(),
            sfc::sha256_hex(&rom)
        ));
    }
    let core = flag_path(args, "--core").ok_or("picture suite requires --core")?;
    let result = emu::drive(&core, &rom, None, 90, false, None)?;
    let cells = postcard(&weights, &prompt);
    let buttons = |f| match f {
        16..=20 | 78..=83 => 1 << 3, // Start opens the editor and later prints.
        28..=32 => 1 << 2,           // Select clears the supplied prompt.
        40..=44 => 1 << 7,           // Right chooses B.
        50..=54 | 68..=72 => 1 << 8, // Two separate presses; erase the first.
        60..=64 => 1,
        _ => 0,
    };
    let edited = emu::drive_pad(&core, &rom, None, 96, buttons)?;
    if edited.wram.get(0x700..0x702) != Some(b"B\0")
        || edited.wram.get(0x500..0x500 + CELLS) != Some(&decode(&weights, "B"))
    {
        return Err(format!(
            "pad-edited print differs, draft {:?}",
            edited.wram.get(0x700..0x704)
        ));
    }
    if result.wram.get(0x10) != Some(&1) || result.wram.get(0x500..0x500 + CELLS) != Some(&cells) {
        return Err("native picture cells differ from integer model".into());
    }
    // Start or B on an empty caption leaves the editor and shows a note.
    for refused in [1 << 3, 1] {
        let empty = emu::drive_pad(&core, &rom, None, 60, |f| match f {
            16..=20 => 1 << 3,
            28..=32 => 1 << 2,
            40..=44 => refused,
            _ => 0,
        })?;
        if empty.wram.get(0x34..0x36) != Some(&[0, 0]) {
            return Err("an empty caption left the editor".into());
        }
        check_layout(
            &emu::crop_black(empty.frame.as_ref().ok_or("missing empty editor")?),
            None,
            u8::from(score(&fit_lighting(), &features(&prompt)) >= 0),
            &editor_labels(b"", Some(b"THE CAPTION IS EMPTY")),
        )?;
    }
    let frame = emu::crop_black(result.frame.as_ref().ok_or("missing picture frame")?);
    if (frame.width, frame.height) != (256, 224) {
        return Err(format!(
            "unexpected picture size {} by {}",
            frame.width, frame.height
        ));
    }
    let cool = |text| u8::from(score(&fit_lighting(), &features(text)) >= 0);
    if edited.wram.get(0x36) != Some(&cool("B")) || result.wram.get(0x36) != Some(&cool(&prompt)) {
        return Err("native lighting differs from host".into());
    }
    check_view(&frame, &cells, cool(&prompt), turn)?;
    let draft = emu::drive_pad(&core, &rom, None, 24, buttons)?;
    let editor = emu::crop_black(draft.frame.as_ref().ok_or("missing caption editor")?);
    check_layout(&editor, None, cool(&prompt), &editor_labels(prompt.as_bytes(), None))?;
    if let Some(path) = flag_path(args, "--scribe-capture") {
        scene_tiles::publish_capture(&editor, &path)?;
    }
    gallery_replay(&core, &rom, &weights, &prompt, turn)?;
    if turn {
        turntable::check(repo, &core, &rom, &weights, &prompt, args)?;
    }
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&frame, &path)?;
    }
    let turn_receipt = if turn { "; five Mode 7 angles, input, restored editor and guarded multiplier passed" } else { "" };
    Ok(format!(
        "{}: {:?}, 192 predicted cells and all 57344 displayed pixels matched; training SHA-256 {training}; three-card gallery, cold boot and interrupted-save recovery passed; ROM {}; cell SHA-256 {}{turn_receipt}",
        core.display(),
        prompt,
        sfc::sha256_hex(&rom),
        sfc::sha256_hex(&cells)
    ))
}

#[path = "picture_turn.rs"]
mod turntable;

fn check_view(frame: &emu::RgbImage, cells: &[u8], cool: u8, turn: bool) -> Result<(), String> {
    check_status(frame, cells, cool, turn.then_some(b"A POSTCARD TURNTABLE".as_slice()))
}

/// The print fills tile rows 2 to 25. The status line sits on row 1 and the
/// controls on row 26, both from column 2 inside the CRT safe area.
fn check_status(frame: &emu::RgbImage, cells: &[u8], cool: u8, status: Option<&[u8]>) -> Result<(), String> {
    let mut labels = vec![(26, 2, VIEW_HINT)];
    if let Some(text) = status { labels.push((1, 2, text)); }
    check_display(frame, cells, cool, &labels)
}

/// Editor lettering from column 2. A caption wraps every 28 letters.
fn editor_labels<'a>(draft: &'a [u8], note: Option<&'a [u8]>) -> Vec<(usize, usize, &'a [u8])> {
    let mut labels: Vec<(usize, usize, &[u8])> = vec![
        (4, 2, b"POSTCARD HARBOR"),
        (8, 2, b"YOUR PROMPT"),
        (15, 2, b"LETTER"),
        (15, 10, b"A"),
        (18, 2, b"LEFT RIGHT   CHOOSE LETTER"),
        (20, 2, b"A WRITE   B ERASE"),
        (22, 2, b"SELECT CLEAR   START PRINT"),
    ];
    labels.extend(draft.chunks(28).zip(10..).map(|(line, row)| (row, 2, line)));
    labels.extend(note.map(|text| (24, 2, text)));
    labels
}

const VIEW_HINT: &[u8] = b"START EDIT X SAVE Y GALLERY";

fn check_display(
    frame: &emu::RgbImage,
    cells: &[u8],
    cool: u8,
    labels: &[(usize, usize, &[u8])],
) -> Result<(), String> {
    check_layout(frame, Some(cells), cool, labels)
}

fn check_layout(
    frame: &emu::RgbImage,
    cells: Option<&[u8]>,
    cool: u8,
    labels: &[(usize, usize, &[u8])],
) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) || cells.is_some_and(|c| c.len() != 192) {
        return Err("invalid postcard dimensions".into());
    }
    let font = scene_tiles::lettering();
    let colors = INKS[usize::from(cool)];
    let length: usize = labels
        .iter()
        .filter(|(row, _, _)| (10..=12).contains(row))
        .map(|(_, _, text)| text.len())
        .sum();
    let pose = if length == 0 { 0 } else { 1 + length % 2 };
    for y in 0..224 {
        for x in 0..256 {
            let ink = if let Some(cells) = cells
                && (16..208).contains(&y)
            {
                cells[(y - 16) / 16 * 16 + x / 16]
            } else if let Some(ch) = labels.iter().find_map(|(row, col, text)| {
                let at = (y / 8 * 32 + x / 8).checked_sub(row * 32 + col)?;
                text.get(at).copied()
            }) {
                let ch = ch.to_ascii_uppercase();
                u8::from(
                    ch.is_ascii_uppercase()
                        && font[(ch - b'A' + 1) as usize][(y % 8) * 2] & (128 >> (x % 8)) != 0,
                ) * 3
            } else {
                0
            };
            let color = if cells.is_none() {
                crate::rune::color(pose, x, y).unwrap_or(colors[ink as usize])
            } else {
                colors[ink as usize]
            };
            let pixel = frame.rgb[y * 256 + x];
            for (i, channel) in pixel.into_iter().enumerate() {
                let expected = (((color >> (i * 5)) & 31) * 255 / 31) as u8;
                if expected.abs_diff(channel) > 8 {
                    return Err(format!(
                        "picture color mismatch at {x},{y}: expected ink {ink}, got {pixel:?}"
                    ));
                }
            }
        }
    }
    Ok(())
}

#[path = "picture_gallery.rs"]
mod gallery;
#[path = "picture_pad.rs"]
pub(crate) mod pad;
use gallery::gallery_replay;

/// Macro-average over the inks actually present, so matching paper alone
/// cannot win a picture comparison by covering a large blank border.
fn ink_recall(target: &[u8], output: &[u8]) -> f64 {
    let mut total = [0u16; 4];
    let mut correct = [0u16; 4];
    for (&t, &o) in target.iter().zip(output) {
        total[t as usize] += 1;
        correct[t as usize] += u16::from(t == o);
    }
    let present = total.iter().filter(|&&n| n > 0).count();
    total
        .iter()
        .zip(correct)
        .filter(|(n, _)| **n > 0)
        .map(|(&n, c)| f64::from(c) / f64::from(n))
        .sum::<f64>()
        / present as f64
}

fn parse_grid(text: &str) -> Result<Vec<u8>, String> {
    if text.lines().count() != 12 || text.lines().any(|line| line.len() != 16) {
        return Err("expected a 16 by 12 original print".into());
    }
    text.lines()
        .flat_map(str::bytes)
        .map(|b| {
            b".o+#"
                .iter()
                .position(|&c| c == b)
                .map(|i| i as u8)
                .ok_or_else(|| "unknown palette ink".to_owned())
        })
        .collect()
}

fn retrieve<'a>(library: &'a [(&str, Vec<u8>)], caption: &str, ordered: bool) -> &'a [u8] {
    // Strong cheap control: retrieve an original print by cosine similarity
    // of the same hashed text features. Earlier training examples break ties.
    let counts = |sentence: &str| {
        let mut bins = [0.0f64; 64];
        for i in shape_features(sentence, ordered) {
            bins[i] += 1.0;
        }
        let norm = bins.iter().map(|v| v * v).sum::<f64>().sqrt();
        bins.map(|v| v / norm)
    };
    let query = counts(caption);
    let mut nearest = &library[0].1;
    let mut best = f64::NEG_INFINITY;
    for (text, grid) in library {
        let similarity = query
            .iter()
            .zip(counts(text))
            .map(|(a, b)| a * b)
            .sum::<f64>();
        if similarity > best {
            best = similarity;
            nearest = grid;
        }
    }
    nearest
}

fn read_prints(path: &Path) -> Result<String, String> {
    let bytes = sfc::read_capped(path, 64 * 1024)?;
    String::from_utf8(bytes).map_err(|_| "picture file must be UTF-8".into())
}

fn print_examples(text: &str) -> Result<Vec<(&str, Vec<u8>)>, String> {
    let mut examples = Vec::new();
    for print in text.trim_end().split("\n\n") {
        let (captions, raster) = print.split_once('\n').ok_or("missing raster")?;
        let cells = parse_grid(raster)?;
        for caption in captions.split('|') {
            if caption.trim().is_empty()
                || caption.len() > 64
                || caption.chars().any(char::is_control)
            {
                return Err("captions need 1 to 64 UTF-8 bytes without control characters".into());
            }
            if examples.len() == 256 {
                return Err("picture files support at most 256 caption samples".into());
            }
            examples.push((caption, cells.clone()));
        }
    }
    Ok(examples)
}

fn compare_custom(train: &str, held: &str, ordered: bool) -> Result<String, String> {
    use std::collections::BTreeSet;
    use std::fmt::Write;
    let train_lf = train.replace("\r\n", "\n");
    let held_lf = held.replace("\r\n", "\n");
    let library = print_examples(&train_lf)?;
    let probes = print_examples(&held_lf)?;
    let mut seen: BTreeSet<_> = library
        .iter()
        .map(|(text, _)| text.to_ascii_lowercase())
        .collect();
    let weights = fit_encoding(train, false, ordered)?;
    let (rows, _) = pack_rows(&weights.rows)?;
    let mut report = format!(
        "Custom picture comparison, host integer, {} features; {} stock rows ({} weight bytes), training SHA-256 {}, evaluation SHA-256 {}.\n",
        if ordered { "two-half" } else { "bag" },
        rows.len(),
        rows.len() * 64,
        sfc::sha256_hex(train.as_bytes()),
        sfc::sha256_hex(held.as_bytes())
    );
    for (caption, target) in probes {
        if !seen.insert(caption.to_ascii_lowercase()) {
            return Err(format!(
                "evaluation repeats a training or evaluation caption: {caption:?}"
            ));
        }
        let known = library.iter().any(|(_, grid)| *grid == target);
        let print = postcard(&weights, caption);
        let nearest = retrieve(&library, caption, ordered);
        let best_existing = library.iter()
            .map(|(_, grid)| ink_recall(&target, grid))
            .fold(0.0, f64::max);
        let copied = library.iter().any(|(_, grid)| *grid == print);
        writeln!(
            report,
            "{caption:?}, {} target: learned {:.3}, nearest {:.3}, paper {:.3}; best entire training drawing {best_existing:.3}, output seen in training {copied}; cells {}",
            if known { "training-image" } else { "new-image" },
            ink_recall(&target, &print),
            ink_recall(&target, nearest),
            ink_recall(&target, &[0; CELLS]),
            sfc::sha256_hex(&print)
        )
        .unwrap();
    }
    Ok(report)
}

pub(crate) fn evaluate(args: &[String]) -> Result<String, String> {
    if !args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--prints" | "--held-out"))
    {
        if args.iter().any(|a| a == "--ordered-features") {
            return Err("ordered picture study requires training and held-out prints".into());
        }
        return study();
    }
    let train = flag_path(args, "--prints").ok_or("custom study needs --prints")?;
    let held = flag_path(args, "--held-out").ok_or("custom study needs --held-out")?;
    compare_custom(&read_prints(&train)?, &read_prints(&held)?, args.iter().any(|a| a == "--ordered-features"))
}

pub(crate) fn study() -> Result<String, String> {
    use std::fmt::Write;
    let trained = fit(PRINTS, false)?;
    let mut library = Vec::new();
    let mut originals = Vec::new();
    for record in PRINTS.trim().split("\n\n") {
        let (captions, grid) = record.split_once('\n').ok_or("missing scene")?;
        let cells = parse_grid(grid)?;
        originals.push((
            captions
                .split('|')
                .next()
                .ok_or("missing subject caption")?,
            cells.clone(),
        ));
        for caption in captions.split('|') {
            library.push((caption, cells.clone()));
        }
    }
    let mut report = String::from(
        "Picture study v1, host integer. Per-ink recall averages paper and each visible ink equally.\n",
    );
    let paraphrases = [
        "the sail on my boat",
        "a fir in the snow",
        "the whale in the water",
        "a roof on a cottage",
    ];
    let mut cases: Vec<_> = paraphrases
        .iter()
        .zip(PRINTS.trim().split("\n\n"))
        .map(|(&caption, record)| {
            Ok((
                "paraphrase",
                caption,
                parse_grid(record.split_once('\n').ok_or("missing scene")?.1)?,
            ))
        })
        .collect::<Result<_, String>>()?;
    for record in include_str!("../../../test/painter/unseen.txt")
        .trim()
        .split("\n\n")
    {
        let (caption, grid) = record.split_once('\n').ok_or("missing unseen scene")?;
        cases.push(("unseen", caption, parse_grid(grid)?));
    }
    let augmented = fit(PRINTS, true)?;
    for (group, caption, target) in cases {
        let nearest = retrieve(&library, caption, false);
        let generated = decode(&trained, caption);
        writeln!(
            report,
            "{group} {caption:?}: learned {:.3}, nearest {:.3}, paper {:.3}, lighting-augmented {:.3}, output {}",
            ink_recall(&target, &generated),
            ink_recall(&target, nearest),
            ink_recall(&target, &[0; CELLS]),
            ink_recall(&target, &decode(&augmented, caption)),
            sfc::sha256_hex(&generated)
        )
        .unwrap();
    }
    // Light-only edits have identical target geometry. Score the visible
    // foreground separately so that preserving blank paper cannot mask drift.
    for (label, weights) in [
        ("full-caption", &trained),
        ("augmented", &augmented),
        ("subject-only", &trained),
    ] {
        let mut exact = 0;
        let mut intersection = 0;
        let mut union = 0;
        for subject in ["a bell", "my sailboat", "the moth"] {
            for (from, to) in [("at dawn", "at dusk"), ("in sunlight", "in moonlight")] {
                let predict = |p: &str| {
                    decode(
                        weights,
                        if label == "subject-only" {
                            subject_text(p)
                        } else {
                            p
                        },
                    )
                };
                let a = predict(&format!("{subject} {from}"));
                let b = predict(&format!("{subject} {to}"));
                for (&left, right) in a.iter().zip(b) {
                    exact += usize::from(left == right);
                    intersection += usize::from(left != 0 && right != 0);
                    union += usize::from(left != 0 || right != 0);
                }
            }
        }
        writeln!(report, "lighting edits {label}: {exact}/1152 unchanged ink indices, foreground intersection/union {intersection}/{union}").unwrap();
    }
    // All ordered pairs of different training subjects. No training image
    // contains a pair. Compare target crops, not just distinct output hashes.
    let mut whole_correct = 0;
    let mut panel_correct = 0;
    let mut total = 0;
    for (i, (left, a)) in originals.iter().enumerate() {
        for (j, (right, b)) in originals.iter().enumerate() {
            if i == j {
                continue;
            }
            let prompt = format!("{left} and {right}");
            let whole = decode(&trained, &prompt);
            let panels = postcard(&trained, &prompt);
            for pos in 0..CELLS {
                let x = pos % 16;
                let source = if x < 8 { a } else { b };
                let target = source[pos - x + 4 + x % 8];
                whole_correct += usize::from(whole[pos] == target);
                panel_correct += usize::from(panels[pos] == target);
                total += 1;
            }
        }
    }
    let pairs = total / CELLS;
    writeln!(report, "{pairs} ordered subject pairs: single decoder {whole_correct}/{total} intended ink indices, two panels {panel_correct}/{total}").unwrap();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_last_picture_row_fits_the_cartridge_byte_index() {
        let mut rows = vec![0i8; 257 * 64];
        for (i, row) in rows.as_chunks_mut::<64>().0.iter_mut().enumerate() {
            let [lo, hi] = (i as u16).to_le_bytes();
            row[0] = lo as i8;
            row[1] = hi as i8;
        }
        assert_eq!(pack_rows(&rows[..256 * 64]).unwrap().1.last(), Some(&255));
        assert!(pack_rows(&rows).is_err());
    }

    #[test]
    fn custom_study_separates_repeated_captions_from_familiar_drawings() {
        let train = include_str!("../../../test/painter/wharf.txt");
        let held = include_str!("../../../test/painter/wharf-eval.txt");
        let report = compare_custom(train, held, false).unwrap();
        assert_eq!(report.matches("training-image target").count(), 2);
        assert_eq!(report.matches("new-image target").count(), 1);
        assert!(
            compare_custom(
                train,
                &held.replace("a lantern on the quay", "A HARBOR LANTERN"), false
            )
            .is_err()
        );
        assert!(compare_custom(train, &format!("{held}\n{held}"), false).is_err());
    }

    #[test]
    fn flag_order_changes_the_native_shape_features() {
        let train = include_str!("../../../test/painter/signal-flags.txt");
        let held = print_examples(include_str!("../../../test/painter/signal-flags-eval.txt")).unwrap();
        let ordinary = fit(train, false).unwrap();
        let ordered = fit_encoding(train, false, true).unwrap();
        assert_eq!(held.len(), 8);
        let mut improved = 0;
        for quartet in held.as_chunks::<4>().0 {
            for (first, second) in [(0, 2), (1, 3)] {
                let (a, ref target_a) = quartet[first];
                let (b, ref target_b) = quartet[second];
                assert_ne!(target_a, target_b);
                assert_eq!(decode(&ordinary, a), decode(&ordinary, b));
                assert_ne!(decode(&ordered, a), decode(&ordered, b));
                for (caption, target) in [(a, target_a), (b, target_b)] {
                    if ink_recall(target, &decode(&ordered, caption)) > ink_recall(target, &decode(&ordinary, caption)) {
                        improved += 1;
                    }
                }
            }
        }
        assert_eq!(improved, 8);
    }

    #[test]
    fn gatehouse_outputs_recombine_seen_parts() {
        let train = include_str!("../../../test/painter/gatehouses.txt");
        let held = include_str!("../../../test/painter/gatehouses-eval.txt");
        let weights = fit(train, false).unwrap();
        let library = print_examples(train).unwrap();
        let probes = print_examples(held).unwrap();
        assert_eq!((library.len(), probes.len()), (12, 6));
        let mut wins = 0;
        for (caption, target) in probes {
            let prediction = postcard(&weights, caption);
            assert!(library.iter().all(|(_, drawing)| *drawing != target && *drawing != prediction));
            if library.iter().all(|(_, drawing)| ink_recall(&target, &prediction) > ink_recall(&target, drawing)) {
                wins += 1;
            }
        }
        assert_eq!(wins, 4);
    }

    #[test]
    fn a_maker_can_train_two_new_prints_for_the_same_decoder() {
        let prints = include_str!("../../../test/painter/wharf.txt");
        let weights = fit(prints, false).unwrap();
        assert_eq!(weights, fit(&prints.replace('\n', "\r\n"), false).unwrap());
        for record in prints.trim_end().split("\n\n") {
            let (captions, grid) = record.split_once('\n').unwrap();
            let expected = parse_grid(grid).unwrap();
            for prompt in captions.split('|') {
                assert_eq!(decode(&weights, prompt), expected, "{prompt}");
            }
        }
        let grid = prints
            .split_once('\n')
            .unwrap()
            .1
            .split("\n\n")
            .next()
            .unwrap();
        for captions in [
            String::new(),
            "lamp|".into(),
            "x".repeat(65),
            "a|".repeat(257),
        ] {
            assert!(fit(&format!("{captions}\n{grid}"), false).is_err());
        }
    }

    #[test]
    fn only_terminal_lighting_phrases_leave_the_shape_input() {
        for suffix in LIGHT_SUFFIXES {
            assert_eq!(
                subject_text(&format!("灯{}", suffix.to_ascii_uppercase())),
                "灯"
            );
            assert_eq!(subject_text(suffix), suffix);
        }
        for text in [
            "a dawn bird",
            "at dusk",
            "moonlight over a lake",
            "a lake at dusk!",
        ] {
            assert_eq!(subject_text(text), text);
        }
    }

    #[test]
    fn lighting_transfers_to_held_out_subjects() {
        let row = fit_lighting();
        for subject in ["a bell", "my sailboat", "the moth"] {
            for (light, expected) in [
                ("at dawn", false),
                ("at dusk", true),
                ("in sunlight", false),
                ("in moonlight", true),
            ] {
                let prompt = format!("{subject} {light}");
                assert_eq!(score(&row, &features(&prompt)) >= 0, expected, "{prompt}");
            }
        }
    }

    #[test]
    fn composition_reverses_distinct_panels_and_preserves_single_subjects() {
        let w = fit(PRINTS, false).unwrap();
        let ab = postcard(&w, "a sailboat and a pine tree at dusk");
        let ba = postcard(&w, "A PINE TREE AND A SAILBOAT at dawn");
        assert_ne!(ab, ba);
        for (a, b) in ab.as_chunks::<16>().0.iter().zip(ba.as_chunks::<16>().0) {
            assert_eq!(a[..8], b[8..]);
            assert_eq!(a[8..], b[..8]);
        }
        for text in ["sand", " and a bell", "a bell and ", "灯"] {
            assert_eq!(postcard(&w, text), decode(&w, text));
        }
    }

    #[test]
    fn fits_original_prints_and_uses_prompt_content() {
        let weights = fit(PRINTS, false).unwrap();
        let mut correct = 0;
        let mut total = 0;
        for print in PRINTS.trim().split("\n\n") {
            let (captions, image) = print.split_once('\n').unwrap();
            let target: Vec<_> = image
                .lines()
                .flat_map(str::bytes)
                .map(|b| b".o+#".iter().position(|&p| p == b).unwrap() as u8)
                .collect();
            for prompt in captions.split('|') {
                correct += decode(&weights, prompt)
                    .iter()
                    .zip(&target)
                    .filter(|(a, b)| a == b)
                    .count();
                total += CELLS;
            }
        }
        assert!(correct * 100 >= total * 98, "{correct}/{total}");
        assert_eq!(
            decode(&weights, "A PINE TREE"),
            decode(&weights, "a pine tree")
        );
        assert_ne!(
            decode(&weights, "a pine tree"),
            decode(&weights, "a whale at sea")
        );
    }
}
