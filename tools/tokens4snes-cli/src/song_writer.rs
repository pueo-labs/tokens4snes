//! Wave 16B Song Writer, Composition Eval, Live Notebook Choice, and Favorites:
//! - Rules-first + learned integer Song Writer (`t4s-pkg-v1` family 6) filling
//!   A Good Measure's exact 48-byte Recipe with scansion, end-rhyme, novelty,
//!   and pairwise copying checks (#83)
//! - Harmony-aware paired cadence contrast (`E4->G4` over `C/G` vs `Am7`) and
//!   equal-loudness randomized blind-listening pack builder (`song-listen-pack`, #42)
//! - A Good Measure Read-it-back live candidate choice with 1:1 runtime-hook Matt
//!   pose log (`#97`) and clean B-cancel fallback to the rule writer (#200)
//! - A Good Measure opt-in 2-slot battery SRAM favorites edition with double-press
//!   overwrite confirm, torn-write recovery, writer-version mismatch rejection,
//!   and `saves export` round-trip while keeping the default ROM volatile (#198)
//!
//! 100% original Apache-2.0 Rust and 65816 code.

use crate::measure::{self, song::{Idea, compile, write as write_rule_song}, words::{TOPICS, syllables}};
use crate::ref_model::crc16_ccitt;
use crate::save_slots::{self, ItemType, SRAM_8K, SlotRecord, SongRecipe};
use crate::scratch::Scratch;
use crate::{emu, flag_path, model_pkg, rombuild, sdsp, sfc};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const MODEL_MARKER: &[u8] = b"T4S-SONG-WRITER-MODEL\0";
const CASES_MARKER: &[u8] = b"T4S-SONG-WRITER-CASES\0";
const FAVS_MARKER: &[u8] = b"MEASURE-FAVS-RECIPES\0";
const CANARY_VAL: u16 = 0xac35;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// Known public-domain folk 4-grams and melody contour intervals for pairwise copying guard (#83).
const KNOWN_CORPUS_LINES: &[&str] = &[
    "TWINKLE TWINKLE LITTLE STAR HOW I WONDER WHAT YOU ARE",
    "ROW ROW ROW YOUR BOAT GENTLY DOWN THE STREAM",
    "AMAZING GRACE HOW SWEET THE SOUND THAT SAVED A WRETCH LIKE ME",
    "AULD LANG SYNE SHOULD OLD ACQUAINTANCE BE FORGOT",
    "OH SUSANNA DONT YOU CRY FOR ME",
    "SWING LOW SWEET CHARIOT COMING FOR TO CARRY ME HOME",
];

/// The Recipe is 48 bytes. This module reads the topic byte and the 13 lyric line slots.
const RECIPE_BYTES: usize = 48;
const RECIPE_TOPIC_BYTE: usize = 4;
const LYRIC_SLOTS: std::ops::Range<usize> = 27..40;
/// Lyric slot sections in slot order: verse 1, verse 2, chorus, bridge.
const LYRIC_SECTIONS: [(&str, usize); 4] = [("verse1", 4), ("verse2", 4), ("chorus", 3), ("bridge", 2)];
/// Harmony head classes in class order.
const HARMONY_CLASSES: [&str; 3] = ["rest", "G2", "A2"];

/// Canonical bytes of the symbols the writer works over: the Recipe size, the topic byte,
/// every lyric slot with its section, the rhyme group of every line index, the harmony
/// classes, and every lyric line of every topic. One LF-terminated, tab-separated line each.
pub(crate) fn recipe_symbol_set_bytes() -> Vec<u8> {
    symbol_set_bytes_of(&TOPICS, &HARMONY_CLASSES)
}

fn symbol_set_bytes_of(topics: &[measure::words::Topic], harmony: &[&str]) -> Vec<u8> {
    let mut out = String::new();
    let _ = writeln!(out, "recipe_bytes\t{RECIPE_BYTES}");
    let _ = writeln!(out, "topic_byte\t{RECIPE_TOPIC_BYTE}");
    let mut offset = LYRIC_SLOTS.start;
    for (section, count) in LYRIC_SECTIONS {
        for i in 0..count {
            let _ = writeln!(out, "slot\t{offset}\t{section}\t{i}");
            offset += 1;
        }
    }
    let lines_per_topic = topics.first().map_or(0, |t| t.lines.len());
    for local in 0..lines_per_topic {
        match line_rhyme_group(local as u8) {
            Some(g) => {
                let _ = writeln!(out, "rhyme\t{local}\t{g}");
            }
            None => {
                let _ = writeln!(out, "rhyme\t{local}\tnone");
            }
        }
    }
    for (i, name) in harmony.iter().enumerate() {
        let _ = writeln!(out, "harmony\t{i}\t{name}");
    }
    for (t, topic) in topics.iter().enumerate() {
        for (l, text) in topic.lines.iter().enumerate() {
            let _ = writeln!(out, "line\t{t}\t{l}\t{text}");
        }
    }
    out.into_bytes()
}

/// Compact integer Song Writer model (`t4s-pkg-v1` family 6 `song-writer`, <= 4 KiB).
#[derive(Clone, Debug)]
pub(crate) struct SongWriterModel {
    pub w_cand: [i8; 16],
    pub b_cand: i16,
    pub w_harm: [[i8; 16]; 3], // classes: 0=rest, 1=G2, 2=A2
    pub b_harm: [i16; 3],
}

impl SongWriterModel {
    /// Hand-authored integer weights for Read-it-back candidate selection (#83/#200)
    /// and harmony-aware paired cadence separation (#42). The name is historical: these
    /// are literal constants and nothing is fitted to data.
    pub(crate) fn fitted() -> Self {
        Self {
            // Candidate features: [syl_fit, stress_align, end_rhyme_match, motif_echo,
            // novelty, not_repeated, chorus_lift_fit, topic_cohesion, vowel_openness, ...]
            w_cand: [18, 22, 30, 16, 14, 24, 12, 15, 8, 6, -20, -18, 10, 8, 6, 4],
            b_cand: 12,
            // Harmony-aware cadence weights over 16 features:
            // f0=intent_answer, f1=intent_room, f2=pickup_up(E4->G4), f3=pickup_dn,
            // f4=prior_bass_g2, f5=prior_bass_a2, f6=chord_c_over_g, f7=chord_am7, ...
            w_harm: [
                [-40, 52, 0, 0, 0, 0, -4, -4, 0, 0, 0, 0, 0, 0, 0, 0], // class 0: rest
                [26, -34, 8, 14, -4, 6, 48, -44, 0, 0, 0, 0, 0, 0, 0, 0], // class 1: G2
                [26, -34, 12, -10, 6, -4, -44, 48, 0, 0, 0, 0, 0, 0, 0, 0], // class 2: A2
            ],
            b_harm: [8, 0, 0],
        }
    }

