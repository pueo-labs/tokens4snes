//! Console bench for A Good Measure. Every route runs the real cartridge in
//! a libretro core. The writer's recipe, page list and compiled song are
//! compared byte for byte with the Rust reference, the panel text is read
//! back from the picture, and the sung melody is found in the PCM.
use super::song::{self, Idea, Stage};
use super::{art, band, ram, words, TEXT_INKS};
use crate::{emu, flag_path, scene_tiles};
use std::path::{Path, PathBuf};

// libretro joypad bits.
const Y: u16 = 1 << 1;
const SELECT: u16 = 1 << 2;
const START: u16 = 1 << 3;
const UP: u16 = 1 << 4;
const DOWN: u16 = 1 << 5;
const LEFT: u16 = 1 << 6;
const RIGHT: u16 = 1 << 7;
const A: u16 = 1 << 8;
const X: u16 = 1 << 9;
const R: u16 = 1 << 11;

#[path = "measure_tape.rs"]
mod tape;

const FIRST_SEED: u16 = 0xace1;
/// Fields between observations of a route.
const STRIDE: u32 = 6;
/// Fields per second on an NTSC console.
const FIELD_HZ: f64 = 60.0988;

const PAGE_NAMES: [&str; 9] = [
    "TOPIC",
    "TITLE",
    "KEY AND FEEL",
    "CHORDS",
    "MELODY AND LICK",
    "WORDS TO THE TUNE",
    "READ IT BACK",
    "READ IT BACK",
    "TAKE IT OUTSIDE",
];
const FIX_NAMES: [&str; 4] = ["VERSE 1 RHYME MISSED", "VERSE 2 RHYME MISSED", "CHORUS RHYME MISSED", "BRIDGE RHYME MISSED"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ink {
    Cream,
    Gold,
    Dusk,
}

/// One panel row: text from column 2, the ink, and how many leading
/// characters are gold.
struct Row {
    row: usize,
    text: String,
    ink: Ink,
}

fn row(row: usize, text: impl Into<String>, ink: Ink) -> Row {
    Row { row, text: text.into(), ink }
}

fn line_text(r: &[u8], local: u8) -> String {
    words::syllables(words::TOPICS[usize::from(r[song::R_TOPIC])].lines[usize::from(local)]).0
}

fn title(r: &[u8]) -> &'static str {
    words::TOPICS[usize::from(r[song::R_TOPIC])].titles[usize::from(r[song::R_TITLE])]
}

fn chord_names(r: &[u8], prog: u8) -> String {
    song::PROGRESSIONS[usize::from(prog)]
        .iter()
        .map(|c| song::chord_name(r[song::R_KEY], song::Chord(c.0, c.1), r[song::R_FEEL]) + " ")
        .collect()
}

/// The rows a notebook page shows, computed independently of the cartridge.
fn page_rows(r: &[u8], stages: &[Stage], page: usize) -> Vec<Row> {
    use song::*;
    let code = stages[page].code()[0];
    let name = PAGE_NAMES[usize::from(if code >= 16 { 6 } else { code })];
    let topic = &words::TOPICS[usize::from(r[R_TOPIC])];
    let mut rows = vec![
        row(20, format!("PAGE {}  {name}", page + 1), Ink::Cream),
        row(25, "X IDEA  SELECT SONGS  R COZY", Ink::Cream),
        row(26, "RULE WRITER   MODEL OFF", Ink::Dusk),
    ];
    let (a, b) = match &stages[page] {
        Stage::Topic => {
            let source = match r[R_SOURCE] {
                0 => "HIS OWN IDEA TONIGHT".to_string(),
                1 => format!("YOUR WORD  {}", topic.word),
                _ => {
                    let n = usize::from(r[R_LICK_N]);
                    let (first, last) = (r[R_LICK], r[R_LICK + n - 1]);
                    match last.cmp(&first) {
                        std::cmp::Ordering::Greater => "YOUR LICK CLIMBS",
                        std::cmp::Ordering::Less => "YOUR LICK COMES DOWN",
                        std::cmp::Ordering::Equal => "YOUR LICK STAYS LEVEL",
                    }
                    .to_string()
                }
            };
            (row(22, topic.name, Ink::Cream), row(23, source, Ink::Dusk))
        }
        Stage::Title => (row(22, title(r), Ink::Cream), row(23, "A NAME FROM THE TOPIC", Ink::Dusk)),
        Stage::Feel => (
            row(22, FEEL_NAMES[usize::from(r[R_FEEL])], Ink::Cream),
            row(
                23,
                format!("KEY OF {}   {} BPM", NOTE_NAMES[usize::from(r[R_KEY])], 7500 / u32::from(r[R_TEMPO])),
                Ink::Dusk,
            ),
        ),
        Stage::Chords => (
            row(22, format!("VERSE   {}", chord_names(r, r[R_VPROG])), Ink::Cream),
            row(23, format!("CHORUS  {}", chord_names(r, r[R_CPROG])), Ink::Cream),
        ),
        Stage::Melody => {
            let names: String = (0..usize::from(r[R_LICK_N]))
                .map(|i| format!("{} ", NOTE_NAMES[usize::from((PENTA[usize::from(r[R_LICK + i])] + r[R_KEY]) % 12)]))
                .collect();
            (
                row(22, format!("LICK  {names}"), Ink::Cream),
                row(23, format!("VERSE TUNE {}   CHORUS TUNE {}", r[R_VCON] + 1, r[R_CCON] + 1), Ink::Dusk),
            )
        }
        Stage::Lyrics => (
            row(22, line_text(r, 20 + r[R_TITLE]), Ink::Cream),
            row(23, line_text(r, r[R_VERSE1]), Ink::Dusk),
        ),
        Stage::Critique { check: 5, .. } => (
            row(22, "CHORUS SITS UNDER THE VERSE", Ink::Cream),
            row(23, format!("LIFT THE CHORUS {} STEPS", r[R_LIFT]), Ink::Gold),
        ),
        Stage::Critique { check, slot } => (
            row(22, FIX_NAMES[usize::from(*check) - 1], Ink::Cream),
            row(23, line_text(r, r[usize::from(*slot)]), Ink::Gold),
        ),
        Stage::Clean => (row(22, "EVERY RHYME LANDS", Ink::Cream), row(23, "NOTHING TO FIX", Ink::Dusk)),
        Stage::Ready => {
            let bars = plan(r[R_FEEL]).len() as u32;
            let secs = u32::from(r[R_TEMPO]) * bars * 4 / 125;
            (
                row(22, title(r), Ink::Cream),
                row(23, format!("{} MIN {:02} SEC   {bars} BARS", secs / 60, secs % 60), Ink::Dusk),
            )
        }
    };
    rows.push(a);
    rows.push(b);
    rows
}

