//! Wave 18A (#148): Quill predictive pad keyboard, `typing-sim` 4-design benchmark,
//! and native 65816 Quill kit component (`src/bench_quill.s`, `quill-check`).
//!
//! 100% original Apache-2.0 Rust code.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::{emu, flag_path, sfc};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const LEX_MARKER: &[u8] = b"T4S-QUILL-LEXICON\0";
const CANARY_VAL: u16 = 0xac35;
const SRAM_8K: usize = 8 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_UP: u16 = 1 << 4;
const BTN_DOWN: u16 = 1 << 5;
const BTN_LEFT: u16 = 1 << 6;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;

const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_SRAM_OK: usize = 0x0201;
const W_DRAFT_LEN: usize = 0x0207;
const W_PRESSES: usize = 0x0209;
const W_UNDO_CNT: usize = 0x020a;
const W_FORGET_CNT: usize = 0x020b;
const W_SUBMIT_CNT: usize = 0x020d;
const W_COMMIT_LEN: usize = 0x020e;
const W_SRAM_CRC: usize = 0x0212;
const W_CHIPS: usize = 0x0214;
const W_OWNER_CNT: usize = 0x0240;
const W_DRAFT: usize = 0x0280;

/// 4-way D-pad letter group: 0=A..G, 1=H..M, 2=N..S, 3=T..Z.
pub(crate) fn letter_group(ch: u8) -> u8 {
    match ch.to_ascii_uppercase() {
        b'A'..=b'G' => 0,
        b'H'..=b'M' => 1,
        b'N'..=b'S' => 2,
        _ => 3,
    }
}

/// 8-way ambiguous key group for Design B.
fn ambig8_group(ch: u8) -> u8 {
    match ch.to_ascii_uppercase() {
        b'A'..=b'C' => 0,
        b'D'..=b'F' => 1,
        b'G'..=b'I' => 2,
        b'J'..=b'L' => 3,
        b'M'..=b'O' => 4,
        b'P'..=b'S' => 5,
        b'T'..=b'V' => 6,
        _ => 7,
    }
}

/// 32-word on-cartridge Quill ROM lexicon shared with `src/bench_quill.s`.
#[derive(Clone, Copy)]
pub(crate) struct LexWord {
    pub word: &'static str,
    pub base_w: u8,
    pub prev_hint: u8, // word index of strong predecessor ($FF = none)
}

pub(crate) const CART_LEXICON: [LexWord; 32] = [
    LexWord { word: "WHAT", base_w: 58, prev_hint: 0xff },     // 0
    LexWord { word: "IS", base_w: 56, prev_hint: 0 },          // 1 (WHAT IS)
    LexWord { word: "THE", base_w: 54, prev_hint: 1 },         // 2 (IS THE)
    LexWord { word: "SIX", base_w: 44, prev_hint: 0xff },      // 3
    LexWord { word: "TIMES", base_w: 42, prev_hint: 3 },       // 4 (SIX TIMES)
    LexWord { word: "NINE", base_w: 40, prev_hint: 4 },        // 5 (TIMES NINE)
    LexWord { word: "DOUBLE", base_w: 38, prev_hint: 0xff },   // 6
    LexWord { word: "THAT", base_w: 36, prev_hint: 6 },        // 7 (DOUBLE THAT)
    LexWord { word: "HALF", base_w: 34, prev_hint: 0xff },     // 8
    LexWord { word: "OF", base_w: 52, prev_hint: 8 },          // 9 (HALF OF)
    LexWord { word: "SEVEN", base_w: 32, prev_hint: 9 },       // 10 (OF SEVEN)
    LexWord { word: "GOLD", base_w: 30, prev_hint: 2 },        // 11 (THE GOLD)
    LexWord { word: "SILVER", base_w: 28, prev_hint: 2 },      // 12
    LexWord { word: "IRON", base_w: 27, prev_hint: 2 },        // 13
    LexWord { word: "MARS", base_w: 26, prev_hint: 1 },        // 14
    LexWord { word: "EVEREST", base_w: 25, prev_hint: 2 },     // 15
    LexWord { word: "CONVERT", base_w: 46, prev_hint: 0xff },  // 16
    LexWord { word: "FIVE", base_w: 33, prev_hint: 16 },       // 17 (CONVERT FIVE)
    LexWord { word: "METRES", base_w: 31, prev_hint: 17 },     // 18 (FIVE METRES)
    LexWord { word: "TO", base_w: 50, prev_hint: 18 },         // 19 (METRES TO)
    LexWord { word: "CM", base_w: 29, prev_hint: 19 },         // 20 (TO CM)
    LexWord { word: "SAVE", base_w: 48, prev_hint: 0xff },     // 21
    LexWord { word: "NOTE", base_w: 45, prev_hint: 21 },       // 22 (SAVE NOTE)
    LexWord { word: "MY", base_w: 47, prev_hint: 0xff },       // 23
    LexWord { word: "CAT", base_w: 35, prev_hint: 23 },        // 24 (MY CAT)
    LexWord { word: "MILO", base_w: 22, prev_hint: 1 },        // 25 (IS MILO)
    LexWord { word: "CALLED", base_w: 24, prev_hint: 1 },      // 26 (IS CALLED)
    LexWord { word: "ROLL", base_w: 43, prev_hint: 0xff },     // 27
    LexWord { word: "TWO", base_w: 37, prev_hint: 27 },        // 28 (ROLL TWO)
    LexWord { word: "DICE", base_w: 39, prev_hint: 28 },       // 29 (TWO DICE)
    LexWord { word: "CHECK", base_w: 41, prev_hint: 0xff },    // 30
    LexWord { word: "LAMP", base_w: 23, prev_hint: 30 },       // 31 (CHECK LAMP)
];

