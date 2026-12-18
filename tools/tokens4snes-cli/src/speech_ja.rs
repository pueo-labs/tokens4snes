//! Japanese kana-only line families, mora-based BPE, deterministic kana-to-mora
//! parsing, high-vowel devoicing, Tokyo pitch-accent front end, and the JSUT-free
//! timing fit path (#80, #77, docs/models/japanese-support.md Dec 2026 decisions).
//!
//! Evidence scope: no real Kokoro, Common Voice or ITA alignment is in this
//! repository. The only timing rows fitted here come from
//! `synthetic_timing_fixture_events`, a formula. The fit therefore recovers a
//! synthetic generator: it proves the fit, the 128-byte table packing and the
//! integer 65816 lookup work end to end, and says nothing about real speech.
//!
//! Owner decisions enforced in code:
//! - JSUT (and JVS/JSSS/ReazonSpeech) are retired and rejected by provenance checks.
//! - Timing fits accept only permitted source tags (Kokoro Speech Dataset PD,
//!   Common Voice JA CC0, ITA corpus Unlicense, an owned fixture, or the
//!   synthetic timing fixture). Generated rows carry the synthetic tag only.
//! - Generated Japanese text is NFC katakana only with wakachigaki spaces (zero kanji).

use crate::{emu, flag_path, night_ja, rombuild, sfc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MODEL_MARKER: &[u8] = b"T4S-SPEECH-JA-MODEL\0";
const CASES_MARKER: &[u8] = b"T4S-SPEECH-JA-CASES\0";
const CANARY_VAL: u16 = 0xac35;

/// Permitted timing corpus sources (Dec 2026 owner decision; JSUT dropped).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PermittedSource {
    KokoroPublicDomain,
    CommonVoiceJaCc0,
    ItaCorpusUnlicense,
    OwnedFixture,
    /// Rows emitted by `synthetic_timing_fixture_events`. Not speech data.
    SyntheticFixture,
}

/// Source tag for the generated timing rows. It is the only tag this module
/// passes to `fit_permitted_timing`, because no real alignment is in the tree.
pub(crate) const SYNTHETIC_TIMING_SOURCE: &str = "synthetic-timing-fixture";

pub(crate) fn verify_timing_source(tag: &str) -> Result<PermittedSource, String> {
    let lower = tag.trim().to_ascii_lowercase();
    for forbidden in ["jsut", "jvs", "jsss", "reazonspeech", "kanjium", "ojad"] {
        if lower.contains(forbidden) {
            return Err(format!(
                "source {tag:?} rejected: {forbidden} is retired/non-commercial (Dec 2026 owner decision)"
            ));
        }
    }
    match lower.as_str() {
        "kokoro" | "kokoro-pd" | "kokoro-public-domain" => Ok(PermittedSource::KokoroPublicDomain),
        "common-voice-ja" | "cv-ja" | "cv-ja-cc0" => Ok(PermittedSource::CommonVoiceJaCc0),
        "ita" | "ita-unlicense" => Ok(PermittedSource::ItaCorpusUnlicense),
        "owned-fixture" | "fixture" => Ok(PermittedSource::OwnedFixture),
        SYNTHETIC_TIMING_SOURCE => Ok(PermittedSource::SyntheticFixture),
        _ => Err(format!(
            "unrecognized Japanese timing source {tag:?}; expected kokoro-pd, cv-ja-cc0, ita-unlicense, owned-fixture, or {SYNTHETIC_TIMING_SOURCE}"
        )),
    }
}

// ------------------------------------------------------------ Kana Table (IDs 1..=78, 0=space)

/// Canonical katakana inventory aligned with `night_ja.rs` 8x8 tile font plus small ョ.
/// Flags: b0=voiceless onset, b1=youon base (i-row), b2=small_y (ャ/ュ/ョ), b3=Q (ッ), b4=N (ン), b5=LONG (ー).
#[derive(Clone, Copy, Debug)]
struct KanaMeta {
    ch: char,
    class: u8, // 0..15 phone class
    vowel: u8, // 0=none, 1=a, 2=i, 3=u, 4=e, 5=o
    flags: u8,
}

const F_VL: u8 = 0x01; // voiceless onset consonant
const F_YB: u8 = 0x02; // youon base
const F_SY: u8 = 0x04; // small ャ/ュ/ョ
const F_Q: u8 = 0x08;  // ッ
const F_N: u8 = 0x10;  // ン
const F_LG: u8 = 0x20; // ー