fn rgb8(c: [u16; 3]) -> [u8; 3] {
    c.map(|v| ((v << 3) | (v >> 2)) as u8)
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 10)
}

// These points stay clear of the guitar and both hand poses.
pub(super) fn check_outfit(frame: &emu::RgbImage, palette: &[[u16; 3]; 16]) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) {
        return Err("unexpected concert screen dimensions".into());
    }
    for (x, y, ink) in [(129, 77, 14), (121, 115, 8), (140, 115, 8), (119, 124, 6)] {
        let expected = rgb8(palette[ink]);
        let actual = frame.rgb[y * 256 + x];
        if !close(actual, expected) {
            return Err(format!("guitarist at {x},{y}: expected {expected:?}, got {actual:?}"));
        }
    }
    Ok(())
}

/// Read one panel row from the picture: glyph pixels in the row's ink (the
/// first `gold` characters in gold), everything else the panel color.
fn check_row(frame: &emu::RgbImage, panel: [u16; 3], want: &Row, gold: usize) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) {
        return Err("expected a 256 by 224 picture".into());
    }
    let text = want.text.as_bytes();
    let ink = |i: usize| -> [u8; 3] {
        let which = if i < gold { Ink::Gold } else { want.ink };
        rgb8(TEXT_INKS[which as usize])
    };
    for y in 0..8 {
        for x in 0_usize..256 {
            let col = (x / 8).checked_sub(2);
            let c = col.and_then(|i| text.get(i).copied());
            let lit = c.filter(|&c| c != b' ').map(|c| art::glyph(c).map(|g| g[y] & (0x80 >> (x % 8)) != 0));
            let expect = match lit {
                Some(None) => return Err(format!("no glyph for {:?}", c.map(char::from))),
                Some(Some(true)) => ink(col.unwrap_or(0)),
                _ => rgb8(panel),
            };
            let got = frame.rgb[(want.row * 8 + y) * 256 + x];
            if !close(got, expect) {
                return Err(format!("row {} should read {:?}: pixel {x},{y} is {got:?}, not {expect:?}", want.row, want.text));
            }
        }
    }
    Ok(())
}

/// The characters lit gold in a sung row, read from the picture.
fn gold_columns(frame: &emu::RgbImage, line: usize) -> usize {
    let gold = rgb8(TEXT_INKS[Ink::Gold as usize]);
    (0..28)
        .filter(|col| {
            (0..8).any(|y| (0..8).any(|x| close(frame.rgb[(line * 8 + y) * 256 + (col + 2) * 8 + x], gold)))
        })
        .map(|col| col + 1)
        .max()
        .unwrap_or(0)
}

/// One controller route and what it observed.
struct Observed {
    states: Vec<(u32, Vec<u8>)>,
    pictures: Vec<(u32, emu::RgbImage)>,
}

fn observe(core: &Path, rom: &[u8], fields: u32, pad: impl Fn(u32) -> u16, keep: impl Fn(u32, &[u8]) -> bool) -> Result<Observed, String> {
    let checkpoints: Vec<u32> = (1..=fields / STRIDE).map(|i| i * STRIDE).collect();
    let mut seen = Observed { states: Vec::new(), pictures: Vec::new() };
    emu::drive_pad_checkpoints(core, rom, pad, &checkpoints, ram::END, |run| {
        let w = run.wram.get(..ram::END).ok_or("core exposed no work RAM")?.to_vec();
        if keep(run.frames, &w) {
            let frame = run.frame.as_ref().ok_or("missing picture")?;
            seen.pictures.push((run.frames, emu::crop_black(frame)));
        }
        seen.states.push((run.frames, w));
        Ok(())
    })?;
    Ok(seen)
}