/// Extended host-sim predictor (128-word ROM table + 512-entry SRAM owner lexicon, #148).
pub(crate) struct HostPredictor {
    pub rom_words: Vec<(&'static str, u16)>,
    pub bigrams: BTreeMap<(&'static str, &'static str), u16>,
    pub sram_owner: BTreeMap<String, u16>,            // unigram owner counts (part of 512 SRAM slots)
    pub sram_bigrams: BTreeMap<(String, String), u16>, // bigram owner transitions (part of 512 SRAM slots)
}

impl HostPredictor {
    pub(crate) fn new() -> Self {
        let mut rom_words: Vec<(&'static str, u16)> = CART_LEXICON
            .iter()
            .map(|w| (w.word, u16::from(w.base_w)))
            .collect();
        for &(w, sc) in &[
            ("ATOMIC", 30u16), ("NUMBER", 30), ("FUJI", 22), ("NILE", 22), ("SATURN", 22),
            ("VENUS", 22), ("MOON", 24), ("PEAK", 24), ("HEIGHT", 24), ("TELL", 32),
            ("ME", 34), ("ABOUT", 30), ("THREE", 30), ("FOUR", 30), ("EIGHT", 30),
            ("TEN", 30), ("PLUS", 32), ("MINUS", 30), ("ADD", 34), ("LIST", 32),
            ("HARBOR", 24), ("FERRY", 24), ("PIER", 24), ("BELL", 24), ("KETTLE", 22),
            ("WEATHER", 20), ("TIME", 28), ("TODAY", 26), ("EAST", 26), ("WEST", 26),
            ("CLEAR", 26), ("SHARE", 26), ("READ", 28), ("SEND", 28), ("SHOW", 28),
            ("FIND", 28), ("KEEP", 26), ("OPEN", 26), ("NEXT", 26), ("MORE", 26),
        ] {
            rom_words.push((w, sc));
        }
        let mut bigrams = BTreeMap::new();
        for w in &CART_LEXICON {
            if w.prev_hint != 0xff {
                bigrams.insert((CART_LEXICON[usize::from(w.prev_hint)].word, w.word), 160);
            }
        }
        for &(a, b, sc) in &[
            ("WHAT", "IS", 160u16), ("ATOMIC", "NUMBER", 160), ("NUMBER", "OF", 160),
            ("TELL", "ME", 160), ("ME", "ABOUT", 160), ("ABOUT", "MARS", 140),
            ("CAT", "IS", 150), ("IS", "CALLED", 150), ("CALLED", "MILO", 140),
            ("OF", "GOLD", 130), ("OF", "IRON", 130), ("OF", "SILVER", 130),
        ] {
            bigrams.insert((a, b), sc);
        }
        Self {
            rom_words,
            bigrams,
            sram_owner: BTreeMap::new(),
            sram_bigrams: BTreeMap::new(),
        }
    }

    pub(crate) fn rom_bytes(&self) -> usize {
        self.rom_words.len() * 12 + self.bigrams.len() * 6
    }

    pub(crate) fn sram_bytes(&self) -> usize {
        512 * 4 // 512-entry owner lexicon (unigrams + bigrams, 2 KiB SRAM)
    }

    pub(crate) fn observe_phrase(&mut self, phrase: &str) {
        let mut prev: Option<&str> = None;
        for word in phrase.split_whitespace() {
            let total_entries = self.sram_owner.len() + self.sram_bigrams.len();
            if total_entries < 512 || self.sram_owner.contains_key(word) {
                let e = self.sram_owner.entry(word.to_string()).or_insert(0);
                *e = e.saturating_add(12).min(48);
            }
            if let Some(p) = prev {
                let key = (p.to_string(), word.to_string());
                if self.sram_owner.len() + self.sram_bigrams.len() < 512
                    || self.sram_bigrams.contains_key(&key)
                {
                    let e = self.sram_bigrams.entry(key).or_insert(0);
                    *e = e.saturating_add(64).min(192);
                }
            }
            prev = Some(word);
        }
    }

    pub(crate) fn forget_me(&mut self) {
        self.sram_owner.clear();
        self.sram_bigrams.clear();
    }

    fn top4(&self, prev: Option<&str>, groups: &[u8]) -> Vec<&'static str> {
        let mut cands: Vec<(&'static str, u16)> = self
            .rom_words
            .iter()
            .filter(|&&(w, _)| {
                let wb = w.as_bytes();
                groups
                    .iter()
                    .enumerate()
                    .all(|(i, &g)| i < wb.len() && letter_group(wb[i]) == g)
            })
            .map(|&(w, base)| {
                let bg = prev
                    .and_then(|p| self.bigrams.get(&(p, w)).copied())
                    .unwrap_or(0);
                let own_bg = prev
                    .and_then(|p| self.sram_bigrams.get(&(p.to_string(), w.to_string())).copied())
                    .unwrap_or(0);
                let own = self.sram_owner.get(w).copied().unwrap_or(0);
                (w, base + bg + own_bg + own)
            })
            .collect();
        cands.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        cands.into_iter().take(4).map(|(w, _)| w).collect()
    }
}

/// 24 authored everyday sentences (12 base + 12 returning-owner session). These are the
/// phrases the `CART_LEXICON` words and bigram hints were authored from, so they are not
/// held out from the predictor.
const AUTHORED_PHRASES: [&str; 24] = [
    "SIX TIMES NINE",
    "DOUBLE THAT",
    "HALF OF SEVEN",
    "WHAT IS THE ATOMIC NUMBER OF GOLD",
    "WHAT IS THE ATOMIC NUMBER OF IRON",
    "WHAT IS THE ATOMIC NUMBER OF SILVER",
    "CONVERT FIVE METRES TO CM",
    "SAVE NOTE CHECK LAMP",
    "MY CAT IS CALLED MILO",
    "TELL ME ABOUT MARS",
    "ROLL TWO DICE",
    "WHAT IS EVEREST PEAK HEIGHT",
    // Returning-owner everyday repeats & recombinations:
    "SIX TIMES NINE",
    "CONVERT FIVE METRES TO CM",
    "CHECK LAMP AT EAST PIER",
    "MY CAT IS CALLED MILO",
    "ROLL TWO DICE",
    "DOUBLE THAT",
    "WHAT IS GOLD",
    "WHAT IS MARS",
    "SAVE NOTE READ HARBOR LIST",
    "HALF OF SEVEN",
    "TELL ME ABOUT SATURN",
    "CHECK FERRY TIME TODAY",
];

fn grid_presses_sentence(s: &str) -> (usize, usize) {
    // 6-column A-Z + Space cursor grid starting at 'A' (0,0)
    let mut r = 0i32;
    let mut c = 0i32;
    let mut nav = 0usize;
    let mut acc = 0usize;
    for &b in s.as_bytes() {
        let idx = match b {
            b'A'..=b'Z' => (b - b'A') as i32,
            _ => 26, // space cell
        };
        let tr = idx / 6;
        let tc = idx % 6;
        nav += ((tr - r).abs() + (tc - c).abs()) as usize;
        acc += 1; // A button to type char
        r = tr;
        c = tc;
    }
    (nav, acc)
}

fn ambig8_presses_word(word: &str, pred: &HostPredictor) -> (usize, usize) {
    let wb = word.as_bytes();
    let target_codes: Vec<u8> = wb.iter().map(|&b| ambig8_group(b)).collect();
    let mut matches: Vec<&str> = pred
        .rom_words
        .iter()
        .filter(|&&(w, _)| {
            let b = w.as_bytes();
            b.len() == wb.len() && b.iter().map(|&c| ambig8_group(c)).collect::<Vec<_>>() == target_codes
        })
        .map(|&(w, _)| w)
        .collect();
    matches.sort();
    let disamb = matches.iter().position(|&w| w == word).unwrap_or(2);
    (wb.len() + disamb, 1) // 1 press/letter + cycle to candidate + accept
}

fn quill_presses_word(word: &str, prev: Option<&str>, pred: &HostPredictor) -> (usize, usize, usize) {
    let wb = word.as_bytes();
    let mut groups = Vec::new();
    for k in 0..=wb.len().min(4) {
        if k > 0 {
            groups.push(letter_group(wb[k - 1]));
        }
        let chips = pred.top4(prev, &groups);
        if chips.contains(&word) {
            return (groups.len(), 1, 0); // nav = group presses, accept = 1 face button!
        }
    }
    // OOV fallback to exact-letter mode
    let (gnav, gacc) = grid_presses_sentence(word);
    (gnav, gacc, 1)
}

const STEMS: [&str; 4] = ["WHAT IS", "CONVERT", "SAVE NOTE", "TELL ME ABOUT"];

#[derive(Clone, Debug)]
pub(crate) struct TypingSimReport {
    pub total_words: usize,
    pub grid_ppw: f64,
    pub ambig8_ppw: f64,
    pub quill_cold_ppw: f64,
    pub quill_return_ppw: f64,
    pub stems_ppw: f64,
    pub entropy_bits_per_word: f64,
    pub savings_pct: f64,
    /// Returning-owner and cold presses/word on the 12 phrases the SRAM lexicon adapted on.
    pub return_adapted_ppw: f64,
    pub cold_adapted_ppw: f64,
    /// The same pair on the 12 phrases it did not adapt on.
    pub return_other_ppw: f64,
    pub cold_other_ppw: f64,
    /// How many of those 12 repeat an adapted-on phrase verbatim.
    pub other_verbatim_repeats: usize,
    /// Host estimate for the 72-word host predictor. Not a cartridge size.
    pub host_est_rom_bytes: usize,
    pub host_est_sram_bytes: usize,
    pub host_words: usize,
    /// Packed `CART_LEXICON` block that `build_quill_rom` writes into the ROM.
    pub cart_words: usize,
    pub cart_lexicon_bytes: usize,
}

/// Quill presses and word count for `phrases` under `pred`.
fn quill_presses_phrases(phrases: &[&str], pred: &HostPredictor) -> (usize, usize) {
    let mut presses = 0usize;
    let mut words = 0usize;
    for &sent in phrases {
        let mut prev: Option<&str> = None;
        for w in sent.split_whitespace() {
            let (qn, qa, _) = quill_presses_word(w, prev, pred);
            presses += qn + qa;
            words += 1;
            prev = Some(w);
        }
    }
    (presses, words)
}

/// Host verb `typing-sim` (#148): replays the 24 authored sentences the lexicon was built from across Designs A/B/C/D
/// with the real ROM+SRAM predictor, measuring presses/word, entropy bound, and week-over-week
/// owner adaptation + independent Forget Me reset!
pub(crate) fn run_typing_sim() -> Result<TypingSimReport, String> {
    let pred_cold = HostPredictor::new();
    let mut pred_return = HostPredictor::new();
    let mut word_counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut total_words = 0usize;

    let mut grid_total = 0usize;
    let mut ambig8_total = 0usize;
    let mut quill_cold_total = 0usize;
    let mut stems_total = 0usize;

    // Session 1: Cold SRAM across all 24 authored phrases
    for &sent in &AUTHORED_PHRASES {
        let (gn, ga) = grid_presses_sentence(sent);
        grid_total += gn + ga;

        let words: Vec<&str> = sent.split_whitespace().collect();
        total_words += words.len();
        let mut prev: Option<&str> = None;
        for &w in &words {
            *word_counts.entry(w).or_insert(0) += 1;
            let (an, aa) = ambig8_presses_word(w, &pred_cold);
            ambig8_total += an + aa;
            let (qn, qa, _) = quill_presses_word(w, prev, &pred_cold);
            quill_cold_total += qn + qa;
            prev = Some(w);
        }

        // Design D: Stems + Quill slots
        let mut rem = sent;
        let mut stem_p = 0usize;
        for &stem in &STEMS {
            if let Some(rest) = sent.strip_prefix(stem) {
                stem_p += 2; // L-stem + chip
                rem = rest.trim_start();
                break;
            }
        }
        let mut sprev: Option<&str> = None;
        for w in rem.split_whitespace() {
            let (qn, qa, _) = quill_presses_word(w, sprev, &pred_cold);
            stem_p += qn + qa;
            sprev = Some(w);
        }
        stems_total += stem_p;
    }

    // Session 2: Returning owner (adapt SRAM lexicon on prior week's phrases, measure all 24!)
    for &sent in &AUTHORED_PHRASES[..12] {
        pred_return.observe_phrase(sent);
    }
    let (adapted, other) = AUTHORED_PHRASES.split_at(12);
    let (ret_adapted, words_adapted) = quill_presses_phrases(adapted, &pred_return);
    let (ret_other, words_other) = quill_presses_phrases(other, &pred_return);
    let (cold_adapted, _) = quill_presses_phrases(adapted, &pred_cold);
    let (cold_other, _) = quill_presses_phrases(other, &pred_cold);
    let other_verbatim_repeats = other.iter().filter(|p| adapted.contains(p)).count();
    let quill_return_total = ret_adapted + ret_other;
    if cold_adapted + cold_other != quill_cold_total || words_adapted + words_other != total_words {
        return Err("typing-sim half split does not sum to the whole".to_string());
    }

    // Independent Forget Me reset check: wiping SRAM MUST restore exact cold-SRAM press count!
    pred_return.forget_me();
    let mut quill_after_forget = 0usize;
    for &sent in &AUTHORED_PHRASES {
        let mut prev: Option<&str> = None;
        for w in sent.split_whitespace() {
            let (qn, qa, _) = quill_presses_word(w, prev, &pred_return);
            quill_after_forget += qn + qa;
            prev = Some(w);
        }
    }
    if quill_after_forget != quill_cold_total {
        return Err(format!(
            "typing-sim Forget Me mismatch: after_forget={quill_after_forget} != cold={quill_cold_total}"
        ));
    }

    // Shannon entropy lower bound H(W) in bits/word
    let n = total_words as f64;
    let entropy: f64 = word_counts
        .values()
        .map(|&c| {
            let p = c as f64 / n;
            -p * p.log2()
        })
        .sum();

    let grid_ppw = grid_total as f64 / n;
    let ambig8_ppw = ambig8_total as f64 / n;
    let quill_cold_ppw = quill_cold_total as f64 / n;
    let quill_return_ppw = quill_return_total as f64 / n;
    let stems_ppw = stems_total as f64 / n;
    let savings_pct = (1.0 - quill_cold_ppw / grid_ppw) * 100.0;

    // Enforce #148 promotion gate: >= 30% fewer presses than grid AND returning owner improves!
    if savings_pct < 30.0 {
        return Err(format!("Quill savings {savings_pct:.1}% < 30% promotion gate"));
    }
    if quill_return_ppw >= quill_cold_ppw {
        return Err(format!(
            "Returning-owner ppw {quill_return_ppw:.2} did not improve over cold {quill_cold_ppw:.2}"
        ));
    }

    Ok(TypingSimReport {
        total_words,
        grid_ppw,
        ambig8_ppw,
        quill_cold_ppw,
        quill_return_ppw,
        stems_ppw,
        entropy_bits_per_word: entropy,
        savings_pct,
        return_adapted_ppw: ret_adapted as f64 / words_adapted as f64,
        cold_adapted_ppw: cold_adapted as f64 / words_adapted as f64,
        return_other_ppw: ret_other as f64 / words_other as f64,
        cold_other_ppw: cold_other as f64 / words_other as f64,
        other_verbatim_repeats,
        host_est_rom_bytes: pred_cold.rom_bytes(),
        host_est_sram_bytes: pred_cold.sram_bytes(),
        host_words: pred_cold.rom_words.len(),
        cart_words: CART_LEXICON.len(),
        cart_lexicon_bytes: pack_lexicon().len(),
    })
}

pub(crate) fn run_typing_sim_cli() -> Result<String, String> {
    let r = run_typing_sim()?;
    Ok(format!(
        "typing-sim OK (host sim, {} words in the 24 authored phrases the lexicon was built from, not held out | A:grid={:.2} B:ambig8={:.2} C:quill_cold={:.2} C:quill_return={:.2} D:stems={:.2} ppw | savings={:.1}% >= 30% | return on the 12 adapted-on phrases {:.2}->{:.2} ppw, on the other 12 ({} verbatim repeats) {:.2}->{:.2} ppw | H={:.2} bits/word | cart lexicon {} words packed in {}B | host predictor {} words, host estimate ROM={}B SRAM={}B, not a cartridge size)",
        r.total_words,
        r.grid_ppw,
        r.ambig8_ppw,
        r.quill_cold_ppw,
        r.quill_return_ppw,
        r.stems_ppw,
        r.savings_pct,
        r.cold_adapted_ppw,
        r.return_adapted_ppw,
        r.other_verbatim_repeats,
        r.cold_other_ppw,
        r.return_other_ppw,
        r.entropy_bits_per_word,
        r.cart_words,
        r.cart_lexicon_bytes,
        r.host_words,
        r.host_est_rom_bytes,
        r.host_est_sram_bytes
    ))
}

/// Exact Rust reference twin matching `src/bench_quill.s` byte for byte (#148).
#[derive(Clone, Debug)]
pub(crate) struct QuillCartRef {
    pub filt: Vec<u8>,
    pub prev_word: u8,
    pub draft: Vec<u8>,
    pub prev_dlen: usize,
    pub owner_cnt: [u8; 32],
    pub chips: [u8; 4],
    pub presses: u8,
    pub undo_cnt: u8,
    pub forget_cnt: u8,
}

impl QuillCartRef {
    pub(crate) fn new(owner_cnt: [u8; 32]) -> Self {
        let mut s = Self {
            filt: Vec::new(),
            prev_word: 0xff,
            draft: Vec::new(),
            prev_dlen: 0,
            owner_cnt,
            chips: [0xff; 4],
            presses: 0,
            undo_cnt: 0,
            forget_cnt: 0,
        };
        s.refresh_chips();
        s
    }

