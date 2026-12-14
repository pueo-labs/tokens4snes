//! One slot after a two-note pickup. The cartridge adds the fitted weights.
use std::collections::BTreeSet;
const ROWS: &str = include_str!("../../../test/measure/edits.tsv");
const FEATURES: usize = 14;
const CLASSES: [u8; 3] = [0, 4, 5];
pub(super) const MARKER: &[u8] = b"MEASURE-CADENCE-V1\0";

struct Phrase {
    name: String,
    training: bool,
    score: [u8; 16],
    answer: u8,
}
pub(super) struct Model {
    phrases: Vec<Phrase>,
    weights: [[i16; 3]; FEATURES],
}
fn features(score: &[u8; 16], answer: bool) -> [usize; 6] {
    use std::cmp::Ordering;
    let a = score[10] as usize;
    let b = score[11] as usize;
    [
        0,
        1 + usize::from(answer),
        match b.cmp(&a) {
            Ordering::Less => 3,
            Ordering::Equal => 4,
            Ordering::Greater => 5,
        },
        5 + a,
        8 + b,
        12 + usize::from(score[6] == 5),
    ]
}
fn predict(weights: &[[i16; 3]; FEATURES], score: &[u8; 16], answer: bool) -> ([i16; 3], usize) {
    let mut sums = [0; 3];
    for i in features(score, answer) {
        for (sum, w) in sums.iter_mut().zip(weights[i]) {
            *sum += w;
        }
    }
    let mut best = 0;
    for i in 1..3 {
        if sums[i] > sums[best] {
            best = i;
        }
    }
    (sums, best)
}
fn rule(score: &[u8; 16], answer: bool) -> u8 {
    if !answer {
        0
    } else if score[11] > score[10] {
        5
    } else if score[11] < score[10] {
        4
    } else {
        score[6]
    }
}
impl Model {
    pub(super) fn fit() -> Result<Self, String> {
        let mut phrases = Vec::new();
        let mut names = BTreeSet::new();
        let mut signatures = BTreeSet::new();
        for line in ROWS
            .lines()
            .filter(|s| !s.starts_with('#') && !s.is_empty())
        {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [split, name, bar1, bar2, target] = fields.as_slice() else {
                return Err("invalid cadence ledger field count".into());
            };
            if !matches!(*split, "train" | "test") || !names.insert(*name) {
                return Err("invalid or duplicated cadence family".into());
            }
            let mut score = [0u8; 16];
            let notes = format!("{bar1}{bar2}");
            if bar1.len() != 8
                || bar2.len() != 8
                || !notes.bytes().all(|n| (b'0'..=b'5').contains(&n))
            {
                return Err("invalid two-bar score".into());
            }
            for (dst, n) in score.iter_mut().zip(notes.bytes()) {
                *dst = n - b'0';
            }
            let answer = target.parse::<u8>().map_err(|e| e.to_string())?;
            if ![4, 5].contains(&score[6])
                || ![4, 5].contains(&answer)
                || ![0, 4, 5].contains(&score[12])
                || !(1..=3).contains(&score[10])
                || !(1..=3).contains(&score[11])
                || score[14..] != [0, 0]
            {
                return Err(format!("unplayable cadence focus: {name}"));
            }
            // Preserve rhythm, instrument and pitch intervals. Exclude the editable
            // slot so changing its answer alone cannot create a second family.
            let origin = score.iter().copied().find(|n| (1..=3).contains(n)).unwrap();
            let signature: Vec<_> = score
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 12)
                .map(|(_, &n)| match n {
                    0 => -100,
                    1..=3 => [0i16, 0, 3, 7][n as usize] - [0i16, 0, 3, 7][origin as usize],
                    _ => 50 + i16::from(n) - i16::from(score[6]),
                })
                .collect();
            if !signatures.insert(signature) {
                return Err("repeated or transposed cadence family".into());
            }
            phrases.push(Phrase {
                name: (*name).to_string(),
                training: *split == "train",
                score,
                answer,
            });
        }
        let mut weights = [[0; 3]; FEATURES];
        // Frozen order and twelve passes. No held-out phrases enter training.
        for _ in 0..12 {
            for p in phrases.iter().filter(|p| p.training) {
                for answer in [false, true] {
                    let desired = if answer { usize::from(p.answer - 3) } else { 0 };
                    let (_, got) = predict(&weights, &p.score, answer);
                    if got != desired {
                        for i in features(&p.score, answer) {
                            weights[i][got] -= 1;
                            weights[i][desired] += 1;
                        }
                    }
                }
            }
        }
        // Native rank subtracts two six-feature sums in signed 16 bits.
        let peak = weights
            .iter()
            .flatten()
            .map(|w| i32::from(*w).abs())
            .max()
            .unwrap();
        if 12 * peak > i32::from(i16::MAX) {
            return Err("cadence rank exceeds signed 16-bit subtraction".into());
        }
        Ok(Self { phrases, weights })
    }
    pub(super) fn score(&self, index: usize) -> Result<&[u8; 16], String> {
        self.phrases
            .iter()
            .filter(|p| !p.training)
            .nth(index)
            .map(|p| &p.score)
            .ok_or("missing held-out song".into())
    }
    fn decision(&self, score: &[u8; 16], answer: bool, policy: usize) -> u8 {
        match policy {
            0 => CLASSES[predict(&self.weights, score, answer).1],
            1 => rule(score, answer),
            _ => {
                if answer {
                    score[12]
                } else {
                    0
                }
            }
        }
    }
    pub(super) fn install(&self, rom: &mut [u8]) -> Result<(), String> {
        let start = rom
            .windows(MARKER.len())
            .position(|m| m == MARKER)
            .ok_or("missing fitted cadence bank")?
            + MARKER.len();
        for (i, w) in self.weights.iter().flatten().enumerate() {
            rom[start + 2 * i..start + 2 * i + 2].copy_from_slice(&w.to_le_bytes());
        }
        Ok(())
    }
    fn overview(&self) -> String {
        let mut matches = [0; 3];
        let mut n = 0;
        for p in self.phrases.iter().filter(|p| !p.training) {
            for answer in [false, true] {
                n += 1;
                let target = if answer { p.answer } else { 0 };
                for (policy, count) in matches.iter_mut().enumerate() {
                    *count += usize::from(self.decision(&p.score, answer, policy) == target);
                }
            }
        }
        format!(
            "{n} held-out intents across {} independent motifs; exact symbolic target matches: fitted {}, contour rule {}, unedited authored bass for answer {}.",
            n / 2,
            matches[0],
            matches[1],
            matches[2]
        )
    }
}