fn word(w: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([w[at], w[at + 1]])
}

/// Check the notebook for one written song: recipe, pages, and each page's
/// rows on the picture taken a few fields after it opened.
fn check_notebook(seen: &Observed, played: u16, want: &song::Song, report: &mut Vec<String>) -> Result<(), String> {
    let stage_codes: Vec<u8> = want.stages.iter().flat_map(Stage::code).collect();
    let (_, w) = seen
        .states
        .iter()
        .find(|(_, w)| w[ram::MODE] == ram::STAGE_MODE && word(w, ram::SONGS) == played && w[ram::CARD] == 0
            && w[ram::RECIPE + song::R_SEED..ram::RECIPE + song::R_SEED + 2] == want.recipe[song::R_SEED..song::R_SEED + 2]
            && w[ram::RECIPE + song::R_SOURCE] == want.recipe[song::R_SOURCE])
        .ok_or("the notebook for this song never opened")?;
    if w[ram::EPOCH] == 0 {
        return Err("the sound unit did not answer".into());
    }
    let got = &w[ram::RECIPE..ram::RECIPE + song::RECIPE_BYTES];
    if got != want.recipe {
        return Err(format!("65816 recipe {got:02x?} differs from the reference {:02x?}", want.recipe));
    }
    if w[ram::NSTAGES] as usize != want.stages.len() || w[ram::STAGES..ram::STAGES + stage_codes.len()] != stage_codes[..] {
        return Err(format!("65816 pages {:02x?} differ from {stage_codes:02x?}", &w[ram::STAGES..ram::STAGES + stage_codes.len()]));
    }
    let mut read = 0;
    for page in 0..want.stages.len() {
        // A picture taken while this page is open and was open a field before.
        let picture = seen.pictures.iter().find(|(f, _)| {
            let at = |field: u32| seen.states.iter().find(|(g, _)| *g == field).map(|(_, w)| w);
            let open = |w: &Vec<u8>| {
                w[ram::MODE] == ram::STAGE_MODE && w[ram::CARD] == 0 && usize::from(w[ram::STAGE]) == page
                    && word(w, ram::SONGS) == played
                    && w[ram::RECIPE..ram::RECIPE + song::RECIPE_BYTES] == want.recipe
            };
            at(*f).is_some_and(open) && at(f - STRIDE).is_some_and(open)
        });
        let Some((f, picture)) = picture else { continue };
        check_outfit(picture, &art::STUDIO_RGB)?;
        // The chord and lick pages audition a short image of their own.
        let code = want.stages[page].code()[0];
        if code == 3 || code == 4 {
            let (_, w) = seen.states.iter().find(|(g, _)| g == f).ok_or("missing audition state")?;
            let sketch = song::sketch(&want.recipe, code == 4);
            if w[ram::SONG..ram::SONG + sketch.len()] != sketch[..] {
                return Err(format!("page {} auditions a different sketch", page + 1));
            }
        }
        for want_row in page_rows(&want.recipe, &want.stages, page) {
            check_row(picture, art::STUDIO_RGB[0], &want_row, 0).map_err(|e| format!("page {}: {e}", page + 1))?;
        }
        read += 1;
    }
    if read != want.stages.len() {
        return Err(format!("read {read} of {} notebook pages", want.stages.len()));
    }
    report.push(format!("{} pages", want.stages.len()));
    Ok(())
}