    pub(crate) fn refresh_chips(&mut self) {
        let mut best_sc = [0u8; 4];
        let mut best_id = [0xffu8; 4];
        for (wi, lw) in CART_LEXICON.iter().enumerate() {
            let wb = lw.word.as_bytes();
            let g0 = letter_group(wb[0]);
            let g1 = if wb.len() > 1 { letter_group(wb[1]) } else { 0 };
            let g2 = if wb.len() > 2 { letter_group(wb[2]) } else { 0 };
            let wgs = [g0, g1, g2];
            if !self.filt.iter().enumerate().all(|(i, &g)| wgs[i] == g) {
                continue;
            }
            let mut sc = lw.base_w;
            if lw.prev_hint != 0xff && lw.prev_hint == self.prev_word {
                sc = sc.saturating_add(32);
            }
            sc = sc.saturating_add(self.owner_cnt[wi]);
            for slot in 0..4usize {
                if sc > best_sc[slot] {
                    for j in (slot + 1..4).rev() {
                        best_sc[j] = best_sc[j - 1];
                        best_id[j] = best_id[j - 1];
                    }
                    best_sc[slot] = sc;
                    best_id[slot] = wi as u8;
                    break;
                }
            }
        }
        self.chips = best_id;
    }

    pub(crate) fn push_group(&mut self, g: u8) {
        self.presses += 1;
        if self.filt.len() < 3 {
            self.filt.push(g);
            self.refresh_chips();
        }
    }