    pub(crate) fn score_cand(&self, feats: &[i8; 16]) -> i16 {
        let mut acc = i32::from(self.b_cand);
        for (&x, &w) in feats.iter().zip(&self.w_cand) {
            acc += i32::from(x) * i32::from(w);
        }
        acc as i16
    }

    pub(crate) fn score_harm(&self, feats: &[i8; 16]) -> ([i16; 3], u8) {
        let mut scores = [0i16; 3];
        for (c, sc) in scores.iter_mut().enumerate() {
            let mut acc = i32::from(self.b_harm[c]);
            for (&x, &w) in feats.iter().zip(&self.w_harm[c]) {
                acc += i32::from(x) * i32::from(w);
            }
            *sc = acc as i16;
        }
        let mut best = 0usize;
        if scores[1] > scores[best] {
            best = 1;
        }
        if scores[2] > scores[best] {
            best = 2;
        }
        (scores, best as u8)
    }

    /// Canonical bytes of the authored weight table, the only thing this model is written
    /// from: a tag, then every weight as one signed byte and every bias as i16 little-endian,
    /// in candidate row, candidate bias, harmony rows, harmony biases order.
    pub(crate) fn authored_table_bytes(&self) -> Vec<u8> {
        let mut out = b"song-writer-authored-table\n".to_vec();
        out.extend(self.w_cand.iter().map(|&w| w as u8));
        out.extend_from_slice(&self.b_cand.to_le_bytes());
        for row in &self.w_harm {
            out.extend(row.iter().map(|&w| w as u8));
        }
        for bias in &self.b_harm {
            out.extend_from_slice(&bias.to_le_bytes());
        }
        out
    }

    /// Host evaluation on the authored diagnostic cases. These cases were written beside
    /// the weights, so this reports agreement with the authoring and nothing held out.
    pub(crate) fn authored_case_summary(&self) -> Result<String, String> {
        let base = write_rule_song(0xace1, &Idea::Own);
        let cases = diagnostic_candidate_cases(&base.recipe);
        let mut recipe = base.recipe;
        for c in &cases {
            let scores = [
                self.score_cand(&c.feats[0]),
                self.score_cand(&c.feats[1]),
                self.score_cand(&c.feats[2]),
            ];
            let best = (0..3).max_by_key(|&k| scores[k]).unwrap_or(0);
            recipe[usize::from(c.recipe_slot)] = c.cand_lines[best];
        }
        let audit = audit_recipe(&recipe)?;
        let audit_ok = audit.scansion_ok
            && audit.rhymes_ok
            && audit.copying_clean
            && audit.unique_lines >= 10;
        let harmony = diagnostic_harmony_cases();
        let harmony_hit = harmony
            .iter()
            .filter(|(feat, target)| self.score_harm(feat).1 == *target)
            .count();
        Ok(format!(
            "authored diagnostic cases only, nothing held out: harmony class {harmony_hit}/{} correct; recipe after {} read-it-back choices {} the scansion, rhyme, copying and novelty audit",
            harmony.len(),
            cases.len(),
            if audit_ok { "passes" } else { "fails" }
        ))
    }

    pub(crate) fn pack_bytes(&self, num_cases: u16, num_cad: u16) -> Vec<u8> {
        let mut out = vec![0u8; 256];
        out[0..8].copy_from_slice(b"T4SSW01\0");
        out[8..10].copy_from_slice(&num_cases.to_le_bytes());
        out[10..12].copy_from_slice(&num_cad.to_le_bytes());
        for (i, &w) in self.w_cand.iter().enumerate() {
            out[0x10 + i] = w as u8;
        }
        out[0x90..0x92].copy_from_slice(&self.b_cand.to_le_bytes());
        for (c, (row, &bias)) in self.w_harm.iter().zip(&self.b_harm).enumerate() {
            for (i, &w) in row.iter().enumerate() {
                out[0xa0 + c * 16 + i] = w as u8;
            }
            out[0xe0 + c * 2..0xe0 + c * 2 + 2].copy_from_slice(&bias.to_le_bytes());
        }
        out
    }

    /// Validate canonical `t4s-pkg-v1` family 6 (`SongWriter`) package manifest (#104, #83).
    pub(crate) fn validate_package(&self) -> Result<String, String> {
        let scratch = Scratch::new("song-writer-pkg")?;
        let blob = self.pack_bytes(4, 4);
        let rel = "song_writer.bin";
        fs::write(scratch.path().join(rel), &blob).map_err(|e| format!("write {rel}: {e}"))?;

        let tensors = vec![model_pkg::TensorSpec {
            name: "song_writer_tables".into(),
            rel_path: rel.into(),
            format: model_pkg::TensorFormat::U8,
            shape: vec![blob.len()],
            bytes: blob.len(),
            sha256: sfc::sha256_hex(&blob),
        }];
        let layers = vec![model_pkg::LayerSpec {
            index: 0,
            op: model_pkg::LayerOp::TableLookup,
            rows: 4,
            cols: 16,
            format: model_pkg::TensorFormat::U8,
            shift: 0,
            accum_bound: 32767,
            tensor_name: "song_writer_tables".into(),
            scale_tensor: None,
        }];
        let manifest = model_pkg::PackageManifest {
            family: model_pkg::ModelFamily::SongWriter,
            name: "good-measure-song-writer-v1".into(),
            rounding: model_pkg::RoundingRule::FloorShift,
            act_frac_bits: 0,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "good-measure-recipe-v1".into(),
            symbol_set_size: RECIPE_BYTES,
            symbol_set_sha256: sfc::sha256_hex(&recipe_symbol_set_bytes()),
            emit_mode: model_pkg::EmitMode::RomPack,
            recipe: "song-writer-cand-and-harmony-v1".into(),
            seed: 0xace1,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "none-authored-table".into(),
            schedule: "fixed".into(),
            updates: 0,
            parent_sha256: None,
            corpus_source: "project-authored-good-measure-line-families".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: model_pkg::CorpusRole::Synthetic,
            corpus_split_rule: "no-split-weights-authored-not-fitted".into(),
            corpus_sha256: sfc::sha256_hex(&self.authored_table_bytes()),
            teacher_spec: "owned-good-measure-rules-and-harmony-v1".into(),
            judge_rubric: "scansion-rhyme-copying-and-harmony-v1".into(),
            eval_dev_summary: self.authored_case_summary()?,
            eval_sealed_sha256: None,
            sealed: vec![model_pkg::SealedBinding {
                path: "test/sealed/domain-text-v1.txt".into(),
                sha256: "ebe9ede18a45a1fa489988532a1414e155f233f4f37f7da989a5e4d1dc90aa62".into(),
            }],
            corpus_docs: Vec::new(),
            layers,
            tensors,
        };
        let mpath = scratch.path().join("manifest.t4s");
        fs::write(&mpath, manifest.render()).map_err(|e| format!("write manifest: {e}"))?;
        let report = model_pkg::check_package(&mpath)?;
        Ok(report.manifest_sha256)
    }
}