/// The bars and sung phrases of a performance, checked on the pictures:
/// the title, the line being sung with whole syllables in gold, the crowd.
fn check_yard(seen: &Observed, song_index: u16, want: &song::Song, report: &mut Vec<String>) -> Result<(u32, u32), String> {
    let image = song::compile(&want.recipe);
    let yard: Vec<&(u32, Vec<u8>)> = seen
        .states
        .iter()
        .filter(|(_, w)| w[ram::MODE] == ram::YARD_MODE && word(w, ram::SONGS) == song_index)
        .collect();
    let first = yard.first().ok_or("the band never went outside")?;
    let got = &first.1[ram::SONG..ram::SONG + image.len()];
    if got != image.as_slice() {
        let at: Vec<usize> = (0..image.len()).filter(|&i| got[i] != image[i]).take(8).collect();
        return Err(format!("65816 song image differs from the reference at {at:?}"));
    }
    if yard.iter().any(|(_, w)| w[ram::ROOM] != 1) {
        return Err("the song played outside the yard".into());
    }
    let started = yard.iter().find(|(_, w)| w[ram::STARTED] == 1).ok_or("the song never started")?.0;
    let ended = seen
        .states
        .iter()
        .find(|(f, w)| *f > started && w[ram::MODE] == ram::CLAP_MODE)
        .ok_or("the song never ended")?
        .0;
    let heard = f64::from(ended - started) / FIELD_HZ;
    let planned = song::seconds(&image);
    if (heard - planned).abs() > 1.0 {
        return Err(format!("song played {heard:.1} s, planned {planned:.1} s"));
    }
    let r = &want.recipe;
    let mut lines = 0;
    let mut crowd = None;
    for (f, picture) in &seen.pictures {
        let Some((_, w)) = seen.states.iter().find(|(g, _)| g == f) else { continue };
        let Some((_, before)) = seen.states.iter().find(|(g, _)| *g == f - STRIDE) else { continue };
        if w[ram::MODE] != ram::YARD_MODE || before[ram::MODE] != ram::YARD_MODE || word(w, ram::SONGS) != song_index {
            continue;
        }
        check_outfit(picture, &art::YARD_RGB)?;
        check_row(picture, art::YARD_RGB[0], &row(20, title(r), Ink::Cream), 0)?;
        let bar = |w: &[u8]| usize::from(w[ram::BAND_BAR]);
        if w[ram::STARTED] == 0 || before[ram::STARTED] == 0 || bar(w) != bar(before) || bar(w) >= usize::from(image[1]) {
            continue;
        }
        let phrase = image[song::HEADER + 4 * bar(w) + 2];
        if phrase == 0xff {
            continue;
        }
        let local = image[song::LINE_MAP + usize::from(phrase >> 1)];
        if local == 0xfe {
            continue;
        }
        let text = line_text(r, local);
        let gold = gold_columns(picture, 22);
        let (_, ends) = words::syllables(words::TOPICS[usize::from(r[song::R_TOPIC])].lines[usize::from(local)]);
        if gold != 0 && !ends.iter().any(|&e| usize::from(e) == gold) {
            return Err(format!("{gold} gold columns do not end a syllable of {text:?}"));
        }
        check_row(picture, art::YARD_RGB[0], &row(22, text, Ink::Cream), gold)?;
        lines += 1;
        if crowd.is_none() && phrase >> 1 >= 5 && phrase >> 1 <= 8 {
            crowd = Some(check_crowd(picture, want.recipe[song::R_FEEL])?);
        }
    }
    if lines < 20 {
        return Err(format!("only {lines} sung lines were read back"));
    }
    let crowd = crowd.ok_or("no chorus picture to read the crowd from")?;
    report.push(format!("{heard:.1} s of {planned:.1} s planned, {lines} sung rows read, crowd {crowd}"));
    Ok((started, ended))
}

/// Every neighbor in the yard is lit: their box holds bright, colored
/// pixels that are not the backyard behind them, and no black silhouette.
fn check_crowd(picture: &emu::RgbImage, feel: u8) -> Result<String, String> {
    let crowd = art::crowd();
    let yard = art::yard(false, art::Guitar::ALL[usize::from(feel)], false);
    let mut lit_total = 0;
    for (i, p) in crowd.people.iter().enumerate() {
        let (mut lit, mut dark) = (0, 0);
        for y in 0..32 {
            for x in 0..16 {
                let (px, py) = (p.x as usize + x, p.y as usize + y);
                if px >= 256 || py >= art::HEIGHT {
                    continue;
                }
                let got = picture.rgb[py * 256 + px];
                let behind = rgb8(art::YARD_RGB[usize::from(yard.0[py * art::WIDTH + px])]);
                if close(got, behind) {
                    continue;
                }
                let bright = got.iter().map(|&c| u32::from(c)).sum::<u32>();
                if bright < 60 {
                    dark += 1;
                } else if bright > 240 {
                    lit += 1;
                }
            }
        }
        // Children sit on the blanket and fill less of their box.
        let needed = if p.kid { 20 } else { 40 };
        if lit < needed || dark > lit / 4 {
            return Err(format!("neighbor {i} reads as a silhouette: {lit} lit and {dark} dark pixels"));
        }
        lit_total += lit;
    }
    Ok(format!("{} lit neighbors, {lit_total} lit pixels", crowd.people.len()))
}

/// Energy at one frequency over a window, with a Hann taper.
fn tone(pcm: &[[i16; 2]], hz: f64, rate: f64) -> f64 {
    let n = pcm.len() as f64;
    let w = 2.0 * std::f64::consts::PI * hz / rate;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in pcm.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos();
        let v = (f64::from(s[0]) + f64::from(s[1])) * hann;
        re += v * (w * i as f64).cos();
        im += v * (w * i as f64).sin();
    }
    re * re + im * im
}

/// Sung notes: time in seconds from the first step, note number, and
/// whether its pitch class sits outside the chord under it.
fn sung_notes(image: &[u8]) -> Vec<(f64, u8, bool, f64)> {
    let step_s = f64::from(image[0]) * 0.002;
    let mut out = Vec::new();
    let mut k = 0;
    for bar in 0..usize::from(image[1]) {
        let at = song::HEADER + 4 * bar;
        let (chord, phrase) = (image[at], image[at + 2]);
        if phrase == 0xff {
            continue;
        }
        let p = song::PHRASES + usize::from(phrase >> 1) * song::PHRASE_BYTES;
        let mask = u32::from_le_bytes([image[p], image[p + 1], image[p + 2], image[p + 3]]);
        if phrase & 1 == 0 {
            k = 0;
        }
        for step in 0..16 {
            if mask >> (16 * u32::from(phrase & 1) + step) & 1 == 0 {
                continue;
            }
            let note = image[p + 4 + k] & 0x3f;
            k += 1;
            let tones = match chord >> 6 {
                1 => [0, 3, 7],
                2 => [0, 7, 7],
                _ => [0, 4, 7],
            };
            let root = chord & 0x3f;
            let outside = chord != 0xff && !tones.iter().any(|t| (root + t) % 12 == note % 12);
            out.push(((bar * 16 + step as usize) as f64 * step_s, note, outside, step_s));
        }
    }
    out
}