    pub(crate) fn accept_chip(&mut self, slot: usize) {
        self.presses += 1;
        let wid = self.chips[slot];
        if wid == 0xff {
            return;
        }
        self.prev_dlen = self.draft.len();
        for &b in CART_LEXICON[usize::from(wid)].word.as_bytes() {
            if self.draft.len() < 63 {
                self.draft.push(b);
            }
        }
        if self.draft.len() < 63 {
            self.draft.push(b' ');
        }
        self.prev_word = wid;
        self.filt.clear();
        self.owner_cnt[usize::from(wid)] = self.owner_cnt[usize::from(wid)].saturating_add(16).min(120);
        self.refresh_chips();
    }

    pub(crate) fn undo(&mut self) {
        self.presses += 1;
        self.undo_cnt += 1;
        self.draft.truncate(self.prev_dlen);
        self.filt.clear();
        self.refresh_chips();
    }

    pub(crate) fn forget_me(&mut self) {
        self.presses += 1;
        self.forget_cnt += 1;
        self.owner_cnt = [0u8; 32];
        self.filt.clear();
        self.refresh_chips();
    }

    pub(crate) fn sram_crc16(&self) -> u16 {
        let mut buf = [0u8; 46];
        buf[0..4].copy_from_slice(b"QL01");
        buf[4..36].copy_from_slice(&self.owner_cnt);
        crc16_ccitt(&buf, 0xffff)
    }