const KANA_TABLE: &[KanaMeta] = &[
    // 1..5 vowels (class 0..4)
    KanaMeta { ch: 'ア', class: 0, vowel: 1, flags: 0 },
    KanaMeta { ch: 'イ', class: 1, vowel: 2, flags: 0 },
    KanaMeta { ch: 'ウ', class: 2, vowel: 3, flags: 0 },
    KanaMeta { ch: 'エ', class: 3, vowel: 4, flags: 0 },
    KanaMeta { ch: 'オ', class: 4, vowel: 5, flags: 0 },
    // 6..10 K (class 5, voiceless)
    KanaMeta { ch: 'カ', class: 5, vowel: 1, flags: F_VL },
    KanaMeta { ch: 'キ', class: 5, vowel: 2, flags: F_VL | F_YB },
    KanaMeta { ch: 'ク', class: 5, vowel: 3, flags: F_VL },
    KanaMeta { ch: 'ケ', class: 5, vowel: 4, flags: F_VL },
    KanaMeta { ch: 'コ', class: 5, vowel: 5, flags: F_VL },
    // 11..15 S (class 6, voiceless)
    KanaMeta { ch: 'サ', class: 6, vowel: 1, flags: F_VL },
    KanaMeta { ch: 'シ', class: 6, vowel: 2, flags: F_VL | F_YB },
    KanaMeta { ch: 'ス', class: 6, vowel: 3, flags: F_VL },
    KanaMeta { ch: 'セ', class: 6, vowel: 4, flags: F_VL },
    KanaMeta { ch: 'ソ', class: 6, vowel: 5, flags: F_VL },
    // 16..20 T (class 7, voiceless)
    KanaMeta { ch: 'タ', class: 7, vowel: 1, flags: F_VL },
    KanaMeta { ch: 'チ', class: 7, vowel: 2, flags: F_VL | F_YB },
    KanaMeta { ch: 'ツ', class: 7, vowel: 3, flags: F_VL },
    KanaMeta { ch: 'テ', class: 7, vowel: 4, flags: F_VL },
    KanaMeta { ch: 'ト', class: 7, vowel: 5, flags: F_VL },
    // 21..25 N (class 8)
    KanaMeta { ch: 'ナ', class: 8, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ニ', class: 8, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ヌ', class: 8, vowel: 3, flags: 0 },
    KanaMeta { ch: 'ネ', class: 8, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ノ', class: 8, vowel: 5, flags: 0 },
    // 26..30 H (class 9, voiceless)
    KanaMeta { ch: 'ハ', class: 9, vowel: 1, flags: F_VL },
    KanaMeta { ch: 'ヒ', class: 9, vowel: 2, flags: F_VL | F_YB },
    KanaMeta { ch: 'フ', class: 9, vowel: 3, flags: F_VL },
    KanaMeta { ch: 'ヘ', class: 9, vowel: 4, flags: F_VL },
    KanaMeta { ch: 'ホ', class: 9, vowel: 5, flags: F_VL },
    // 31..35 M (class 10)
    KanaMeta { ch: 'マ', class: 10, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ミ', class: 10, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ム', class: 10, vowel: 3, flags: 0 },
    KanaMeta { ch: 'メ', class: 10, vowel: 4, flags: 0 },
    KanaMeta { ch: 'モ', class: 10, vowel: 5, flags: 0 },
    // 36..38 Y (class 11)
    KanaMeta { ch: 'ヤ', class: 11, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ユ', class: 11, vowel: 3, flags: 0 },
    KanaMeta { ch: 'ヨ', class: 11, vowel: 5, flags: 0 },
    // 39..43 R (class 12)
    KanaMeta { ch: 'ラ', class: 12, vowel: 1, flags: 0 },
    KanaMeta { ch: 'リ', class: 12, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ル', class: 12, vowel: 3, flags: 0 },
    KanaMeta { ch: 'レ', class: 12, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ロ', class: 12, vowel: 5, flags: 0 },
    // 44..45 W (class 11)
    KanaMeta { ch: 'ワ', class: 11, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ヲ', class: 4, vowel: 5, flags: 0 },
    // 46..51 special: ン(14), ー(0), ッ(15), ャ, ュ, ョ
    KanaMeta { ch: 'ン', class: 14, vowel: 0, flags: F_N },
    KanaMeta { ch: 'ー', class: 0, vowel: 0, flags: F_LG },
    KanaMeta { ch: 'ッ', class: 15, vowel: 0, flags: F_Q },
    KanaMeta { ch: 'ャ', class: 11, vowel: 1, flags: F_SY },
    KanaMeta { ch: 'ュ', class: 11, vowel: 3, flags: F_SY },
    KanaMeta { ch: 'ョ', class: 11, vowel: 5, flags: F_SY },
    // 52..71 voiced G/Z/D/B (class 13)
    KanaMeta { ch: 'ガ', class: 13, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ギ', class: 13, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'グ', class: 13, vowel: 3, flags: 0 },
    KanaMeta { ch: 'ゲ', class: 13, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ゴ', class: 13, vowel: 5, flags: 0 },
    KanaMeta { ch: 'ザ', class: 13, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ジ', class: 13, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ズ', class: 13, vowel: 3, flags: 0 },
    KanaMeta { ch: 'ゼ', class: 13, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ゾ', class: 13, vowel: 5, flags: 0 },
    KanaMeta { ch: 'ダ', class: 13, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ヂ', class: 13, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ヅ', class: 13, vowel: 3, flags: 0 },
    KanaMeta { ch: 'デ', class: 13, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ド', class: 13, vowel: 5, flags: 0 },
    KanaMeta { ch: 'バ', class: 13, vowel: 1, flags: 0 },
    KanaMeta { ch: 'ビ', class: 13, vowel: 2, flags: F_YB },
    KanaMeta { ch: 'ブ', class: 13, vowel: 3, flags: 0 },
    KanaMeta { ch: 'ベ', class: 13, vowel: 4, flags: 0 },
    KanaMeta { ch: 'ボ', class: 13, vowel: 5, flags: 0 },
    // 72..76 voiceless P (class 7, voiceless)
    KanaMeta { ch: 'パ', class: 7, vowel: 1, flags: F_VL },
    KanaMeta { ch: 'ピ', class: 7, vowel: 2, flags: F_VL | F_YB },
    KanaMeta { ch: 'プ', class: 7, vowel: 3, flags: F_VL },
    KanaMeta { ch: 'ペ', class: 7, vowel: 4, flags: F_VL },
    KanaMeta { ch: 'ポ', class: 7, vowel: 5, flags: F_VL },
];

pub(crate) fn kana_id(ch: char) -> Option<u8> {
    if ch == ' ' {
        return Some(0);
    }
    KANA_TABLE
        .iter()
        .position(|k| k.ch == ch)
        .map(|i| (i + 1) as u8)
}

// ------------------------------------------------------------ Authored Kana-Only Line Families & State Cards (#80)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClueKind {
    VoiceStamp,
    ThreePulses,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JaStateCard {
    pub clue: ClueKind,
    pub lamp_lit: bool,
    pub pulse_count: u8,
    pub corrected: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct JaLineFamily {
    pub line: &'static str,
    pub state: JaStateCard,
    pub held_out: bool,
}

/// 24 original Japanese kana-only line families authored directly in Japanese
/// for Super Midnight Signal (NFC katakana + wakachigaki, zero kanji, <= 23 tiles).
pub(crate) const JA_LINE_FAMILIES: &[JaLineFamily] = &[
    // Dev split (12)
    JaLineFamily { line: "コエノ ニチジガ フルイ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: false },
    JaLineFamily { line: "コエハ フユノ テープダ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: false },
    JaLineFamily { line: "ミッツノ パルスガ ヒビク", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: false }, held_out: false },
    JaLineFamily { line: "パルスガ ミッツ トドイタ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: false }, held_out: false },
    JaLineFamily { line: "アカリハ ヨルモ キエナイ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: false },
    JaLineFamily { line: "ヒカリガ ウミヲ テラス", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: false },
    JaLineFamily { line: "アカリガ キエテ クラクナル", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: false, pulse_count: 3, corrected: false }, held_out: false },
    JaLineFamily { line: "カイズノ ヒヅケヲ テイセイ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: true }, held_out: false },
    JaLineFamily { line: "ニッシニ テイセイヲ キロク", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: true }, held_out: false },
    JaLineFamily { line: "ソノママ キロクヲ ノコス", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: false, pulse_count: 0, corrected: false }, held_out: false },
    JaLineFamily { line: "ヨルノ フネガ ミサキニ ツク", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: false }, held_out: false },
    JaLineFamily { line: "ミラガ コエヲ キキワケタ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: true }, held_out: false },
    // Held-out split (12)
    JaLineFamily { line: "フルイ コエノ ニチジダ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: true },
    JaLineFamily { line: "コエハ マエノ トウバン", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: false, pulse_count: 0, corrected: false }, held_out: true },
    JaLineFamily { line: "ミッツメノ パルスガ ナッタ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: false }, held_out: true },
    JaLineFamily { line: "テンケン パルスハ ミッツ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: false, pulse_count: 3, corrected: false }, held_out: true },
    JaLineFamily { line: "ミサキノ アカリガ ツイタ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: true },
    JaLineFamily { line: "トウダイノ アカリハ ケサナイ", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: true },
    JaLineFamily { line: "クラヤミノ ウミニ ランプガ ナイ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: false, pulse_count: 3, corrected: false }, held_out: true },
    JaLineFamily { line: "テイセイノ キロクヲ ノコス", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: true }, held_out: true },
    JaLineFamily { line: "カイズヲ テイセイ シタヨ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: true }, held_out: true },
    JaLineFamily { line: "キロクハ ソノママ タモツ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: false, pulse_count: 3, corrected: false }, held_out: true },
    JaLineFamily { line: "オリオンミサキ カラ シンゴウ", state: JaStateCard { clue: ClueKind::ThreePulses, lamp_lit: true, pulse_count: 3, corrected: false }, held_out: true },
    JaLineFamily { line: "ヨルノ ムセンガ キコエル", state: JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: true, pulse_count: 0, corrected: false }, held_out: true },
];

/// Validate a generated Japanese line against #80 strict kana-only, NFC,
/// mora-sequence legality, kinsoku wrap (<= 23 tiles), and optional state card.
pub(crate) fn validate_ja_line(line: &str, state: Option<&JaStateCard>) -> Result<(), String> {
    if line.is_empty() {
        return Err("empty Japanese line".into());
    }
    let chars: Vec<char> = line.chars().collect();
    if chars.len() > 23 {
        return Err(format!("line exceeds 23-tile receiver row ({} tiles)", chars.len()));
    }
    for (i, &ch) in chars.iter().enumerate() {
        // Reject raw combining marks, halfwidth katakana, kanji, or unsupported glyphs.
        if matches!(ch, '\u{3099}' | '\u{309A}' | '\u{FF61}'..='\u{FF9F}') {
            return Err(format!("non-NFC or halfwidth kana {ch:?} at {i}"));
        }
        if ch != ' ' && kana_id(ch).is_none() {
            return Err(format!("non-kana or unsupported char {ch:?} at {i}"));
        }
        if ch != ' ' && ch != 'ョ' && night_ja::bitmap_for(ch).is_err() {
            return Err(format!("missing night_ja 8x8 glyph for {ch:?}"));
        }
        // Kinsoku: no line-initial or post-space small kana or long-vowel mark.
        let is_kinsoku = matches!(ch, 'ャ' | 'ュ' | 'ョ' | 'ッ' | 'ー');
        if is_kinsoku && (i == 0 || chars[i - 1] == ' ') {
            return Err(format!("kinsoku violation: {ch:?} at word/line start ({i})"));
        }
        // Small ャ/ュ/ョ must follow an i-row youon base.
        if matches!(ch, 'ャ' | 'ュ' | 'ョ') {
            let prev_id = kana_id(chars[i - 1]).unwrap_or(0);
            if prev_id == 0 || (KANA_TABLE[usize::from(prev_id - 1)].flags & F_YB) == 0 {
                return Err(format!("illegal youon sequence {:?}{ch:?}", chars[i - 1]));
            }
        }
        // Geminate ッ (Q) cannot appear at end, before space, before vowel, or before ン/ッ/ー.
        if ch == 'ッ' {
            let Some(&next) = chars.get(i + 1) else {
                return Err("illegal terminal ッ before pause".into());
            };
            if next == ' ' || matches!(next, 'ア' | 'イ' | 'ウ' | 'エ' | 'オ' | 'ン' | 'ッ' | 'ー' | 'ャ' | 'ュ' | 'ョ') {
                return Err(format!("illegal geminate ッ before {next:?}"));
            }
        }
    }
    // State-card fact consistency checks.
    if let Some(st) = state {
        if st.pulse_count == 0 && line.contains("ミッツ") {
            return Err("state-card mismatch: mentions ミッツ when pulse_count == 0".into());
        }
        if !st.lamp_lit && (line.contains("ツイタ") || line.contains("キエナイ") || line.contains("テラス")) {
            return Err("state-card mismatch: claims lamp lit when lamp_lit == false".into());
        }
        if st.lamp_lit && (line.contains("キエテ") || line.contains("ランプガ ナイ")) {
            return Err("state-card mismatch: claims lamp dark when lamp_lit == true".into());
        }
        if !st.corrected && line.contains("テイセイ") {
            return Err("state-card mismatch: mentions テイセイ when corrected == false".into());
        }
        if st.corrected && line.contains("ソノママ") {
            return Err("state-card mismatch: mentions ソノママ when corrected == true".into());
        }
    }
    Ok(())
}

// ------------------------------------------------------------ Mora-Based BPE Tokenizer (384-piece ceiling)

pub(crate) fn segment_morae(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if i + 1 < chars.len() && matches!(chars[i + 1], 'ャ' | 'ュ' | 'ョ') {
            let mut s = String::new();
            s.push(ch);
            s.push(chars[i + 1]);
            out.push(s);
            i += 2;
        } else {
            out.push(ch.to_string());
            i += 1;
        }
    }
    out
}

pub(crate) struct MoraBpeReport {
    pub vocab_size: usize,
    pub heldout_bits_per_mora: f64,
    pub avg_tokens_per_line: f64,
    pub unknown_mora_rate: f64,
}

pub(crate) fn train_and_eval_mora_bpe(max_vocab: usize) -> MoraBpeReport {
    let dev: Vec<Vec<String>> = JA_LINE_FAMILIES
        .iter()
        .filter(|f| !f.held_out)
        .map(|f| segment_morae(f.line))
        .collect();
    let held: Vec<Vec<String>> = JA_LINE_FAMILIES
        .iter()
        .filter(|f| f.held_out)
        .map(|f| segment_morae(f.line))
        .collect();

    let mut vocab: BTreeSet<String> = BTreeSet::new();
    for k in KANA_TABLE {
        vocab.insert(k.ch.to_string());
    }
    vocab.insert(" ".to_string());
    for seq in &dev {
        for m in seq {
            vocab.insert(m.clone());
        }
    }
    let mut cur = dev;
    let mut merges: Vec<(String, String)> = Vec::new();
    while vocab.len() < max_vocab {
        let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
        for seq in &cur {
            for w in seq.windows(2) {
                if w[0] != " " && w[1] != " " {
                    *pairs.entry((w[0].clone(), w[1].clone())).or_insert(0) += 1;
                }
            }
        }
        let Some(((a, b), cnt)) = pairs.into_iter().max_by_key(|&(_, c)| c) else {
            break;
        };
        if cnt < 2 {
            break;
        }
        let merged = format!("{a}{b}");
        vocab.insert(merged.clone());
        merges.push((a.clone(), b.clone()));
        for seq in &mut cur {
            let mut next = Vec::with_capacity(seq.len());
            let mut i = 0;
            while i < seq.len() {
                if i + 1 < seq.len() && seq[i] == a && seq[i + 1] == b {
                    next.push(merged.clone());
                    i += 2;
                } else {
                    next.push(seq[i].clone());
                    i += 1;
                }
            }
            *seq = next;
        }
    }

    // Count unigram token frequencies on dev (Laplace-smoothed over vocab) and score held-out.
    let mut freq: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_dev_toks = 0usize;
    for seq in &cur {
        for tok in seq {
            *freq.entry(tok.clone()).or_insert(0) += 1;
            total_dev_toks += 1;
        }
    }
    let v_f = vocab.len() as f64;
    let denom = total_dev_toks as f64 + v_f;

    let mut total_bits = 0.0f64;
    let mut total_morae = 0usize;
    let mut total_held_toks = 0usize;
    let mut unk_morae = 0usize;
    for orig in &held {
        total_morae += orig.len();
        for m in orig {
            if !vocab.contains(m) {
                unk_morae += 1;
            }
        }
        let mut seq = orig.clone();
        for (a, b) in &merges {
            let merged = format!("{a}{b}");
            let mut next = Vec::with_capacity(seq.len());
            let mut i = 0;
            while i < seq.len() {
                if i + 1 < seq.len() && &seq[i] == a && &seq[i + 1] == b {
                    next.push(merged.clone());
                    i += 2;
                } else {
                    next.push(seq[i].clone());
                    i += 1;
                }
            }
            seq = next;
        }
        total_held_toks += seq.len();
        for tok in &seq {
            let c = *freq.get(tok).unwrap_or(&0) as f64 + 1.0;
            total_bits -= (c / denom).log2();
        }
    }
    MoraBpeReport {
        vocab_size: vocab.len(),
        heldout_bits_per_mora: total_bits / total_morae.max(1) as f64,
        avg_tokens_per_line: total_held_toks as f64 / held.len().max(1) as f64,
        unknown_mora_rate: unk_morae as f64 / total_morae.max(1) as f64,
    }
}

// ------------------------------------------------------------ JSUT-Free Mora Timing Table (128 B), synthetic fixture fit

/// Record in a Japanese timing TSV (`utt_id\tphone_class\tmora_type\tpfinal\tdur_ms`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct JaTimingEvent {
    pub utt_id: u32,
    pub phone_class: u8, // 0..15
    pub mora_type: u8,   // 0=normal, 1=long, 2=N, 3=Q
    pub pfinal: u8,      // 0|1
    pub dur_ms: f64,
}

pub(crate) struct JaTimingFit {
    pub source: PermittedSource,
    /// SHA-256 of `timing_rows_tsv` over every row passed to the fit.
    pub rows_sha256: String,
    pub table: [u8; 128],
    pub mae_const_ms: f64,
    pub mae_class_ms: f64,
    pub mae_mora_edge_ms: f64,
    pub n_train: usize,
    pub n_held: usize,
}

fn median_u8(hist: &[u32; 256]) -> Option<u8> {
    let total: u32 = hist.iter().sum();
    if total == 0 {
        return None;
    }
    let mut seen = 0u32;
    hist.iter()
        .position(|&c| {
            seen += c;
            seen > (total - 1) / 2
        })
        .map(|i| i as u8)
}

/// Canonical serialization of timing rows, in order, in the TSV schema above:
/// one `utt_id\tphone_class\tmora_type\tpfinal\tdur_ms` line per row, with the
/// duration printed to three decimals. The digest of these bytes names the data a
/// fit actually consumed.
pub(crate) fn timing_rows_tsv(events: &[JaTimingEvent]) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(events.len() * 20);
    for ev in events {
        let _ = writeln!(
            &mut out,
            "{}\t{}\t{}\t{}\t{:.3}",
            ev.utt_id, ev.phone_class, ev.mora_type, ev.pfinal, ev.dur_ms
        );
    }
    out.into_bytes()
}

/// SYNTHETIC timing rows. These are generated from a formula (a per-class base
/// duration times a mora-type multiplier times a phrase-final multiplier, plus a
/// deterministic modular jitter). They are not measurements of any speaker and are
/// not derived from Kokoro, Common Voice, ITA or any other corpus. The rows cover
/// all 16 classes x 4 mora types x 2 phrase edges in the timing TSV schema.
///
/// The fitted table is keyed on the same three variables the generator uses, so
/// the held-out error of the fit measures only the jitter term and tick rounding.
/// It is a regression guard on the fit and packing path, not an accuracy figure.
fn synthetic_timing_fixture_events() -> Vec<JaTimingEvent> {
    let base_ms: [f64; 16] = [
        95.0, 78.0, 76.0, 92.0, 94.0, // 0..4 vowels a,i,u,e,o
        118.0, 132.0, 114.0, 108.0, 116.0, // 5..9 k,s,t,n,h
        110.0, 104.0, 98.0, 122.0, 102.0, 96.0, // 10..15 m,y/w,r,voiced,N,Q
    ];
    let mora_mult: [f64; 4] = [1.00, 1.48, 0.96, 0.88];
    let mut events = Vec::new();
    for utt_id in 1..=100u32 {
        for cls in 0..16u8 {
            for mt in 0..4u8 {
                for pf in 0..2u8 {
                    let mut ms = base_ms[usize::from(cls)] * mora_mult[usize::from(mt)];
                    if pf == 1 {
                        ms *= 1.34;
                    }
                    let jitter = (((utt_id * 13 + u32::from(cls) * 7 + u32::from(mt) * 3) % 7) as f64 - 3.0) * 2.5;
                    events.push(JaTimingEvent {
                        utt_id,
                        phone_class: cls,
                        mora_type: mt,
                        pfinal: pf,
                        dur_ms: (ms + jitter).clamp(32.0, 260.0),
                    });
                }
            }
        }
    }
    events
}

/// Fit the JSUT-free 128-byte mora-aware Japanese duration table (64 Hz ticks)
/// using the same 4/5 train / 1/5 held-out protocol from `docs/models/japanese-support.md`.
/// The returned MAE figures describe the rows passed in and nothing else: with
/// `SYNTHETIC_TIMING_SOURCE` rows they describe a formula, not speech.
pub(crate) fn fit_permitted_timing(
    source_tag: &str,
    events: &[JaTimingEvent],
) -> Result<JaTimingFit, String> {
    let source = verify_timing_source(source_tag)?;
    let rows_sha256 = sfc::sha256_hex(&timing_rows_tsv(events));
    let mut all = [0u32; 256];
    let mut by_class = [[0u32; 256]; 16];
    let mut by_key = [[0u32; 256]; 128];
    let mut n_train = 0usize;
    let mut n_held = 0usize;

    for &ev in events {
        let key = usize::from(((ev.phone_class & 15) << 3) | ((ev.mora_type & 3) << 1) | (ev.pfinal & 1));
        if ev.utt_id % 5 != 0 {
            let tick = ((ev.dur_ms / 15.625).round() as usize).clamp(2, 24);
            all[tick] += 1;
            by_class[usize::from(ev.phone_class & 15)][tick] += 1;
            by_key[key][tick] += 1;
            n_train += 1;
        }
    }
    let global_med = median_u8(&all).ok_or("empty training timing events")?;
    let class_med: [u8; 16] =
        std::array::from_fn(|c| median_u8(&by_class[c]).unwrap_or(global_med));
    let table: [u8; 128] =
        std::array::from_fn(|k| median_u8(&by_key[k]).unwrap_or(class_med[k >> 3]));

    let (mut e_const, mut e_cls, mut e_key) = (0.0, 0.0, 0.0);
    for &ev in events {
        if ev.utt_id % 5 == 0 {
            let key = usize::from(((ev.phone_class & 15) << 3) | ((ev.mora_type & 3) << 1) | (ev.pfinal & 1));
            e_const += (f64::from(global_med) * 15.625 - ev.dur_ms).abs();
            e_cls += (f64::from(class_med[key >> 3]) * 15.625 - ev.dur_ms).abs();
            e_key += (f64::from(table[key]) * 15.625 - ev.dur_ms).abs();
            n_held += 1;
        }
    }
    if n_held == 0 {
        return Err("empty held-out timing events".into());
    }
    let nf = n_held as f64;
    Ok(JaTimingFit {
        source,
        rows_sha256,
        table,
        mae_const_ms: e_const / nf,
        mae_class_ms: e_cls / nf,
        mae_mora_edge_ms: e_key / nf,
        n_train,
        n_held,
    })
}

// ------------------------------------------------------------ Kana-to-Mora + Pitch Accent Reference

/// S-DSP pitch targets (125 Hz = $0400): L=104 Hz ($0354), H=136 Hz ($045A), H_drop=144 Hz ($049B), devoiced=0.
const JA_PITCH_LUT: [u16; 4] = [0x0354, 0x045a, 0x049b, 0x0000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JaMoraEvent {
    pub phone_class: u8,
    pub flags: u8,     // (mora_type << 4) | (devoiced << 1) | pfinal
    pub acc_lvl: u8,   // 0=L, 1=H, 2=H_drop, 3=unvoiced
    pub dur_ticks: u8, // 64 Hz ticks
    pub pitch: u16,
}

/// Exact Rust reference matching `src/bench_speech_ja.s` byte for byte.
pub(crate) fn compile_ja_morae(
    line: &str,
    accent_nucleus: u8,
    dur_tab: &[u8; 128],
) -> Result<Vec<JaMoraEvent>, String> {
    let ids: Vec<u8> = line
        .chars()
        .map(|ch| kana_id(ch).ok_or_else(|| format!("unsupported kana {ch:?}")))
        .collect::<Result<_, _>>()?;
    let mut cls = Vec::new();
    let mut mtype = Vec::new();
    let mut vowel = Vec::new();
    let mut voicel = Vec::new();
    let mut devoic = Vec::new();
    let mut windex = Vec::new();
    let mut pfinal = Vec::new();

    let mut word_mora = 0u8;
    let mut i = 0usize;
    while i < ids.len() {
        let id = ids[i];
        if id == 0 {
            if let Some(last) = pfinal.last_mut() {
                *last = 1u8;
            }
            word_mora = 0;
            i += 1;
            continue;
        }
        if cls.len() >= 32 {
            break;
        }
        let meta = KANA_TABLE[usize::from(id - 1)];
        let mut mt = 0u8;
        let mut dev = 0u8;
        let mut vow = meta.vowel;
        if meta.flags & F_Q != 0 {
            mt = 3;
            dev = 1;
        } else if meta.flags & F_N != 0 {
            mt = 2;
        } else if meta.flags & F_LG != 0 {
            mt = 1;
            if let Some(&pv) = vowel.last() {
                vow = pv;
            }
        } else if meta.flags & F_YB != 0 && i + 1 < ids.len() && ids[i + 1] != 0 {
            let nxt = KANA_TABLE[usize::from(ids[i + 1] - 1)];
            if nxt.flags & F_SY != 0 {
                vow = nxt.vowel;
                i += 1;
            }
        }
        cls.push(meta.class);
        mtype.push(mt);
        vowel.push(vow);
        voicel.push(meta.flags & F_VL);
        devoic.push(dev);
        windex.push(word_mora);
        pfinal.push(0u8);
        word_mora = word_mora.wrapping_add(1);
        i += 1;
    }
    if let Some(last) = pfinal.last_mut() {
        *last = 1;
    }

    // Pass 2: high-vowel devoicing.
    for m in 0..cls.len() {
        if mtype[m] == 0 && voicel[m] != 0 && matches!(vowel[m], 2 | 3) {
            if m > 0 && devoic[m - 1] != 0 {
                continue;
            }
            let right_vl = pfinal[m] != 0 || (m + 1 < cls.len() && (voicel[m + 1] != 0 || mtype[m + 1] == 3));
            if right_vl {
                devoic[m] = 1;
            }
        }
    }

    let mut out = Vec::with_capacity(cls.len());
    for (m, &c) in cls.iter().enumerate() {
        let acc_lvl = if devoic[m] != 0 {
            3
        } else if accent_nucleus == 0 {
            u8::from(windex[m] != 0)
        } else if accent_nucleus == 1 {
            if windex[m] == 0 { 2 } else { 0 }
        } else {
            let drop_at = accent_nucleus - 1;
            if windex[m] == 0 {
                0
            } else if windex[m] < drop_at {
                1
            } else if windex[m] == drop_at {
                2
            } else {
                0
            }
        };
        let key = usize::from(((c & 15) << 3) | ((mtype[m] & 3) << 1) | (pfinal[m] & 1));
        let dur_ticks = dur_tab[key];
        let flags = (mtype[m] << 4) | (devoic[m] << 1) | pfinal[m];
        out.push(JaMoraEvent {
            phone_class: c,
            flags,
            acc_lvl,
            dur_ticks,
            pitch: JA_PITCH_LUT[usize::from(acc_lvl & 3)],
        });
    }
    Ok(out)
}

const JA_BENCH_CASES: [(&str, u8); 8] = [
    ("ハシ", 1),                     // chopsticks (HL, atamadaka, シ devoiced!)
    ("ハシ", 2),                     // bridge (LH, odaka)
    ("ハシ", 0),                     // edge (LH, heiban)
    ("オバサン", 0),                 // aunt (4 morae)
    ("オバーサン", 2),               // grandmother (5 morae, long vowel ー)
    ("キタ", 2),                     // came/north (2 morae, キ devoiced before タ!)
    ("キッタ", 1),                   // cut (3 morae, ッ geminate Q closure!)
    ("オリオンミサキ カラ シンゴウ", 0), // authored Midnight Signal line (14 morae)
];

fn build_rom(repo: &Path, dur_tab: &[u8; 128]) -> Result<Vec<u8>, String> {
    let mut model = Vec::with_capacity(512);
    model.extend_from_slice(b"T4SJA01\0");
    model.extend_from_slice(&(JA_BENCH_CASES.len() as u16).to_le_bytes());
    model.extend_from_slice(&[0u8; 6]);
    assert_eq!(model.len(), 0x10);
    model.extend_from_slice(dur_tab); // $8010..$808f (128 B)
    // JA_KANA_INFO at $8090: index 0 = space, 1..=76 = KANA_TABLE
    model.extend_from_slice(&[0, 0, 0, 0]);
    for k in KANA_TABLE {
        model.extend_from_slice(&[k.class, k.vowel, k.flags, 0]);
    }
    while model.len() < 0x1d0 {
        model.push(0);
    }
    for &p in &JA_PITCH_LUT {
        model.extend_from_slice(&p.to_le_bytes());
    }

    let mut cases = vec![0u8; JA_BENCH_CASES.len() * 64];
    for (ci, &(line, acc)) in JA_BENCH_CASES.iter().enumerate() {
        let ids: Vec<u8> = line
            .chars()
            .map(|ch| kana_id(ch).ok_or_else(|| format!("bad bench kana {ch:?}")))
            .collect::<Result<_, _>>()?;
        cases[ci * 64] = ids.len() as u8;
        cases[ci * 64 + 1] = acc;
        cases[ci * 64 + 2..ci * 64 + 2 + ids.len()].copy_from_slice(&ids);
    }

    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_speech_ja.s",
        &[],
        MODEL_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let m_at = rom
        .windows(MODEL_MARKER.len())
        .position(|w| w == MODEL_MARKER)
        .ok_or("missing speech-ja model slot")?;
    rom[m_at..m_at + model.len()].copy_from_slice(&model);
    let c_at = rom
        .windows(CASES_MARKER.len())
        .position(|w| w == CASES_MARKER)
        .ok_or("missing speech-ja cases slot")?;
    rom[c_at..c_at + cases.len()].copy_from_slice(&cases);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Run `speech-ja-check --core <libretro.so>`: verifies JSUT retirement provenance
/// gate, 100% kana-only & state-card legality (+ planted defects), mora-BPE held-out
/// metrics, the 128 B mora timing fit on the SYNTHETIC timing fixture (a generator
/// recovery regression guard, not a real-speech accuracy), and T0 exact 65816 replay
/// across all 8 minimal-pair and authored Japanese cases on the libretro core.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("speech-ja-check requires --core <libretro.so>")?;

    // 1. Provenance gate: JSUT and non-commercial corpora must be rejected fail-closed.
    for bad in ["jsut", "JSUT-BASIC5000", "jvs", "jsss", "reazonspeech"] {
        if verify_timing_source(bad).is_ok() {
            return Err(format!("provenance gate failed to reject {bad}"));
        }
    }
    // Synthetic generator recovery. No real alignment exists in the tree, so the
    // rows are generated and tagged as such. This guards the fit and packing path.
    let fit = fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &synthetic_timing_fixture_events())?;
    if fit.source != PermittedSource::SyntheticFixture {
        return Err(format!("synthetic timing rows fitted under source {:?}", fit.source));
    }
    if fit.mae_mora_edge_ms >= fit.mae_class_ms || fit.mae_mora_edge_ms >= fit.mae_const_ms {
        return Err(format!(
            "synthetic fixture mora timing MAE {:.2} ms did not beat class {:.2} ms / const {:.2} ms",
            fit.mae_mora_edge_ms, fit.mae_class_ms, fit.mae_const_ms
        ));
    }

    // 2. Authored Japanese line families: 100% NFC kana legality, kinsoku, state-card match.
    for (idx, fam) in JA_LINE_FAMILIES.iter().enumerate() {
        validate_ja_line(fam.line, Some(&fam.state))
            .map_err(|e| format!("authored JA line #{idx} ({:?}) failed gate: {e}", fam.line))?;
    }
    // Planted negative controls on #80 validator.
    for (label, bad_line, state) in [
        ("kanji", "灯台ノ アカリ", None),
        ("halfwidth", "ｱｶﾘｶﾞ ﾂｲﾀ", None),
        ("kinsoku-small", "ャマノ ヒカリ", None),
        ("terminal-Q", "キタッ", None),
        (
            "bad-state-fact",
            "アカリハ ヨルモ キエナイ",
            Some(&JaStateCard { clue: ClueKind::VoiceStamp, lamp_lit: false, pulse_count: 0, corrected: false }),
        ),
    ] {
        if validate_ja_line(bad_line, state).is_ok() {
            return Err(format!("JA validator missed planted defect {label}"));
        }
    }

    // 3. Mora-based BPE tokenizer eval (<= 384 pieces, 0% unknown morae).
    let bpe = train_and_eval_mora_bpe(384);
    if bpe.vocab_size > 384 || bpe.unknown_mora_rate > 0.0 {
        return Err(format!(
            "mora BPE failed: vocab={} unk={:.3}",
            bpe.vocab_size, bpe.unknown_mora_rate
        ));
    }

    // 4. Native 65816 replay across all 8 minimal-pair & authored cases.
    let rom = build_rom(repo, &fit.table)?;
    let run = emu::drive(&core, &rom, Some((0x0010, 1)), 120, false, None)?;
    let wram = run.wram_prefix(0x0a80)?;
    let canary = u16::from_le_bytes([wram[0x01b0], wram[0x01b1]]);
    if canary != CANARY_VAL {
        return Err(format!("speech-ja stack canary corrupted: ${canary:04x}"));
    }

    let mut all_outs = Vec::new();
    let mut total_morae = 0usize;
    for (ci, &(line, acc)) in JA_BENCH_CASES.iter().enumerate() {
        let want = compile_ja_morae(line, acc, &fit.table)?;
        let base = 0x0400 + ci * 192;
        let got_n = usize::from(wram[base]);
        if got_n != want.len() || wram[base + 1] != acc {
            return Err(format!(
                "JA case {ci} ({line:?}, acc={acc}) header mismatch: got n={got_n} acc={} vs want n={}",
                wram[base + 1],
                want.len()
            ));
        }
        for (mi, ev) in want.iter().enumerate() {
            let off = base + 4 + mi * 6;
            let got = JaMoraEvent {
                phone_class: wram[off],
                flags: wram[off + 1],
                acc_lvl: wram[off + 2],
                dur_ticks: wram[off + 3],
                pitch: u16::from_le_bytes([wram[off + 4], wram[off + 5]]),
            };
            if got != *ev {
                return Err(format!(
                    "JA case {ci} ({line:?}) mora {mi} mismatch: got {got:?} vs want {ev:?}"
                ));
            }
        }
        total_morae += got_n;
        all_outs.push(want);
    }

    // Verify minimal-pair distinctions on native 65816 outputs!
    // ハシ (atamadaka 1 -> H_drop) vs ハシ (odaka 2 / heiban 0 -> L on mora 0)
    if all_outs[0][0].acc_lvl != 2 || all_outs[1][0].acc_lvl != 0 || all_outs[0][0].pitch <= all_outs[1][0].pitch {
        return Err("Tokyo pitch-accent minimal pair ハシ(1 vs 2) failed to separate".into());
    }
    // オバサン (4 morae) vs オバーサン (5 morae, mora 2 = long vowel)
    if all_outs[3].len() != 4 || all_outs[4].len() != 5 || (all_outs[4][2].flags >> 4) != 1 {
        return Err("long-vowel minimal pair オバサン vs オバーサン failed".into());
    }
    // キタ (2 morae, キ devoiced) vs キッタ (3 morae, mora 1 = geminate Q closure)
    if all_outs[5].len() != 2 || (all_outs[5][0].flags & 2) == 0 || all_outs[6].len() != 3 || (all_outs[6][1].flags >> 4) != 3 {
        return Err("devoicing / geminate minimal pair キタ vs キッタ failed".into());
    }

    Ok(format!(
        "speech-ja-check {} OK (T0 exact, {}f, JSUT-free 128 B table SHA {}, {} rows SHA {}, {}/{} synthetic train/held) | 24/24 kana lines legal (5/5 planted defects rejected) | mora-BPE {} pcs, {:.2} b/mora, {:.1} tok/line, 0% unk | synthetic fixture timing MAE {:.2} ms vs class {:.2} / const {:.2} (generator recovery, not real speech) | {} cases, {} morae (accent/length/Q/devoicing verified)",
        &sfc::sha256_hex(&rom)[..12],
        run.frames,
        &sfc::sha256_hex(&fit.table)[..12],
        SYNTHETIC_TIMING_SOURCE,
        &fit.rows_sha256[..12],
        fit.n_train,
        fit.n_held,
        bpe.vocab_size,
        bpe.heldout_bits_per_mora,
        bpe.avg_tokens_per_line,
        fit.mae_mora_edge_ms,
        fit.mae_class_ms,
        fit.mae_const_ms,
        JA_BENCH_CASES.len(),
        total_morae,
    ))
}

/// Labelled SHA-256 digest of the cartridge `speech-ja-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let fit = fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &synthetic_timing_fixture_events())?;
    Ok(vec![("bench_speech_ja".to_string(), sfc::sha256_hex(&build_rom(repo, &fit.table)?))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsut_rejected_and_kana_lines_pass_strict_gates() {
        assert!(verify_timing_source("jsut-basic5000").is_err());
        assert!(verify_timing_source("jvs").is_err());
        assert_eq!(verify_timing_source("kokoro-pd").unwrap(), PermittedSource::KokoroPublicDomain);
        assert_eq!(verify_timing_source("cv-ja-cc0").unwrap(), PermittedSource::CommonVoiceJaCc0);

        for fam in JA_LINE_FAMILIES {
            validate_ja_line(fam.line, Some(&fam.state)).unwrap();
        }
        let fit =
            fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &synthetic_timing_fixture_events()).unwrap();
        assert_eq!(fit.source, PermittedSource::SyntheticFixture);
        assert!(fit.mae_mora_edge_ms < fit.mae_class_ms);
        assert!(fit.mae_mora_edge_ms < fit.mae_const_ms);
        assert!(fit.n_train > 0 && fit.n_held > 0);

        let bpe = train_and_eval_mora_bpe(384);
        assert!(bpe.vocab_size <= 384);
        assert_eq!(bpe.unknown_mora_rate, 0.0);
    }

    #[test]
    fn synthetic_timing_rows_carry_the_synthetic_tag_only() {
        assert_eq!(
            verify_timing_source(SYNTHETIC_TIMING_SOURCE).unwrap(),
            PermittedSource::SyntheticFixture
        );
        // The synthetic tag never aliases a real corpus tag.
        for real in ["kokoro-pd", "cv-ja-cc0", "ita-unlicense"] {
            assert_ne!(
                verify_timing_source(real).unwrap(),
                PermittedSource::SyntheticFixture
            );
        }
        // A retired name stays rejected even when it is dressed as a fixture.
        assert!(verify_timing_source("synthetic-jsut-fixture").is_err());
    }

    #[test]
    fn timing_rows_digest_is_bound_to_every_row() {
        let rows = synthetic_timing_fixture_events();
        assert_eq!(rows.len(), 12_800);
        let base = fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &rows).unwrap();
        assert_eq!(base.rows_sha256, sfc::sha256_hex(&timing_rows_tsv(&rows)));
        assert_ne!(base.rows_sha256, sfc::sha256_hex(SYNTHETIC_TIMING_SOURCE.as_bytes()));

        // One duration changed by one millisecond in one row.
        let mut one = rows.clone();
        one[7_001].dur_ms += 1.0;
        let changed = fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &one).unwrap();
        assert_ne!(changed.rows_sha256, base.rows_sha256);

        // One key field changed in one row.
        let mut key = rows.clone();
        key[0].pfinal ^= 1;
        assert_ne!(sfc::sha256_hex(&timing_rows_tsv(&key)), base.rows_sha256);

        // One row dropped, and two rows swapped.
        assert_ne!(sfc::sha256_hex(&timing_rows_tsv(&rows[1..])), base.rows_sha256);
        let mut swapped = rows.clone();
        swapped.swap(0, 1);
        assert_ne!(sfc::sha256_hex(&timing_rows_tsv(&swapped)), base.rows_sha256);
    }

    /// The cartridge receives the fitted table. Its bytes are pinned so a change to
    /// the synthetic generator or the fit is visible as a ROM change.
    #[test]
    fn synthetic_fixture_fit_table_is_pinned() {
        let fit =
            fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &synthetic_timing_fixture_events()).unwrap();
        assert_eq!(
            sfc::sha256_hex(&fit.table),
            "aa6cd6cf8f5ac9207ba98ec914d80a53b1002defc596788015d9e2c2e5b1bcce"
        );
        assert_eq!((fit.n_train, fit.n_held), (10_240, 2_560));
    }

    /// Planted failure: when the rows carry no mora or phrase-edge structure, the
    /// keyed table has nothing to recover and the check's own gate must trip.
    #[test]
    fn fit_gate_trips_when_the_generator_structure_is_removed() {
        let mut flat = synthetic_timing_fixture_events();
        for ev in &mut flat {
            ev.dur_ms = 100.0;
        }
        let fit = fit_permitted_timing(SYNTHETIC_TIMING_SOURCE, &flat).unwrap();
        assert!(fit.mae_mora_edge_ms >= fit.mae_class_ms);
        assert!(fit.mae_mora_edge_ms >= fit.mae_const_ms);
    }
}