/// Find the sung melody in the PCM. Returns the share of sung notes outside
/// the chord whose pitch stands over both semitone neighbors, and how many
/// such notes there were.
fn listen(audio: &emu::AudioTrace, start: usize, image: &[u8]) -> Result<(f64, usize), String> {
    let rate = audio.sample_rate;
    let notes = sung_notes(image);
    let score = |offset: usize| -> (usize, usize) {
        let (mut pass, mut count) = (0, 0);
        for &(t, note, outside, step_s) in &notes {
            if !outside {
                continue;
            }
            let from = offset + ((t + 0.035) * rate) as usize;
            let len = ((2.0 * step_s - 0.06).clamp(0.08, 0.2) * rate) as usize;
            let Some(window) = audio.samples.get(from..from + len) else { continue };
            let f = band::hz(note);
            let here = tone(window, f, rate);
            let low = tone(window, f * 2f64.powf(-1.0 / 12.0), rate);
            let high = tone(window, f * 2f64.powf(1.0 / 12.0), rate);
            count += 1;
            if here > 2.0 * low.max(high) {
                pass += 1;
            }
        }
        (pass, count)
    };
    // The first step lands within a few fields of the play command.
    let step = (0.002 * rate) as usize;
    let (best, _) = (0..120)
        .map(|i| {
            let offset = start.saturating_sub(80 * step) + i * step;
            (offset, score(offset).0)
        })
        .max_by_key(|&(_, p)| p)
        .ok_or("no melody alignment")?;
    let (pass, count) = score(best);
    if count < 12 {
        return Err(format!("only {count} melody notes outside the chords to listen for"));
    }
    Ok((pass as f64 / count as f64, count))
}

fn songs_in(seen: &Observed) -> u16 {
    seen.states.last().map_or(0, |(_, w)| word(w, ram::SONGS))
}

fn publish_song(dir: &Path, name: &str, audio: &emu::AudioTrace) -> Result<(), String> {
    crate::sound::publish_wav(audio, &dir.join(name))
}

fn publish(dir: &Option<PathBuf>, name: &str, picture: &emu::RgbImage) -> Result<(), String> {
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let path = dir.join(name);
        scene_tiles::publish_capture(picture, &path)?;
    }
    Ok(())
}

fn excerpt(audio: &emu::AudioTrace, from: usize, to: usize) -> emu::AudioTrace {
    emu::AudioTrace {
        sample_rate: audio.sample_rate,
        samples: audio.samples[from.min(audio.samples.len())..to.min(audio.samples.len())].to_vec(),
        ..Default::default()
    }
}

/// Play one written song through from power-on, listen to it, and keep its
/// pictures. Returns the yard start and end fields.
/// The cartridge under test and where its pictures go.
struct Bench<'a> {
    core: &'a Path,
    rom: &'a [u8],
    pages: Option<PathBuf>,
}