    /// Generate exact controller button presses to enter `word_id` from current state!
    pub(crate) fn encode_word_presses(&mut self, target_wid: u8) -> Result<Vec<u16>, String> {
        let wb = CART_LEXICON[usize::from(target_wid)].word.as_bytes();
        let mut btns = Vec::new();
        let chip_btns = [BTN_B, BTN_Y, BTN_X, BTN_A];
        let grp_btns = [BTN_UP, BTN_RIGHT, BTN_DOWN, BTN_LEFT];
        for step in 0..=3usize {
            if let Some(slot) = self.chips.iter().position(|&id| id == target_wid) {
                btns.push(chip_btns[slot]);
                self.accept_chip(slot);
                return Ok(btns);
            }
            if step == 3 {
                break;
            }
            let g = if step < wb.len() { letter_group(wb[step]) } else { 0 };
            btns.push(grp_btns[usize::from(g)]);
            self.push_group(g);
        }
        Err(format!("word {target_wid} not reachable in 3 group presses"))
    }
}

fn pack_lexicon() -> [u8; 512] {
    let mut out = [0u8; 512];
    for (wi, lw) in CART_LEXICON.iter().enumerate() {
        let base = wi * 16;
        let wb = lw.word.as_bytes();
        out[base] = wb.len() as u8;
        out[base + 1] = letter_group(wb[0]);
        out[base + 2] = if wb.len() > 1 { letter_group(wb[1]) } else { 0 };
        out[base + 3] = if wb.len() > 2 { letter_group(wb[2]) } else { 0 };
        out[base + 4] = lw.base_w;
        out[base + 5] = lw.prev_hint;
        let clen = wb.len().min(10);
        out[base + 6..base + 6 + clen].copy_from_slice(&wb[..clen]);
    }
    out
}

fn build_quill_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("quill-build")?;
    let obj = temp.path().join("bench_quill.o");
    let linked = temp.path().join("bench_quill.sfc");
    let src = repo.join("src/bench_quill.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/lorom32.cfg");
    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path not UTF-8")?,
            "-o",
            obj.to_str().ok_or("obj path not UTF-8")?,
            src.to_str().ok_or("src path not UTF-8")?,
        ],
    )?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path not UTF-8")?,
            "-o",
            linked.to_str().ok_or("out path not UTF-8")?,
            obj.to_str().ok_or("obj path not UTF-8")?,
        ],
    )?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench_quill.sfc: {e}"))?;
    let at = rom
        .windows(LEX_MARKER.len())
        .position(|w| w == LEX_MARKER)
        .ok_or("missing T4S-QUILL-LEXICON marker")?;
    let lex = pack_lexicon();
    rom[at..at + lex.len()].copy_from_slice(&lex);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Dual-core check `quill-check --core <libretro.so>` (#148):
/// verifies `typing-sim` + native 65816 Quill entry, L undo, SRAM owner-lexicon adaptation
/// reducing presses on cold reboot, and SELECT Forget Me reset on both Snes9x and Mesen-S!
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("quill-check requires --core <libretro.so>")?;
    let sim = run_typing_sim()?;
    let rom = build_quill_rom(repo)?;

    // Session 1 (Cold SRAM): enter "SIX TIMES NINE " + wrong word + L undo + "GOLD " + START!
    let mut qref = QuillCartRef::new([0u8; 32]);
    let mut seq = Vec::new();
    seq.extend(qref.encode_word_presses(3)?); // SIX
    seq.extend(qref.encode_word_presses(4)?); // TIMES (bigram-boosted to chip 0 -> 1 press!)
    seq.extend(qref.encode_word_presses(5)?); // NINE (bigram-boosted -> 1 press!)
    // Accept chip 0 by mistake, then L undo!
    seq.push(BTN_B);
    qref.accept_chip(0);
    seq.push(BTN_L);
    qref.undo();
    // Now enter GOLD (11) -> record cold presses needed for GOLD!
    let gold_cold_btns = qref.encode_word_presses(11)?;
    let gold_cold_presses = gold_cold_btns.len();
    seq.extend(gold_cold_btns);
    // Boost GOLD again so returning owner promotes GOLD into top-4 zero-prefix chips!
    for _ in 0..2 {
        let b = qref.encode_word_presses(11)?;
        seq.extend(b);
        seq.push(BTN_L);
        qref.undo();
    }
    seq.push(BTN_START);
    qref.presses += 1;

    let mut sram = vec![0xffu8; SRAM_8K];
    let r1 = emu::drive_battery(
        &core,
        &rom,
        75,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let idx = ((f - 6) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &mut sram,
    )?;
    let w1 = r1.wram_prefix(0x0300)?;
    let got_len = usize::from(w1[W_DRAFT_LEN]);
    let got_crc = u16::from_le_bytes([w1[W_SRAM_CRC], w1[W_SRAM_CRC + 1]]);
    let want_crc = qref.sram_crc16();
    if u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]) != CANARY_VAL
        || w1[W_READY] != 1
        || got_len != qref.draft.len()
        || &w1[W_DRAFT..W_DRAFT + got_len] != qref.draft.as_slice()
        || w1[W_PRESSES] != qref.presses
        || w1[W_UNDO_CNT] != qref.undo_cnt
        || w1[W_SUBMIT_CNT] != 1
        || usize::from(w1[W_COMMIT_LEN]) != qref.draft.len()
        || got_crc != want_crc
        || w1[W_OWNER_CNT..W_OWNER_CNT + 32] != qref.owner_cnt
        || w1[W_CHIPS..W_CHIPS + 4] != qref.chips
    {
        return Err(format!(
            "quill-check Session 1 mismatch: draft={:?} vs {:?} crc=${got_crc:04x}/${want_crc:04x}",
            String::from_utf8_lossy(&w1[W_DRAFT..W_DRAFT + got_len]),
            String::from_utf8_lossy(&qref.draft)
        ));
    }

    // Session 2 (Returning Owner cold boot): GOLD (11) is now promoted into zero-prefix top-4 chips -> 1 press!
    let mut qret = QuillCartRef::new(qref.owner_cnt);
    let gold_ret_btns = qret.encode_word_presses(11)?;
    let gold_ret_presses = gold_ret_btns.len();
    if gold_ret_presses >= gold_cold_presses {
        return Err(format!(
            "Returning-owner GOLD presses ({gold_ret_presses}) did not drop below cold ({gold_cold_presses})"
        ));
    }
    let mut seq2 = gold_ret_btns;
    seq2.push(BTN_SELECT); // Forget Me!
    qret.forget_me();

    let mut sram2 = sram;
    let r2 = emu::drive_battery(
        &core,
        &rom,
        40,
        |f| {
            if f >= 6 && (f - 6).is_multiple_of(3) {
                let idx = ((f - 6) / 3) as usize;
                if idx < seq2.len() {
                    return seq2[idx];
                }
            }
            0
        },
        &mut sram2,
    )?;
    let w2 = r2.wram_prefix(0x0300)?;
    // Forget Me leaves the draft and the press counter alone, so after SELECT the emulator
    // still shows the returning-owner entry: GOLD accepted, and one press per scripted button.
    let ret_len = usize::from(w2[W_DRAFT_LEN]);
    if ret_len != qret.draft.len()
        || w2[W_DRAFT..W_DRAFT + ret_len] != *qret.draft.as_slice()
        || w2[W_PRESSES] != qret.presses
        || usize::from(qret.presses) != gold_ret_presses + 1
    {
        return Err(format!(
            "quill-check returning-owner entry mismatch: draft={:?} vs {:?} presses={}/{}",
            String::from_utf8_lossy(&w2[W_DRAFT..W_DRAFT + ret_len]),
            String::from_utf8_lossy(&qret.draft),
            w2[W_PRESSES],
            qret.presses
        ));
    }
    if w2[W_SRAM_OK] != 1
        || w2[W_FORGET_CNT] != 1
        || w2[W_OWNER_CNT..W_OWNER_CNT + 32] != [0u8; 32]
    {
        return Err(format!(
            "quill-check returning-owner + Forget Me failed: sram_ok={} forget={}",
            w2[W_SRAM_OK], w2[W_FORGET_CNT]
        ));
    }

    Ok(format!(
        "quill-check {} OK (typing-sim host {:.1}% savings vs grid on authored phrases | 65816 draft {:?}, L undo, returning-owner GOLD {}->{} press (draft and press counter asserted on the core in both sessions), SRAM CRC ${want_crc:04x}, SELECT forget-me clean)",
        &sfc::sha256_hex(&rom)[..12],
        sim.savings_pct,
        String::from_utf8_lossy(&qref.draft),
        gold_cold_presses,
        gold_ret_presses
    ))
}

/// Labelled SHA-256 digest of the cartridge `quill-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_quill".to_string(), sfc::sha256_hex(&build_quill_rom(repo)?))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_sim_meets_thirty_percent_gate_and_returning_owner_improves() {
        let r = run_typing_sim().unwrap();
        assert!(r.savings_pct >= 30.0);
        assert!(r.quill_return_ppw < r.quill_cold_ppw);
    }
}