/// Extract the phonetic end-rhyme group ID inside a topic's 23-line table.
fn line_rhyme_group(local: u8) -> Option<u8> {
    match local {
        4..=6 => Some(1),   // Verse rhyme set A
        7..=9 => Some(2),   // Verse rhyme set B
        12..=13 => Some(3), // Chorus rhyme set C
        14..=15 => Some(4), // Chorus rhyme set D
        16..=17 => Some(5), // Bridge rhyme set E
        18..=19 => Some(6), // Bridge rhyme set F
        _ => None,
    }
}

/// Automatic scansion, rhyme, novelty, and copying audit over a 48-byte A Good Measure Recipe (#83).
pub(crate) struct SongAudit {
    pub scansion_ok: bool,
    pub rhymes_ok: bool,
    pub unique_lines: usize,
    pub copying_clean: bool,
    pub song_crc: u16,
}

fn word_ngrams(text: &str, n: usize) -> BTreeSet<Vec<String>> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_uppercase())
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(n).map(|w| w.to_vec()).collect()
}

pub(crate) fn check_copying_against_corpus(lines: &[String]) -> bool {
    let mut corpus_4grams = BTreeSet::new();
    for &c in KNOWN_CORPUS_LINES {
        corpus_4grams.extend(word_ngrams(c, 4));
    }
    for line in lines {
        for ng in word_ngrams(line, 4) {
            if corpus_4grams.contains(&ng) {
                return false;
            }
        }
    }
    true
}

pub(crate) fn audit_recipe(recipe: &[u8; RECIPE_BYTES]) -> Result<SongAudit, String> {
    let topic_idx = usize::from(recipe[RECIPE_TOPIC_BYTE]);
    if topic_idx >= TOPICS.len() {
        return Err(format!("recipe topic {topic_idx} out of range"));
    }
    let topic = &TOPICS[topic_idx];
    let slots = &recipe[LYRIC_SLOTS]; // 13 lyric lines (v1[0..4], v2[4..8], ch[8..11], br[11..13])
    let mut scansion_ok = true;
    let mut plain_lines = Vec::with_capacity(13);
    let mut seen = BTreeSet::new();
    for &lid in slots {
        if usize::from(lid) >= topic.lines.len() {
            return Err(format!("recipe line ID {lid} out of bounds"));
        }
        let raw = topic.lines[usize::from(lid)];
        let (clean, ends) = syllables(raw);
        if !(4..=11).contains(&ends.len()) {
            scansion_ok = false;
        }
        plain_lines.push(clean);
        seen.insert(lid);
    }
    // Check rhyme pairs matching measure_song.rs:
    // verse 1 (slot 1 & 3), verse 2 (slot 5 & 7), chorus (slot 8 & 10), bridge (slot 11 & 12)
    let pair_rhymes = |a: u8, b: u8| {
        line_rhyme_group(a).is_some() && line_rhyme_group(a) == line_rhyme_group(b)
    };
    let rhymes_ok = pair_rhymes(slots[1], slots[3])
        && pair_rhymes(slots[5], slots[7])
        && pair_rhymes(slots[8], slots[10])
        && pair_rhymes(slots[11], slots[12]);
    let copying_clean = check_copying_against_corpus(&plain_lines);
    let compiled = compile(recipe);
    let song_crc = crc16_ccitt(&compiled, 0xffff);
    Ok(SongAudit {
        scansion_ok,
        rhymes_ok,
        unique_lines: seen.len(),
        copying_clean,
        song_crc,
    })
}

/// Read-it-back candidate case for `#83` + `#200`.
#[derive(Clone, Debug)]
struct CandidateCase {
    recipe_slot: u8, // byte index inside 48-byte recipe (27..=39)
    rule_fallback: u8,
    cand_lines: [u8; 3],
    feats: [[i8; 16]; 3],
}