fn whole_song(
    bench: &Bench,
    pad: impl Fn(u32) -> u16 + Copy,
    want: &song::Song,
    song_index: u16,
    label: &str,
    report: &mut Vec<String>,
) -> Result<(u32, u32, emu::AudioTrace), String> {
    let (core, rom, pages) = (bench.core, bench.rom, &bench.pages);
    let image = song::compile(&want.recipe);
    let fields = 2_600 + (song::seconds(&image) * FIELD_HZ) as u32 + 900 + if song_index > 1 { 600 } else { 0 };
    let seen = observe(core, rom, fields, pad, |f, w| match w[ram::MODE] {
        ram::STAGE_MODE => f % 12 == 0,
        ram::YARD_MODE => f % 30 == 0,
        ram::CLAP_MODE => f % 60 == 0,
        _ => false,
    })?;
    check_notebook(&seen, song_index - 1, want, report)?;
    let (started, ended) = check_yard(&seen, song_index, want, report)?;
    if songs_in(&seen) != song_index {
        return Err(format!("{label}: the yard played {} songs", songs_in(&seen)));
    }
    // Pictures of each notebook page and of the yard for the record.
    if pages.is_some() {
        let mut shown = std::collections::BTreeSet::new();
        for (f, picture) in &seen.pictures {
            let Some((_, w)) = seen.states.iter().find(|(g, _)| g == f) else { continue };
            if word(w, ram::SONGS) != song_index - 1 || w[ram::MODE] != ram::STAGE_MODE || w[ram::CARD] != 0
                || w[ram::RECIPE..ram::RECIPE + song::RECIPE_BYTES] != want.recipe
            {
                continue;
            }
            let opened = word(w, ram::STAGE_LOG + 2 * usize::from(w[ram::STAGE]));
            if w[ram::STAGE] < w[ram::NSTAGES] && word(w, 0) >= opened + 90 && shown.insert(w[ram::STAGE]) {
                publish(pages, &format!("{label}-page-{:02}.png", w[ram::STAGE] + 1), picture)?;
            }
        }
        let chorus = seen.pictures.iter().filter(|(f, _)| *f > started + 600).find(|(f, _)| {
            seen.states.iter().any(|(g, w)| g == f && w[ram::STARTED] == 1 && {
                let bar = usize::from(w[ram::BAND_BAR]);
                bar < usize::from(image[1]) && matches!(image[song::HEADER + 4 * bar + 2] >> 1, 5..=8)
                    && w[0x68] >= 6
            })
        });
        if let Some((_, picture)) = chorus {
            publish(pages, &format!("{label}-yard-chorus.png"), picture)?;
        }
        if let Some((_, picture)) = seen.pictures.iter().find(|(f, _)| *f > ended + 30) {
            publish(pages, &format!("{label}-yard-applause.png"), picture)?;
        }
    }
    let (_, audio) = emu::drive_audio_song(core, rom, ended + 120, pad, &[])?;
    let at = |field: u32| audio.ends[(field as usize).saturating_sub(1).min(audio.ends.len() - 1)];
    let peak = audio.samples.iter().flatten().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    if peak >= 32_000 {
        return Err(format!("{label}: the mix clips at {peak}"));
    }
    let (hit, count) = listen(&audio, at(started), &image)?;
    if hit < 0.75 {
        return Err(format!("{label}: melody heard on {:.0}% of {count} passing notes", hit * 100.0));
    }
    report.push(format!("{label}: melody heard on {:.0}% of {count} passing notes, peak {peak}", hit * 100.0));
    Ok((started, ended, excerpt(&audio, at(started), at(ended) + (audio.sample_rate * 1.5) as usize)))
}