pub(super) fn check(
    repo: &std::path::Path,
    args: &[String],
    rom: &[u8],
    model: &Model,
) -> Result<String, String> {
    use crate::{emu, flag_path, scene_tiles, sfc, sound};
    let core = flag_path(args, "--core").ok_or("composition bench requires --core")?;
    let mut receipts = Vec::new();
    let bundle = crate::flag_path(args, "--auditions");
    let mut clips = Vec::new();
    let mut frame = None;
    for take in 0..2 {
        let source = *model.score(take)?;
        let edit = if take == 0 { 213 } else { 402 };
        for policy in 0..3 {
            for answer in [false, true] {
                let pad = |f: u32| {
                    if take == 1 && f == 195 {
                        return super::B;
                    }
                    if f == edit - 18 {
                        return super::X;
                    }
                    if (policy >= 1 && f == edit - 14) || (policy == 2 && f == edit - 9) {
                        return 1 << 1;
                    }
                    if f == edit {
                        return if answer { 1 << 7 } else { 1 << 6 };
                    }
                    0
                };
                let (run, audio) =
                    emu::drive_audio_views(&core, rom, edit + 195, pad, &[edit - 4, edit + 32])?;
                let ram = run.wram_prefix(0x640)?;
                let word = |i: usize| u16::from_le_bytes([ram[i], ram[i + 1]]);
                let proposed = model.decision(&source, answer, policy);
                if word(0x70) != u16::from(proposed)
                    || word(0x80) != 1
                    || usize::from(word(0x42)) != take
                    || word(0x66) != 16
                    || usize::from(word(0x74)) != policy
                {
                    return Err(format!(
                        "take {take} policy {policy} intent {answer}: pitch {proposed}, state {:?} chooser {:?}",
                        &ram[0x40..0x68],
                        &ram[0x70..0x86]
                    ));
                }
                if policy == 0 {
                    let (scores, _) = predict(&model.weights, &source, answer);
                    for (i, score) in scores.into_iter().enumerate() {
                        if word(0x7a + 2 * i) as i16 != score {
                            return Err("native fitted weight sum differs".into());
                        }
                    }
                }
                let mut score = source;
                score[12] = proposed;
                for (i, &n) in score.iter().enumerate() {
                    if word(0x602 + 4 * i) != u16::from(n) {
                        return Err(format!("changed locked event at step {i}"));
                    }
                }
                let trimmed = emu::AudioTrace {
                    sample_rate: audio.sample_rate,
                    samples: audio.samples[audio.ends[edit as usize - 2]..].to_vec(),
                    ..Default::default()
                };
                super::listen::verify_at(&trimmed, &score, &[false], 12.0 / 64.0)?;
                // With the notebook open after the take, both footer rows
                // show the edit keys and the way to finish.
                let desk = emu::crop_black(&audio.views[0].1);
                scene_tiles::verify_caption(
                    &desk,
                    22,
                    ["FITTED   Y COMPARE", "CONTOUR RULE   Y COMPARE", "AUTHORED   Y COMPARE"][policy],
                )?;
                scene_tiles::verify_caption(&desk, 25, "LEFT SPACE   RIGHT ANSWER")?;
                scene_tiles::verify_caption(&desk, 26, "A KEEP   B TRY ANOTHER")?;
                let screen = emu::crop_black(&audio.views[1].1);
                scene_tiles::verify_caption(&screen, 26, "")?;
                let label = match proposed {
                    0 => "LEFT THE ENDING OPEN",
                    4 => "BASS ANSWERS ON G",
                    _ => "BASS ANSWERS ON A",
                };
                scene_tiles::verify_caption(&screen, 22, label)?;
                if take == 0 && policy == 0 && answer {
                    super::super::bench::check_outfit(&screen, &super::art::RGB)?;
                    frame = Some(screen);
                }
                if answer || policy == 0 {
                    clips.push((take, policy, answer, trimmed));
                }
                receipts.push(format!(
                    "{} {} {} => {proposed}",
                    model
                        .phrases
                        .iter()
                        .filter(|p| !p.training)
                        .nth(take)
                        .unwrap()
                        .name,
                    ["fitted", "rule", "authored"][policy],
                    if answer { "answer" } else { "space" }
                ));
            }
        }
    }
    // The keeper in the yard must contain the frozen edit heard at the desk.
    let saved = |f| match f {
        195 => super::X,
        213 => 1 << 7,
        396 | 402 => super::A,
        _ => 0,
    };
    let (end, audio) = emu::drive_audio_views(&core, rom, 598, saved, &[])?;
    let ram = end.wram_prefix(0x640)?;
    if ram[0x40] != 1 || ram[0x44] != 1 || ram[0x64] != 3 || ram[0x80] != 1 {
        return Err(format!(
            "edited keeper failed to finish: {:?}",
            &ram[0x40..0x82]
        ));
    }
    let mut score = *model.score(0)?;
    score[12] = model.decision(&score, true, 0);
    let kept = emu::AudioTrace {
        sample_rate: audio.sample_rate,
        samples: audio.samples[audio.ends[401]..].to_vec(),
        ..Default::default()
    };
    super::listen::verify_at(&kept, &score, &[true], 12.0 / 64.0)?;
    for fault in ["LOCKED_SLOT=1", "STALE_EDIT=1", "BAD_BASS=1"] {
        let damaged = super::image(repo, Some(model), Some(fault))?;
        let run = emu::drive_pad(&core, &damaged, None, 244, saved)?;
        let ram = run.wram_prefix(0x640)?;
        if ram[0x80] != 0 || ram[0x70] != 255 || ram[0x48] != 0 || ram[0x56] != 1 {
            return Err(format!("{fault} modified a frozen take"));
        }
    }
    // Setting every trained coefficient to zero still emits a legal edit.
    // A tie selects silence, which misses an explicit request for a bass answer.
    let mut flat = rom.to_vec();
    let weight_at = flat
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing cadence weights")?
        + MARKER.len();
    flat[weight_at..weight_at + FEATURES * 3 * 2].fill(0);
    sfc::fix_lorom_checksum(&mut flat)?;
    let counter = |f| match f {
        195 => super::X,
        213 => 1 << 7,
        _ => 0,
    };
    let (run, audio) = emu::drive_audio_views(&core, &flat, 408, counter, &[])?;
    let w = run.wram_prefix(0x640)?;
    if w[0x72] != 1 || w[0x80] != 1 || w[0x70] != 0 || w[0x632] != 0 {
        return Err("flat policy failed to produce its legal but irrelevant rest".into());
    }
    let muted = emu::AudioTrace {
        sample_rate: audio.sample_rate,
        samples: audio.samples[audio.ends[211]..].to_vec(),
        ..Default::default()
    };
    let mut score = *model.score(0)?;
    score[12] = 0;
    super::listen::verify_at(&muted, &score, &[false], 12.0 / 64.0)?;

    // Substitute only the first score in a diagnostic copy for the four
    // remaining held-out motifs. The game, fitted weights and DSP stay fixed.
    let bank = rom
        .windows(super::AUDIO.len())
        .position(|w| w == super::AUDIO)
        .ok_or("missing composition bank")?
        + super::AUDIO.len()
        + 2080;
    for phrase in model.phrases.iter().filter(|p| !p.training).skip(2) {
        let mut probe = rom.to_vec();
        probe[bank..bank + 16].copy_from_slice(&phrase.score);
        sfc::fix_lorom_checksum(&mut probe)?;
        for answer in [false, true] {
            let pad = |f| match f {
                195 => super::X,
                213 => {
                    if answer {
                        1 << 7
                    } else {
                        1 << 6
                    }
                }
                _ => 0,
            };
            let (run, audio) = emu::drive_audio_views(&core, &probe, 408, pad, &[])?;
            let w = run.wram_prefix(0x640)?;
            let mut expected = phrase.score;
            expected[12] = model.decision(&phrase.score, answer, 0);
            if w[0x80] != 1 || w[0x70] != expected[12] {
                return Err(format!("missed held-out cadence {}", phrase.name));
            }
            for (i, &n) in expected.iter().enumerate() {
                if w[0x602 + 4 * i] != n {
                    return Err(format!("cadence probe {} corrupts event {i}", phrase.name));
                }
            }
            let heard = emu::AudioTrace {
                sample_rate: audio.sample_rate,
                samples: audio.samples[audio.ends[211]..].to_vec(),
                ..Default::default()
            };
            super::listen::verify_at(&heard, &expected, &[false], 12.0 / 64.0)?;
        }
    }
    if let Some(path) = bundle {
        crate::maker::publish_receipt(&path, |dir| {
            let mut key = String::from("song\tclip\tpolicy\trequest\tpitch\n");
            for (take, policy, answer, audio) in &clips {
                let slot = if *answer { *policy } else { 3 };
                let label = [[3, 1, 4, 2], [2, 4, 1, 3]][*take][slot];
                let title = if *take == 0 { "rain" } else { "oak" };
                let file = format!("{title}-{label}.wav");
                sound::publish_wav(audio, &dir.join(&file))?;
                let pitch = model.decision(model.score(*take)?, *answer, *policy);
                key.push_str(&format!(
                    "{title}\t{file}\t{}\t{}\t{pitch}\n",
                    ["fitted", "rule", "authored"][*policy],
                    if *answer { "answer" } else { "space" }
                ));
            }
            std::fs::write(dir.join("reveal-after-listening.tsv"), key).map_err(|e| e.to_string())
        })?;
    }
    for (flag, request) in [("--wav", true), ("--space-wav", false)] {
        if let Some(path) = flag_path(args, flag) {
            let (_, _, _, audio) = clips
                .iter()
                .find(|(take, policy, answer, _)| *take == 0 && *policy == 0 && *answer == request)
                .ok_or("missing audition")?;
            sound::publish_wav(audio, &path)?;
        }
    }
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&frame.ok_or("missing fitted notebook")?, &path)?;
    }
    Ok(format!(
        "Cadence {}. {} {}. All six held-out motifs rendered on the 65816 and SPC700. Locked-slot, stale revision, illegal bass, zero-weight and frozen keeper controls passed.",
        sfc::sha256_hex(rom),
        model.overview(),
        receipts.join("; ")
    ))
}