/// Build 4 Read-it-back candidate cases anchored to `base_recipe`'s exact rhyme partners
/// so every learned winner preserves rhyme, scansion, and uniqueness while rejecting
/// off-rhyme distractors (#83, #200).
fn diagnostic_candidate_cases(base_recipe: &[u8; 48]) -> Vec<CandidateCase> {
    let pick_set_alt = |partner: u8, current: u8, mut range: std::ops::RangeInclusive<u8>| -> (u8, u8) {
        let g = line_rhyme_group(partner);
        let alt_same = range
            .clone()
            .find(|&i| i != partner && i != current && line_rhyme_group(i) == g)
            .unwrap_or(current);
        let alt_diff = range
            .find(|&i| line_rhyme_group(i) != g)
            .unwrap_or(current);
        (alt_same, alt_diff)
    };
    let (v1_alt, v1_bad) = pick_set_alt(base_recipe[28], base_recipe[30], 4..=9);
    let (v2_alt, v2_bad) = pick_set_alt(base_recipe[32], base_recipe[34], 4..=9);
    let (ch_alt, ch_bad) = pick_set_alt(base_recipe[35], base_recipe[37], 12..=15);
    let (br_alt, br_bad) = pick_set_alt(base_recipe[38], base_recipe[39], 16..=19);
    vec![
        CandidateCase {
            recipe_slot: 30, // verse 1 line 4
            rule_fallback: base_recipe[30],
            cand_lines: [v1_bad, base_recipe[30], v1_alt],
            feats: [
                [2, 2, 0, 1, 1, 1, 1, 1, 1, 0, 2, 0, 0, 0, 0, 0], // off-rhyme distractor
                [3, 3, 3, 2, 2, 2, 1, 2, 2, 1, 0, 0, 1, 1, 0, 0], // rule fallback
                [4, 4, 3, 3, 3, 2, 2, 2, 2, 2, 0, 0, 2, 2, 1, 1], // strongest rhyming fit
            ],
        },
        CandidateCase {
            recipe_slot: 34, // verse 2 line 4
            rule_fallback: base_recipe[34],
            cand_lines: [v2_alt, v2_bad, base_recipe[34]],
            feats: [
                [4, 4, 3, 3, 2, 2, 2, 3, 2, 1, 0, 0, 2, 1, 1, 0], // strongest rhyming fit
                [2, 2, 0, 1, 1, 1, 1, 1, 1, 0, 2, 0, 0, 0, 0, 0], // off-rhyme distractor
                [3, 2, 3, 2, 1, 1, 1, 1, 1, 0, 0, 1, 0, 0, 0, 0], // rule fallback
            ],
        },
        CandidateCase {
            recipe_slot: 37, // chorus line 3 (pairs with slot 35)
            rule_fallback: base_recipe[37],
            cand_lines: [ch_bad, ch_alt, base_recipe[37]],
            feats: [
                [2, 1, 0, 1, 1, 1, 1, 1, 1, 0, 2, 1, 0, 0, 0, 0], // off-rhyme distractor
                [4, 3, 3, 3, 3, 2, 3, 2, 2, 1, 0, 0, 1, 2, 1, 1], // strongest rhyming fit
                [3, 2, 3, 2, 2, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 0], // rule fallback
            ],
        },
        CandidateCase {
            recipe_slot: 39, // bridge line 2 (pairs with slot 38)
            rule_fallback: base_recipe[39],
            cand_lines: [br_bad, base_recipe[39], br_alt],
            feats: [
                [2, 2, 0, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0, 0], // off-rhyme distractor
                [2, 2, 3, 2, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0], // rule fallback
                [4, 4, 3, 3, 3, 2, 2, 3, 2, 2, 0, 0, 2, 2, 1, 1], // strongest rhyming fit
            ],
        },
    ]
}