pub(super) fn run(repo: &Path, args: &[String], rom: &[u8], core: &Path) -> Result<String, String> {
    let mut report = Vec::new();
    let bank = band::bank(&std::fs::read_to_string(repo.join(super::DRIVER)).map_err(|e| e.to_string())?)?;
    report.push(format!(
        "{} driver bytes and {} BRR bytes in {} bytes of ARAM",
        bank.driver_bytes,
        bank.sample_bytes.iter().sum::<usize>(),
        bank.image.len()
    ));
    let pages = flag_path(args, "--pages");
    let bench = Bench { core, rom, pages: pages.clone() };
    let songs = flag_path(args, "--songs");
    let first = song::write(FIRST_SEED, &Idea::Own);
    report.push(tape::check(&bench, &first, &songs, flag_path(args, "--tape-capture"))?);

    // 1. Nobody touches the pad: he writes a song, plays it in the yard,
    // takes his applause and opens the notebook on the next one.
    let unattended = |_| 0;
    let image = song::compile(&first.recipe);
    let (started, _, audio) = whole_song(&bench, unattended, &first, 1, "own-idea", &mut report)?;
    let second = song::write(first.next, &Idea::Own);
    let seen = observe(core, rom, started + (song::seconds(&image) * FIELD_HZ) as u32 + 2_400, unattended, |f, w| {
        w[ram::MODE] == ram::STAGE_MODE && f % 12 == 0
    })?;
    check_notebook(&seen, 1, &second, &mut report)?;
    report.push("the next notebook opens on its own".into());
    if let Some(dir) = &songs {
        publish_song(dir, "own-idea.wav", &audio)?;
    }
    // The documented excerpt: the first chorus, four bars.
    let bar_s = f64::from(image[0]) * 0.032;
    let chorus = (0..usize::from(image[1])).find(|&b| image[song::HEADER + 4 * b + 2] >> 1 == 5).ok_or("no chorus")?;
    let from = (chorus as f64 * bar_s * audio.sample_rate) as usize;
    let clip = excerpt(&audio, from, from + (4.0 * bar_s * audio.sample_rate) as usize);
    if let Some(out) = flag_path(args, "--wav") {
        crate::sound::publish_wav(&clip, &out)?;
    }

    // Wrong-note control: the same cartridge with its pentatonic table a
    // semitone sharp sings every note wrong. The listener must say so.
    let mut sharp = rom.to_vec();
    let at = sharp
        .windows(song::PENTA.len())
        .position(|w| w == song::PENTA)
        .ok_or("no pentatonic table in the ROM")?;
    if sharp.windows(song::PENTA.len()).filter(|w| *w == song::PENTA).count() != 1 {
        return Err("the pentatonic table is not unique in the ROM".into());
    }
    for b in &mut sharp[at..at + song::PENTA.len()] {
        *b += 1;
    }
    crate::sfc::fix_lorom_checksum(&mut sharp)?;
    let (_, sour) = emu::drive_audio_song(core, &sharp, started + (song::seconds(&image) * FIELD_HZ) as u32 + 60, unattended, &[])?;
    let (sour_hit, count) = listen(&sour, sour.ends[started as usize - 1], &image)?;
    if sour_hit > 0.35 {
        return Err(format!("wrong-note control still heard {:.0}% of {count} notes", sour_hit * 100.0));
    }
    report.push(format!("a semitone-sharp melody is heard on only {:.0}% of {count} notes", sour_hit * 100.0));

    // 2. A topic word on the idea card: four steps right is STARS.
    let word_pad = |f| match f {
        300 => X,
        310 | 320 | 330 | 340 => RIGHT,
        350 => A,
        _ => 0,
    };
    let given = song::write(first.next, &Idea::Word(4));
    let cards = |pad: &dyn Fn(u32) -> u16, at: u32, rows: &[Row], name: &str, flag: &str| -> Result<(), String> {
        let seen = observe(core, rom, at + STRIDE, pad, |f, _| f == at)?;
        let (_, picture) = seen.pictures.first().ok_or("missing idea card picture")?;
        for want in rows {
            check_row(picture, art::STUDIO_RGB[0], want, 0).map_err(|e| format!("{name}: {e}"))?;
        }
        if let Some(path) = flag_path(args, flag) {
            scene_tiles::publish_capture(picture, &path)?;
        }
        publish(&pages, name, picture)
    };
    cards(
        &word_pad,
        348,
        &[
            row(20, "IDEA CARD   A WORD", Ink::Cream),
            row(22, "[ STARS ]", Ink::Gold),
            row(23, words::TOPICS[4].name, Ink::Dusk),
            row(25, "LEFT RIGHT  A GIVE  B BACK", Ink::Cream),
            row(26, "Y HUM A LICK INSTEAD", Ink::Cream),
        ],
        "idea-card-word.png",
        "--word-capture",
    )?;
    let (_, _, audio) = whole_song(&bench, word_pad, &given, 1, "topic-word", &mut report)?;
    if let Some(dir) = &songs {
        publish_song(dir, "topic-word.wav", &audio)?;
    }

    // 3. A hummed lick: Up, Right, Up, Left, Down, then A.
    let lick_pad = |f| match f {
        300 => X,
        310 => Y,
        320 => UP,
        330 => RIGHT,
        340 => UP,
        350 => LEFT,
        360 => DOWN,
        370 => A,
        _ => 0,
    };
    let lick = song::write(first.next, &Idea::Lick(vec![(4, 0), (6, 2), (4, 4), (2, 6), (0, 8)]));
    cards(
        &lick_pad,
        366,
        &[
            row(20, "IDEA CARD   A LICK", Ink::Cream),
            row(22, "A D A E C ", Ink::Gold),
            row(23, "PAD DOWN LEFT UP RIGHT", Ink::Cream),
            row(25, "A GIVE  B BACK", Ink::Cream),
            row(26, "Y A WORD INSTEAD", Ink::Cream),
        ],
        "idea-card-lick.png",
        "--lick-capture",
    )?;
    report.push("both idea cards".into());
    let (_, _, audio) = whole_song(&bench, lick_pad, &lick, 1, "hummed-lick", &mut report)?;
    if let Some(dir) = &songs {
        publish_song(dir, "hummed-lick.wav", &audio)?;
    }

    // 4. Rest and wake, then an encore of the first song from the songbook.
    let rest_pad = |f| match f {
        400 => START,
        520 => START,
        700 => SELECT,
        710 => SELECT,
        720 => A,
        _ => 0,
    };
    let (rested, quiet) = emu::drive_audio_views(core, rom, 500, rest_pad, &[480])?;
    let w = rested.wram_prefix(ram::END)?;
    if w[ram::MODE] != ram::REST_MODE {
        return Err("Start did not rest the room".into());
    }
    let resting = emu::crop_black(&quiet.views[0].1);
    // Brightness 4 of 15 dims the whole picture: the room keeps its shapes
    // and the panel reads THE ROOM IS RESTING.
    let bright = resting.rgb.iter().map(|p| u32::from(p[0].max(p[1]).max(p[2]))).max().unwrap_or(0);
    let text_pixels = resting.rgb[22 * 8 * 256..23 * 8 * 256].iter().filter(|p| p[0] > 24).count();
    if bright > 110 || text_pixels < 80 {
        return Err(format!("rest picture: brightest {bright}, {text_pixels} text pixels"));
    }
    crate::sound::verify_windows(&quiet, &[(460, 500, 0)])?;
    let woke = song::write(first.next, &Idea::Own);
    let seen = observe(core, rom, 900, rest_pad, |f, _| f == 696 || f == 714)?;
    let after_wake = seen.states.iter().find(|(f, _)| *f == 690).ok_or("missing wake state")?;
    if after_wake.1[ram::RECIPE..ram::RECIPE + song::RECIPE_BYTES] != woke.recipe {
        return Err("waking did not write the next song".into());
    }
    let encore = seen.states.last().ok_or("missing encore state")?;
    let first_image = song::compile(&first.recipe);
    if encore.1[ram::MODE] != ram::YARD_MODE || encore.1[ram::SONG..ram::SONG + first_image.len()] != first_image[..] {
        return Err("the songbook encore did not play the first song".into());
    }
    let card = &seen.pictures.iter().find(|(f, _)| *f == 714).ok_or("missing songbook picture")?.1;
    check_row(card, art::STUDIO_RGB[0], &row(20, "SONGBOOK   ENCORE", Ink::Cream), 0)?;
    check_row(card, art::STUDIO_RGB[0], &row(22, title(&first.recipe), Ink::Gold), 0)?;
    check_row(card, art::STUDIO_RGB[0], &row(23, "SONG 2 OF 2", Ink::Dusk), 0)?;
    report.push("rest, wake and songbook encore".into());

    // 5. Cozy off. R turns it off and says so; the last notebook page then
    // holds with READY FOR THE CONCERT? until A takes him outside with the
    // song's guitar.
    let cozy_pad = |f| if f == 400 { R } else { 0 };
    let seen = observe(core, rom, 4_800, cozy_pad, |f, w| w[ram::MODE] != 0 && f % 12 == 0)?;
    let note = &seen.pictures.iter().find(|(f, _)| *f == 420).ok_or("missing cozy note picture")?.1;
    check_row(note, art::STUDIO_RGB[0], &row(24, "COZY OFF  HE ASKS FIRST", Ink::Gold), 0)?;
    if seen.states.iter().any(|(_, w)| matches!(w[ram::MODE], ram::YARD_MODE | ram::CLAP_MODE) || word(w, ram::SONGS) != 0) {
        return Err("with cozy off he went outside without being asked".into());
    }
    let on_last = |w: &[u8]| w[ram::STAGE] + 1 == w[ram::NSTAGES] && w[ram::COZY] == 0;
    let reached = seen.states.iter().find(|(_, w)| on_last(w)).ok_or("cozy off never reached the last page")?.0;
    let (held_at, _) = seen.states.last().ok_or("no cozy states")?;
    if !on_last(&seen.states.last().ok_or("no cozy states")?.1) || held_at - reached < 600 {
        return Err(format!("the concert page held only from field {reached} to {held_at}"));
    }
    let held = &seen.pictures.last().ok_or("missing held picture")?.1;
    check_row(held, art::STUDIO_RGB[0], &row(24, "READY FOR THE CONCERT?", Ink::Gold), 0)?;
    check_row(held, art::STUDIO_RGB[0], &row(25, "A TAKE IT OUTSIDE   X IDEA", Ink::Cream), 0)?;
    let go = reached + 700;
    let go_pad = move |f| match f {
        400 => R,
        f if f == go => A,
        _ => 0,
    };
    let seen = observe(core, rom, go + 60, go_pad, |f, _| f >= go)?;
    let out = seen.states.last().ok_or("missing state after A")?;
    if out.1[ram::MODE] != ram::YARD_MODE || out.1[ram::ROOM] != 1 || out.1[ram::GUITAR] != first.recipe[song::R_FEEL] {
        return Err("A on the concert page did not take him outside with the song's guitar".into());
    }
    report.push(format!("cozy off held the concert page {} fields until A", go - reached));

    // Documented pictures: the chords page, a chorus in the yard, rest.
    if let Some(path) = flag_path(args, "--rest-capture") {
        scene_tiles::publish_capture(&resting, &path)?;
    }
    if flag_path(args, "--capture").is_some() || flag_path(args, "--yard-capture").is_some() {
        let seen = observe(core, rom, 5_400, unattended, |f, w| w[ram::MODE] != 0 && f % 12 == 0)?;
        let chords = seen.pictures.iter().find(|(f, _)| {
            seen.states.iter().any(|(g, w)| g == f && w[ram::STAGE] == 3 && word(w, 0) >= word(w, ram::STAGE_LOG + 6) + 120)
        });
        let yard = seen.pictures.iter().find(|(f, _)| {
            seen.states.iter().any(|(g, w)| g == f && w[ram::MODE] == ram::YARD_MODE && w[ram::STARTED] == 1 && w[ram::BAND_BAR] == 13 && w[0x68] >= 8)
        });
        for (flag, picture) in [("--capture", chords), ("--yard-capture", yard)] {
            if let Some(path) = flag_path(args, flag) {
                let (_, picture) = picture.ok_or(format!("no picture for {flag}"))?;
                scene_tiles::publish_capture(picture, &path)?;
            }
        }
    }
    Ok(report.join("; "))
}

#[test]
fn notebook_exports_preserve_existing_pages_and_performances() -> Result<(), String> {
    let scratch = crate::scratch::Scratch::new("notebook-export")?;
    let dir = scratch.path().join("session");
    let page = emu::RgbImage {
        width: 256,
        height: 224,
        rgb: vec![[0; 3]; 256 * 224],
    };
    let audio = emu::AudioTrace {
        sample_rate: 32000.0,
        samples: vec![[0, 0]],
        ends: Vec::new(),
        views: Vec::new(),
    };
    let pages = Some(dir.clone());
    publish(&pages, "page.png", &page)?;
    publish_song(&dir, "own-idea.wav", &audio)?;
    for name in ["page.png", "own-idea.wav"] {
        std::fs::write(dir.join(name), b"previous take").unwrap();
    }
    assert!(publish(&pages, "page.png", &page).is_err());
    assert!(publish_song(&dir, "own-idea.wav", &audio).is_err());
    for name in ["page.png", "own-idea.wav"] {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"previous take");
    }
    Ok(())
}