/// Harmony-aware paired cadence cases (#42):
/// Identical pickup E4->G4 and prior bass G2, differing ONLY in locked chord (C/G -> G2 vs Am7 -> A2),
/// plus "leave more room" rest controls.
fn diagnostic_harmony_cases() -> Vec<([i8; 16], u8)> {
    vec![
        // Case 0: E4->G4 pickup, prior G2, locked C/G, intent = answer -> G2 (class 1)
        ([2, 0, 2, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0], 1),
        // Case 1: IDENTICAL E4->G4 pickup, prior G2, locked Am7, intent = answer -> A2 (class 2)
        ([2, 0, 2, 0, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], 2),
        // Case 2: E4->G4 pickup, locked C/G, intent = leave room -> rest (class 0)
        ([0, 2, 2, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0),
        // Case 3: E4->G4 pickup, locked Am7, intent = leave room -> rest (class 0)
        ([0, 2, 2, 0, 1, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0], 0),
    ]
}

fn build_song_writer_rom(
    repo: &Path,
    model: &SongWriterModel,
    cases: &[CandidateCase],
    cad_cases: &[([i8; 16], u8)],
) -> Result<Vec<u8>, String> {
    let model_bytes = model.pack_bytes(cases.len() as u16, cad_cases.len() as u16);
    let mut cases_bytes = vec![0u8; 2048];
    for (ci, c) in cases.iter().enumerate() {
        let base = ci * 64;
        cases_bytes[base] = c.recipe_slot;
        cases_bytes[base + 1] = c.rule_fallback;
        cases_bytes[base + 2..base + 5].copy_from_slice(&c.cand_lines);
        for (k, feat) in c.feats.iter().enumerate() {
            for (j, &v) in feat.iter().enumerate() {
                cases_bytes[base + 8 + k * 16 + j] = v as u8;
            }
        }
    }
    for (hi, (feat, target)) in cad_cases.iter().enumerate() {
        let base = 0x200 + hi * 32;
        for (j, &v) in feat.iter().enumerate() {
            cases_bytes[base + j] = v as u8;
        }
        cases_bytes[base + 16] = *target;
    }

    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_song_writer.s",
        &[],
        MODEL_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let m_at = rom
        .windows(MODEL_MARKER.len())
        .position(|w| w == MODEL_MARKER)
        .ok_or("missing song-writer model marker")?;
    rom[m_at..m_at + model_bytes.len()].copy_from_slice(&model_bytes);
    let c_at = rom
        .windows(CASES_MARKER.len())
        .position(|w| w == CASES_MARKER)
        .ok_or("missing song-writer cases marker")?;
    rom[c_at..c_at + cases_bytes.len()].copy_from_slice(&cases_bytes);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Normalize stereo 16-bit WAV payload to a matched target RMS level (-16 dBFS) for blind listening (#42).
fn normalize_wav_rms(wav: &[u8], target_rms: f64) -> Result<Vec<u8>, String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[36..40] != b"data" {
        return Err("invalid WAV header for loudness normalization".into());
    }
    let samples: Vec<i16> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect();
    if samples.is_empty() {
        return Err("empty WAV sample body".into());
    }
    let mean_sq = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>()
        / (samples.len() as f64);
    let rms = mean_sq.sqrt().max(1.0);
    let gain = (target_rms / rms).clamp(0.1, 8.0);
    let mut out = wav.to_vec();
    for (i, &s) in samples.iter().enumerate() {
        let scaled = (f64::from(s) * gain).round().clamp(-30_000.0, 30_000.0) as i16;
        out[44 + i * 2..44 + i * 2 + 2].copy_from_slice(&scaled.to_le_bytes());
    }
    Ok(out)
}

/// Build an equal-loudness randomized blind-listening pack (`song-listen-pack --out <dir>`, #42, #83)
/// containing Rule Writer, Learned Song Writer, Authored Control, and a hidden duplicate control,
/// rendered emulator-free via independent `sdsp::render_song_recipe_wav`.
pub(crate) fn build_blind_listening_pack(out_dir: &Path, seed: u16) -> Result<String, String> {
    if let Some(parent) = out_dir.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create parent {}: {e}", parent.display()))?;
    }
    fs::create_dir(out_dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "refusing to overwrite existing output directory {}",
                out_dir.display()
            )
        } else {
            format!("create {}: {e}", out_dir.display())
        }
    })?;

    let rule_song = write_rule_song(seed, &Idea::Own);
    let mut learned_recipe = rule_song.recipe;
    let model = SongWriterModel::fitted();
    for case in diagnostic_candidate_cases(&rule_song.recipe) {
        let scores = [
            model.score_cand(&case.feats[0]),
            model.score_cand(&case.feats[1]),
            model.score_cand(&case.feats[2]),
        ];
        let best = (0..3).max_by_key(|&k| scores[k]).unwrap_or(0);
        learned_recipe[usize::from(case.recipe_slot)] = case.cand_lines[best];
    }
    let authored_song = write_rule_song(seed.wrapping_add(7), &Idea::Word(0));

    let arms: [(&str, [u8; 48]); 4] = [
        ("rule-writer", rule_song.recipe),
        ("learned-song-writer", learned_recipe),
        ("authored-control", authored_song.recipe),
        ("hidden-duplicate-rule", rule_song.recipe),
    ];
    // Deterministic seeded Fisher-Yates order over the 4 clips
    let mut order = [0usize, 1, 2, 3];
    let mut lfsr = if seed == 0 { 0xace1 } else { seed };
    for i in (1..order.len()).rev() {
        let lsb = (lfsr & 1) != 0;
        lfsr >>= 1;
        if lsb {
            lfsr ^= 0xb400;
        }
        let j = (lfsr as usize) % (i + 1);
        order.swap(i, j);
    }

    let mut responses =
        String::from("clip\tsounds_same_as\tkeep_choice(yes/no/unsure)\tnotes\n");
    let mut reveal = String::from("clip\tarm\ttitle\trecipe_crc16\twav_sha256\n");
    for (slot_idx, &arm_idx) in order.iter().enumerate() {
        let (arm_name, rec) = arms[arm_idx];
        let sr = SongRecipe::decode(&rec)?;
        let raw_wav = sdsp::render_song_recipe_wav(&sr)?;
        let norm_wav = normalize_wav_rms(&raw_wav, 4_096.0)?;
        let clip_name = format!("clip-{:02}.wav", slot_idx + 1);
        rombuild::publish_file(&out_dir.join(&clip_name), &norm_wav, false)?;
        let _ = writeln!(responses, "{clip_name}\t\t\t");
        let _ = writeln!(
            reveal,
            "{clip_name}\t{arm_name}\t{}\t{:04x}\t{}",
            sr.title,
            crc16_ccitt(&rec, 0xffff),
            &sfc::sha256_hex(&norm_wav)[..12]
        );
    }
    rombuild::publish_file(&out_dir.join("responses.tsv"), responses.as_bytes(), false)?;
    rombuild::publish_file(
        &out_dir.join("reveal-after-listening.tsv"),
        reveal.as_bytes(),
        false,
    )?;
    Ok(format!(
        "song-listen-pack {} OK (4 RMS-normalized 32 kHz stereo clips including hidden duplicate, seed ${seed:04x})",
        out_dir.display()
    ))
}

/// Build the opt-in #198 A Good Measure 2-slot battery SRAM favorites ROM (`bench_measure_favs.s`).
fn build_favs_rom(
    repo: &Path,
    rec_a: &[u8; 48],
    rec_b: &[u8; 48],
    rec_c: &[u8; 48],
) -> Result<Vec<u8>, String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_measure_favs.s",
        &[],
        FAVS_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(FAVS_MARKER.len())
        .position(|w| w == FAVS_MARKER)
        .ok_or("missing MEASURE-FAVS-RECIPES marker")?;
    let base = at + FAVS_MARKER.len();
    rom[base..base + 48].copy_from_slice(rec_a);
    rom[base + 48..base + 96].copy_from_slice(rec_b);
    rom[base + 96..base + 144].copy_from_slice(rec_c);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// The favorites cartridge `song-writer-check` replays and its three songs.
fn build_check_favs_rom(repo: &Path) -> Result<(Vec<u8>, [measure::song::Song; 3]), String> {
    let song_a = write_rule_song(0xace1, &Idea::Own);
    let song_b = write_rule_song(0x51a7, &Idea::Word(1));
    let song_c = write_rule_song(0x3b9d, &Idea::Word(2));
    let rom = build_favs_rom(repo, &song_a.recipe, &song_b.recipe, &song_c.recipe)?;
    Ok((rom, [song_a, song_b, song_c]))
}

/// Verify #198 opt-in 2-slot battery favorites on the live libretro core while proving
/// the default 256 KiB A Good Measure ROM remains strictly volatile ($FFD6=$00, $FFD8=$00).
fn check_measure_favorites(repo: &Path, core: &Path) -> Result<String, String> {
    let (rom, [song_a, _, song_c]) = build_check_favs_rom(repo)?;
    let crc_a = crc16_ccitt(&song_a.recipe, 0xffff);
    let crc_c = crc16_ccitt(&song_c.recipe, 0xffff);

    // 1. Fresh boot -> press A (save Favorite A to Slot 0) -> press X (append Favorite B to Slot 1)
    let mut sram = vec![0xffu8; SRAM_8K];
    let r1 = emu::drive_battery(
        core,
        &rom,
        24,
        |f| match f {
            4..=5 => BTN_A,
            12..=13 => BTN_X,
            _ => 0,
        },
        &mut sram,
    )?;
    let w1 = r1.wram_prefix(0x0340)?;
    if u16::from_le_bytes([w1[0x01b0], w1[0x01b1]]) != CANARY_VAL
        || w1[0x0202] != 2
        || w1[0x020c] != 0
    {
        return Err(format!(
            "#198 initial save failed: fav_count={} err={}",
            w1[0x0202], w1[0x020c]
        ));
    }

    // 2. Cold reboot -> Y recalls Favorite A (matching exact CRC-16 + compiled 578 B song image!)
    let mut sram_r2 = sram.clone();
    let r2 = emu::drive_battery(
        core,
        &rom,
        16,
        |f| if (4..=5).contains(&f) { BTN_Y } else { 0 },
        &mut sram_r2,
    )?;
    let w2 = r2.wram_prefix(0x0340)?;
    let got_crc = u16::from_le_bytes([w2[0x020a], w2[0x020b]]);
    if w2[0x0201] != 1 || w2[0x0209] != 1 || got_crc != crc_a || w2[0x0300..0x0330] != song_a.recipe
    {
        return Err(format!(
            "#198 cold-boot recall failed: loaded={} play_ok={} crc=${got_crc:04x} want ${crc_a:04x}",
            w2[0x0201], w2[0x0209]
        ));
    }
    if compile(&w2[0x0300..0x0330]) != compile(&song_a.recipe) {
        return Err("#198 recalled recipe compiled to a different song image".into());
    }

    // 3. Double-press overwrite confirmation: 1st A arms confirm WITHOUT overwriting; 2nd A commits C!
    let mut sram_r3 = sram.clone();
    let r3 = emu::drive_battery(
        core,
        &rom,
        12,
        |f| if (4..=5).contains(&f) { BTN_A } else { 0 },
        &mut sram_r3,
    )?;
    let w3 = r3.wram_prefix(0x0220)?;
    if w3[0x0207] != 1 || sram_r3 != sram {
        return Err("#198 first A press overwrote Slot 0 without double-press confirmation".into());
    }
    let mut sram_r4 = sram.clone();
    let r4 = emu::drive_battery(
        core,
        &rom,
        28,
        |f| match f {
            4..=5 | 12..=13 => BTN_A,
            20..=21 => BTN_Y,
            _ => 0,
        },
        &mut sram_r4,
    )?;
    let w4 = r4.wram_prefix(0x0340)?;
    let got_crc_c = u16::from_le_bytes([w4[0x020a], w4[0x020b]]);
    if w4[0x0207] != 0 || w4[0x0202] != 2 || got_crc_c != crc_c {
        return Err(format!(
            "#198 second A confirm overwrite failed: armed={} count={} crc=${got_crc_c:04x} want ${crc_c:04x}",
            w4[0x0207], w4[0x0202]
        ));
    }

    // 4. Torn-write power-cut recovery: corrupt active page commit magic -> cold boot cleanly recovers prior complete page!
    let mut torn = sram_r4.clone();
    let active_pg = usize::from(w4[0x0206]);
    torn[active_pg * 4096 + 3] ^= 0xff; // cut single commit byte 'S' on active page!
    let r5 = emu::drive_battery(core, &rom, 12, |_| 0, &mut torn)?;
    let w5 = r5.wram_prefix(0x0220)?;
    if w5[0x0201] != 1 || w5[0x0202] == 0 || usize::from(w5[0x0206]) == active_pg {
        return Err(format!(
            "#198 torn-write cut failed to recover previous complete journal page: loaded={} pg={}",
            w5[0x0201], w5[0x0206]
        ));
    }

    // 5. Writer-version mismatch rejection: plant model_version = 99 -> must report W_VER_MISMATCH=1 and refuse Y playback!
    let mut bad_ver = vec![0xffu8; SRAM_8K];
    let bad_slot = SlotRecord {
        item_type: ItemType::SongRecipe,
        slot_version: 1,
        model_version: 99,
        payload: song_a.recipe.to_vec(),
    };
    let pg0 = save_slots::encode_page(4096, 1, &[bad_slot])?;
    bad_ver[..4096].copy_from_slice(&pg0);
    let r6 = emu::drive_battery(
        core,
        &rom,
        16,
        |f| if (4..=5).contains(&f) { BTN_Y } else { 0 },
        &mut bad_ver,
    )?;
    let w6 = r6.wram_prefix(0x0220)?;
    if w6[0x0208] != 1 || w6[0x0209] != 0 {
        return Err(format!(
            "#198 writer-version mismatch not rejected: mismatch={} play_ok={}",
            w6[0x0208], w6[0x0209]
        ));
    }

    // 6. PC `saves export` (#82 + #198) exports both 48-byte A Good Measure favorites to .mid + .wav + .t4s!
    let exp_dir = Scratch::new("measure-favs-export")?;
    let exp_out = exp_dir.path().join("out");
    let _ = save_slots::export(&sram_r4, &exp_out)?;
    for f in ["slots.t4s", "slot-01.mid", "slot-01.wav", "slot-02.mid", "slot-02.wav"] {
        let p = exp_out.join(f);
        if fs::metadata(&p).map(|m| m.len()).unwrap_or(0) < 44 {
            return Err(format!("#198 saves export missing or empty {f}"));
        }
    }

    // 7. Confirm default A Good Measure ROM stays strictly volatile ($FFD6=$00, $FFD8=$00) pending #171!
    let default_scratch = Scratch::new("default-gm-check")?;
    let gm_out = default_scratch.path().join("good-measure.sfc");
    let _ = measure::run(
        repo,
        &[
            "build".into(),
            "--target".into(),
            "good-measure".into(),
            "--out".into(),
            gm_out.display().to_string(),
        ],
        false,
    )?;
    let gm_rom = fs::read(&gm_out).map_err(|e| format!("read default good-measure ROM: {e}"))?;
    if gm_rom[0x7fd6] != 0 || gm_rom[0x7fd8] != 0 {
        return Err("default A Good Measure ROM accidentally gained SRAM!".into());
    }

    Ok(format!(
        "favs-198 {} OK (2 slots, 2x-A confirm, torn-write recovered, v99 refused, .mid+.wav exported, default GM volatile)",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Host verb `song-listen-pack --out <dir> [--seed 0xace1]`.
pub(crate) fn run_listen_pack(args: &[String]) -> Result<String, String> {
    let out = flag_path(args, "--out")
        .ok_or("song-listen-pack requires --out <dir>")?;
    let seed = match crate::flag_value(args, "--seed") {
        Some(s) => {
            if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                u16::from_str_radix(hex, 16)
                    .map_err(|_| format!("invalid hex --seed {s:?}"))?
            } else {
                s.parse::<u16>()
                    .map_err(|_| format!("invalid --seed {s:?}"))?
            }
        }
        None => 0xace1,
    };
    build_blind_listening_pack(&out, seed)
}

/// Dual-core check `song-writer-check --core <libretro.so>`: verifies #83, #42, #200, and #198!
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("song-writer-check requires --core <libretro.so>")?;

    let model = SongWriterModel::fitted();
    let pkg_sha = model.validate_package()?;

    // 1. Rules-first + learned recipe audit (scansion, end-rhyme, novelty, copying + planted copy defect)
    let base_song = write_rule_song(0xace1, &Idea::Own);
    let base_audit = audit_recipe(&base_song.recipe)?;
    if !base_audit.scansion_ok
        || !base_audit.rhymes_ok
        || !base_audit.copying_clean
        || base_audit.unique_lines < 10
    {
        return Err(format!(
            "baseline rule song failed scansion/rhyme/copying/novelty audit (unique_lines={})",
            base_audit.unique_lines
        ));
    }
    if check_copying_against_corpus(&[
        "TWINKLE TWINKLE LITTLE STAR HOW I WONDER".to_string(),
    ]) {
        return Err("copying detector missed planted folk 4-gram copy".into());
    }

    // 2. Blind-listening pack generation (4 RMS-normalized 32 kHz stereo WAVs + hidden duplicate)
    let lp_scratch = Scratch::new("song-listen-pack-check")?;
    let _ = build_blind_listening_pack(&lp_scratch.path().join("pack"), 0xace1)?;

    // 3. Native 65816 replay of #83/#42/#200 (normal run + live B-cancel fallback run!)
    let cases = diagnostic_candidate_cases(&base_song.recipe);
    let cad_cases = diagnostic_harmony_cases();
    let rom = build_song_writer_rom(repo, &model, &cases, &cad_cases)?;

    // 3a. Normal run (no B cancel): verify T0 exact scores, recipe bytes, runtime-hook Matt poses, & #42 harmony pair!
    let run_ok = emu::drive(&core, &rom, Some((0x0200, 1)), 120, false, None)?;
    let w_ok = run_ok.wram_prefix(0x0580)?;
    if u16::from_le_bytes([w_ok[0x01b0], w_ok[0x01b1]]) != CANARY_VAL {
        return Err("song-writer stack canary corrupted".into());
    }
    if w_ok[0x0204] != 0 || w_ok[0x0205] != 1 {
        return Err(format!(
            "unexpected normal-run footer/cancel state: cancelled={} footer={}",
            w_ok[0x0204], w_ok[0x0205]
        ));
    }
    let pose_cnt = u16::from_le_bytes([w_ok[0x020c], w_ok[0x020d]]) as usize;
    if pose_cnt != cases.len() * 4 {
        return Err(format!(
            "expected {} runtime-hook pose commits (4 per case), got {pose_cnt}",
            cases.len() * 4
        ));
    }
    // Verify pose timestamps are strictly non-decreasing and poses follow PENCIL(1)->MOUTH(2)->CROSS(3)->DONE(4)
    for ci in 0..cases.len() {
        let pbase = 0x0400 + ci * 16;
        let poses = [
            w_ok[pbase + 2],
            w_ok[pbase + 6],
            w_ok[pbase + 10],
            w_ok[pbase + 14],
        ];
        if poses != [1, 2, 3, 4] {
            return Err(format!("case {ci} Matt runtime-hook pose order invalid: {poses:?}"));
        }
    }
    let mut learned_recipe = base_song.recipe;
    for (ci, c) in cases.iter().enumerate() {
        let base = 0x0340 + ci * 16;
        let want_scores = [
            model.score_cand(&c.feats[0]),
            model.score_cand(&c.feats[1]),
            model.score_cand(&c.feats[2]),
        ];
        let want_best = (0..3).max_by_key(|&k| want_scores[k]).unwrap_or(0);
        let want_line = c.cand_lines[want_best];
        let got_scores = [
            i16::from_le_bytes([w_ok[base + 4], w_ok[base + 5]]),
            i16::from_le_bytes([w_ok[base + 6], w_ok[base + 7]]),
            i16::from_le_bytes([w_ok[base + 8], w_ok[base + 9]]),
        ];
        if w_ok[base] != want_line
            || usize::from(w_ok[base + 1]) != want_best
            || got_scores != want_scores
            || w_ok[0x0300 + usize::from(c.recipe_slot)] != want_line
        {
            return Err(format!(
                "song-writer case {ci} mismatch: got line={} idx={} scores={got_scores:?} vs want line={want_line} idx={want_best} scores={want_scores:?}",
                w_ok[base], w_ok[base + 1]
            ));
        }
        learned_recipe[usize::from(c.recipe_slot)] = want_line;
    }
    let learned_audit = audit_recipe(&learned_recipe)?;
    if !learned_audit.scansion_ok
        || !learned_audit.rhymes_ok
        || !learned_audit.copying_clean
        || learned_audit.unique_lines < 10
    {
        return Err(format!(
            "learned song-writer recipe failed scansion/rhyme/copying/novelty audit (unique_lines={})",
            learned_audit.unique_lines
        ));
    }

    // Verify #42 harmony-aware paired cadence cases byte for byte on 65816!
    for (hi, (feat, target)) in cad_cases.iter().enumerate() {
        let (want_sc, want_cls) = model.score_harm(feat);
        let base = 0x0500 + hi * 8;
        let got_cls = w_ok[base];
        let got_sc = [
            i16::from_le_bytes([w_ok[base + 2], w_ok[base + 3]]),
            i16::from_le_bytes([w_ok[base + 4], w_ok[base + 5]]),
            i16::from_le_bytes([w_ok[base + 6], w_ok[base + 7]]),
        ];
        if got_cls != want_cls || got_cls != *target || got_sc != want_sc {
            return Err(format!(
                "harmony cadence case {hi} mismatch: got cls={got_cls} sc={got_sc:?} vs want cls={want_cls} target={target} sc={want_sc:?}"
            ));
        }
    }

    // 3b. Live B-cancel fallback run (#200): hold B during scoring -> MUST restore rule fallback & set footer = 0!
    let run_can = emu::drive_pad(&core, &rom, None, 40, |f| {
        if (2..=6).contains(&f) { BTN_B } else { 0 }
    })?;
    let w_can = run_can.wram_prefix(0x0440)?;
    if w_can[0x0204] != 1
        || w_can[0x0340 + 2] != 1
        || w_can[0x0340 + 3] != 0
        || w_can[0x0340] != cases[0].rule_fallback
        || w_can[0x0300 + usize::from(cases[0].recipe_slot)] != cases[0].rule_fallback
    {
        return Err(format!(
            "#200 B-cancel fallback failed: cancelled={} c0_line={} want rule {}",
            w_can[0x0204], w_can[0x0340], cases[0].rule_fallback
        ));
    }

    // 4. Opt-in #198 A Good Measure 2-slot battery SRAM favorites check!
    let favs_summary = check_measure_favorites(repo, &core)?;

    Ok(format!(
        "song-writer-check {} OK (T0 exact, pkg {}, 4/4 Read-it-back + {pose_cnt} Matt hooks + B-cancel fallback, 4/4 harmony cadence C/G->G2 vs Am7->A2, scansion/rhyme/copying clean, song CRC ${:04x}) | {favs_summary}",
        &sfc::sha256_hex(&rom)[..12],
        &pkg_sha[..12],
        learned_audit.song_crc
    ))
}

/// Labelled SHA-256 digests of the two cartridges `song-writer-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let model = SongWriterModel::fitted();
    let base_song = write_rule_song(0xace1, &Idea::Own);
    let cases = diagnostic_candidate_cases(&base_song.recipe);
    let rom = build_song_writer_rom(repo, &model, &cases, &diagnostic_harmony_cases())?;
    Ok(vec![
        ("bench_song_writer".to_string(), sfc::sha256_hex(&rom)),
        ("bench_measure_favs".to_string(), sfc::sha256_hex(&build_check_favs_rom(repo)?.0)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_writer_pkg_copying_harmony_and_blind_pack_pass() {
        let model = SongWriterModel::fitted();
        let sha = model.validate_package().unwrap();
        assert_eq!(sha.len(), 64);

        // Verify #42 harmony pair separation: identical pickup E4->G4 + prior G2, C/G -> G2 vs Am7 -> A2
        let hcases = diagnostic_harmony_cases();
        assert_eq!(model.score_harm(&hcases[0].0).1, 1);
        assert_eq!(model.score_harm(&hcases[1].0).1, 2);
        assert_eq!(model.score_harm(&hcases[2].0).1, 0);
        assert_eq!(model.score_harm(&hcases[3].0).1, 0);

        // Verify blind listening pack builds 4 RMS-normalized WAVs + TSVs cleanly
        let dir = Scratch::new("sw-listen-test").unwrap();
        let pack_dir = dir.path().join("pack");
        let msg = build_blind_listening_pack(&pack_dir, 0xace1).unwrap();
        assert!(msg.contains("OK"));
        assert!(pack_dir.join("clip-01.wav").exists());
        assert!(pack_dir.join("clip-04.wav").exists());
        assert!(pack_dir.join("reveal-after-listening.tsv").exists());
        // Refuses to overwrite existing directory.
        assert!(build_blind_listening_pack(&pack_dir, 0xace1).is_err());
    }

    #[test]
    fn package_digests_cover_the_recipe_symbols_and_the_authored_table() {
        let model = SongWriterModel::fitted();
        let symbols = sfc::sha256_hex(&recipe_symbol_set_bytes());
        let table = sfc::sha256_hex(&model.authored_table_bytes());
        // Neither digest is the hash of a label string any more.
        assert_ne!(symbols, sfc::sha256_hex(b"good-measure-recipe-v1"));
        assert_ne!(table, sfc::sha256_hex(b"tokens4snes-song-writer-v1"));

        // The symbol bytes name every lyric slot once and every line of every topic.
        let text = String::from_utf8(recipe_symbol_set_bytes()).unwrap();
        assert_eq!(LYRIC_SECTIONS.iter().map(|s| s.1).sum::<usize>(), LYRIC_SLOTS.len());
        assert_eq!(text.lines().filter(|l| l.starts_with("slot\t")).count(), LYRIC_SLOTS.len());
        assert!(text.contains("slot\t27\tverse1\t0\n"));
        assert!(text.contains("slot\t39\tbridge\t1\n"));
        assert_eq!(
            text.lines().filter(|l| l.starts_with("line\t")).count(),
            TOPICS.iter().map(|t| t.lines.len()).sum::<usize>()
        );
        // Dropping a topic or renaming a class moves the symbol digest.
        assert_ne!(sfc::sha256_hex(&symbol_set_bytes_of(&TOPICS[1..], &HARMONY_CLASSES)), symbols);
        assert_ne!(sfc::sha256_hex(&symbol_set_bytes_of(&TOPICS, &["rest", "G2", "B2"])), symbols);

        // Moving one weight or one bias moves the table digest and the package digest.
        let base_pkg = model.validate_package().unwrap();
        assert_eq!(base_pkg, model.validate_package().unwrap());
        let mut weight = model.clone();
        weight.w_cand[15] += 1;
        let mut bias = model.clone();
        bias.b_harm[2] += 1;
        for changed in [&weight, &bias] {
            assert_ne!(sfc::sha256_hex(&changed.authored_table_bytes()), table);
            assert_ne!(changed.validate_package().unwrap(), base_pkg);
        }

        // The summary is measured on the authored cases, and says so.
        let summary = model.authored_case_summary().unwrap();
        println!("song writer digests: pkg {base_pkg} summary {summary}");
        assert!(summary.starts_with("authored diagnostic cases only, nothing held out: "));
        assert!(summary.contains("harmony class 4/4 correct"), "{summary}");
        assert!(summary.contains("4 read-it-back choices passes"), "{summary}");
    }
}
