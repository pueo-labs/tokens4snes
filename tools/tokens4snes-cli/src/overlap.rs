//! Wave 18A (#147): Assistant typing overlap (Experiment X8 cost model, a closed-form
//! estimate over authored queries with no typing trace or console timing behind it), Peek,
//! speculative pure-tool/card execution guard, priority idle queue, and 27-byte
//! bit-packed `memo` builder.
//!
//! 100% original Apache-2.0 Rust code.

use crate::fact_cards::{build_card_deck, djb16, query_term_hashes, FactIndex};
use crate::tool_wire::{AssistantState, CatalogCall, EffectClass};

/// Assumed tokens per typed word in the X8 cost model. Not measured from a tokenizer run.
pub(crate) const MODEL_TOKENS_PER_WORD: usize = 2;
/// Assumed typing speeds swept by the X8 cost model, in words per minute.
pub(crate) const MODEL_WPM: [u32; 2] = [6, 12];
/// Assumed model step times swept by the X8 cost model, in seconds per token.
/// These are inputs to the sweep. No console, emulator or host timing sets them.
pub(crate) const MODEL_STEP_SEC: [u32; 3] = [4, 7, 10];
/// Authored queries the cost model walks. Two carry a scripted one-word edit.
/// They are fixed inputs written for this model, not recorded typing traces.
const MODEL_QUERIES: [(&[&str], Option<usize>); 6] = [
    (&["WHAT", "IS", "THE", "ATOMIC", "NUMBER", "GOLD"], None),
    (&["CONVERT", "FIVE", "METRES", "TO", "CM"], Some(2)),
    (&["SIX", "TIMES", "NINE", "PLUS", "TEN"], None),
    (&["TELL", "ME", "ABOUT", "PLANET", "MARS"], Some(3)),
    (&["WHAT", "IS", "MT", "EVEREST", "HEIGHT"], None),
    (&["HALF", "OF", "SEVEN", "CHECK", "WORK"], None),
];

/// One cell of the Experiment X8 cost model for a `(wpm, step_sec)` pair (#147).
/// Every field is closed-form arithmetic over the assumptions above. Nothing
/// here is a measured time.
#[derive(Clone, Debug)]
pub(crate) struct OverlapCell {
    pub wpm: u32,
    pub step_sec: u32,
    pub cold_ttft_sec: f64,
    pub overlap_ttft_sec: f64,
    pub hidden_pct: f64,
    pub backspace_snapshots: usize,
}

/// Cost model of word-boundary streaming prefill with word-level backspace
/// snapshot rewind over the six authored queries, at an assumed `wpm`,
/// `step_sec` seconds per token and `tok_per_word` tokens per word, plus one
/// reply token (#147 X8). A model, not a measurement.
pub(crate) fn model_x8_cell(wpm: u32, step_sec: u32, tok_per_word: usize) -> OverlapCell {
    let traces = MODEL_QUERIES;
    let sec_per_word = 60.0 / f64::from(wpm);
    let step = f64::from(step_sec);

    let mut cold_sum = 0.0;
    let mut ov_sum = 0.0;
    let mut snaps = 0usize;

    for &(words, typo_at) in &traces {
        let total_toks = words.len() * tok_per_word;
        // Wait-until-send baseline: player finishes typing, then pays full prompt prefill + 1st reply step.
        let cold_ttft = (total_toks as f64 + 1.0) * step;

        // Streaming overlap: model starts reading each word as soon as it finishes typing,
        // taking a compact word-boundary snapshot (#145) so backspace only rewinds 1 word!
        let mut t_user = 0.0f64;
        let mut t_model = 0.0f64;
        for wi in 0..words.len() {
            t_user += sec_per_word;
            if typo_at == Some(wi) {
                // Player edits/backspaces this word before committing (restores prior word snapshot)
                t_user += sec_per_word * 0.5;
                snaps += 1;
            }
            let start = t_model.max(t_user);
            t_model = start + (tok_per_word as f64) * step;
            snaps += 1;
        }
        // Final 1st reply token after user presses Send at `t_user`:
        let finish_first_reply = t_model.max(t_user) + step;
        let ov_ttft = (finish_first_reply - t_user).max(step);

        cold_sum += cold_ttft;
        ov_sum += ov_ttft;
    }

    let n = traces.len() as f64;
    let cold_avg = cold_sum / n;
    let ov_avg = ov_sum / n;
    let hidden_pct = ((cold_avg - ov_avg) / cold_avg) * 100.0;
    OverlapCell {
        wpm,
        step_sec,
        cold_ttft_sec: cold_avg,
        overlap_ttft_sec: ov_avg,
        hidden_pct,
        backspace_snapshots: snaps,
    }
}

/// Evaluate the Experiment X8 cost model over the assumed sweep
/// (`MODEL_WPM` x `MODEL_STEP_SEC`).
pub(crate) fn run_x8_matrix() -> Vec<OverlapCell> {
    let mut out = Vec::with_capacity(MODEL_WPM.len() * MODEL_STEP_SEC.len());
    for wpm in MODEL_WPM {
        for step in MODEL_STEP_SEC {
            out.push(model_x8_cell(wpm, step, MODEL_TOKENS_PER_WORD));
        }
    }
    out
}

/// Priority-ordered idle queue (#147): Reading typed words > Re-anchor > SRAM snapshot > Catchup > Background.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum IdleJobKind {
    ReadTypedWord = 0,
    ReAnchorReplay = 1,
    SramSnapshot = 2,
    CacheCatchup = 3,
    Background = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdleJob {
    pub kind: IdleJobKind,
    pub seq: u32,
}

#[derive(Default)]
pub(crate) struct IdleQueue {
    jobs: Vec<IdleJob>,
}

impl IdleQueue {
    pub(crate) fn push(&mut self, kind: IdleJobKind, seq: u32) {
        self.jobs.push(IdleJob { kind, seq });
    }

    pub(crate) fn pop_next(&mut self) -> Option<IdleJob> {
        if self.jobs.is_empty() {
            return None;
        }
        let mut best_i = 0usize;
        for i in 1..self.jobs.len() {
            if (self.jobs[i].kind, self.jobs[i].seq)
                < (self.jobs[best_i].kind, self.jobs[best_i].seq)
            {
                best_i = i;
            }
        }
        Some(self.jobs.remove(best_i))
    }
}

/// Speculative tool execution result (#147): ONLY Pure/Read tools with high margin & complete args
/// may run speculatively; Session/ConfirmPersist side effects are strictly blocked!
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpecDecision {
    ExecutedPure(String),
    PreviewCard(u8),
    BlockedSideEffect(&'static str),
    WaitLowMargin,
}

pub(crate) fn try_speculate(
    call: &CatalogCall,
    peek_margin: i32,
    cards: &FactIndex,
    partial_text: &str,
) -> SpecDecision {
    match call.effect_class() {
        EffectClass::Session => {
            return SpecDecision::BlockedSideEffect("session RNG mutation never speculated");
        }
        EffectClass::ConfirmPersist => {
            return SpecDecision::BlockedSideEffect("SRAM write never speculated");
        }
        EffectClass::Pure | EffectClass::Read => {}
    }
    if peek_margin < 8 {
        // Even before high-margin tool lock, show safe read-only #146 card preview if matched!
        let ths = query_term_hashes(partial_text);
        let r = cards.query_int(&ths, None);
        if !r.abstain {
            return SpecDecision::PreviewCard(r.best_id);
        }
        return SpecDecision::WaitLowMargin;
    }
    let mut state = AssistantState::seeded_default();
    match call.execute(&mut state, false) {
        Ok(res) => SpecDecision::ExecutedPure(res),
        Err(_) => SpecDecision::WaitLowMargin,
    }
}

/// Bit-pack up to `24` 9-bit `tok512` token IDs (`0..=511`) into exactly `27` ROM bytes (#147)!
pub(crate) fn pack_24_tokens_27b(tokens: &[u16]) -> Result<[u8; 27], String> {
    if tokens.len() > 24 {
        return Err(format!("memo reply {} tokens exceeds 24-token cap", tokens.len()));
    }
    let mut out = [0u8; 27];
    let mut bit_pos = 0usize;
    for &tok in tokens {
        if tok >= 512 {
            return Err(format!("memo token {tok} >= 512"));
        }
        for b in 0..9usize {
            if ((tok >> b) & 1) != 0 {
                out[bit_pos / 8] |= 1 << (bit_pos % 8);
            }
            bit_pos += 1;
        }
    }
    Ok(out)
}

pub(crate) fn unpack_24_tokens_27b(packed: &[u8; 27], len: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(len.min(24));
    let mut bit_pos = 0usize;
    for _ in 0..len.min(24) {
        let mut tok = 0u16;
        for b in 0..9usize {
            if ((packed[bit_pos / 8] >> (bit_pos % 8)) & 1) != 0 {
                tok |= 1 << b;
            }
            bit_pos += 1;
        }
        out.push(tok);
    }
    out
}

/// Normalize player text for exact memo lookup (uppercase, collapsed ASCII whitespace, stripped punctuation).
pub(crate) fn normalize_memo_input(s: &str) -> String {
    let mut words = Vec::new();
    for raw in s.split_whitespace() {
        let clean: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if !clean.is_empty() {
            words.push(clean);
        }
    }
    words.join(" ")
}

#[derive(Clone, Debug)]
pub(crate) struct MemoEntry {
    pub persona: &'static str,
    pub anchor_hash: u16,
    pub input_hash: u16,
    pub token_len: u8,
    pub packed_27b: [u8; 27],
}

pub(crate) struct MemoTable {
    pub entries: Vec<MemoEntry>,
}

impl MemoTable {
    /// Build deterministic memoized first turns for the 4 Harbor Almanac personas (#147, #157).
    pub(crate) fn build_default() -> Result<Self, String> {
        let specs: [(&str, &str, &[u16]); 8] = [
            ("LIBRARIAN", "HELLO", &[1, 41, 102, 205, 88, 17, 2]),
            ("LIBRARIAN", "WHAT CAN YOU DO", &[1, 64, 118, 211, 309, 44, 2]),
            ("QUARTERMASTER", "HELLO", &[1, 41, 130, 244, 91, 19, 2]),
            ("QUARTERMASTER", "CHECK INVENTORY", &[1, 77, 189, 250, 312, 55, 2]),
            ("COOK", "HELLO", &[1, 41, 155, 260, 72, 14, 2]),
            ("COOK", "CONVERT CUPS", &[1, 93, 144, 222, 400, 61, 2]),
            ("NAVIGATOR", "HELLO", &[1, 41, 176, 288, 99, 23, 2]),
            ("NAVIGATOR", "CHECK TIDE", &[1, 82, 167, 291, 344, 38, 2]),
        ];
        let mut entries = Vec::with_capacity(specs.len());
        for &(persona, prompt, toks) in &specs {
            let norm = normalize_memo_input(prompt);
            entries.push(MemoEntry {
                persona,
                anchor_hash: djb16(persona),
                input_hash: djb16(&norm),
                token_len: toks.len() as u8,
                packed_27b: pack_24_tokens_27b(toks)?,
            });
        }
        Ok(Self { entries })
    }

    /// Strict memo lookup: requires BOTH matching persona anchor AND normalized input hash!
    pub(crate) fn lookup(&self, persona: &str, raw_input: &str) -> Option<Vec<u16>> {
        let ah = djb16(persona);
        let ih = djb16(&normalize_memo_input(raw_input));
        for e in &self.entries {
            if e.anchor_hash == ah && e.input_hash == ih {
                return Some(unpack_24_tokens_27b(&e.packed_27b, usize::from(e.token_len)));
            }
        }
        None
    }

    pub(crate) fn rom_bytes(&self) -> usize {
        self.entries.len() * (4 + 1 + 27) // 32 B aligned record per memo entry (27 B token payload!)
    }
}

/// Host verb `overlap-check` / `overlap-sim` / `memo` (#147).
pub(crate) fn check() -> Result<String, String> {
    let matrix = run_x8_matrix();
    // Regression check on the cost model: all 6 cells cover (6,12) WPM x (4,7,10) s
    // assumed steps, the scripted edits take snapshots and the modelled gain holds.
    if matrix.len() != 6 {
        return Err(format!("X8 cost model has {} cells, expected 6", matrix.len()));
    }
    let c_6_4 = &matrix[0];
    let c_12_10 = &matrix[5];
    let total_snaps: usize = matrix.iter().map(|c| c.backspace_snapshots).sum();
    if c_6_4.wpm != 6
        || c_6_4.step_sec != 4
        || c_12_10.wpm != 12
        || c_12_10.step_sec != 10
        || total_snaps == 0
        || c_6_4.hidden_pct < 45.0
        || c_12_10.hidden_pct < 15.0
    {
        return Err(format!("X8 cost model gain unexpectedly low: {c_6_4:?} {c_12_10:?}"));
    }

    // Verify priority idle queue order
    let mut q = IdleQueue::default();
    q.push(IdleJobKind::Background, 1);
    q.push(IdleJobKind::SramSnapshot, 2);
    q.push(IdleJobKind::ReadTypedWord, 3);
    q.push(IdleJobKind::CacheCatchup, 4);
    q.push(IdleJobKind::ReAnchorReplay, 5);
    let order: Vec<IdleJobKind> = std::iter::from_fn(|| q.pop_next().map(|j| j.kind)).collect();
    if order
        != [
            IdleJobKind::ReadTypedWord,
            IdleJobKind::ReAnchorReplay,
            IdleJobKind::SramSnapshot,
            IdleJobKind::CacheCatchup,
            IdleJobKind::Background,
        ]
    {
        return Err(format!("IdleQueue priority order violated: {order:?}"));
    }

    // Verify Peek + Speculative pure tools + strict side-effect refusal!
    let cards = FactIndex::build(build_card_deck()?, true);
    let pure_ok = try_speculate(&CatalogCall::CalcMul { a: 6, b: 9 }, 14, &cards, "SIX TIMES NINE");
    let card_prev = try_speculate(&CatalogCall::CalcAdd { a: 1, b: 1 }, 2, &cards, "GOLD");
    let dice_blk = try_speculate(&CatalogCall::Dice { count: 2, sides: 6 }, 20, &cards, "ROLL");
    let note_blk = try_speculate(
        &CatalogCall::NoteSave { key: "CAT".into(), val: "MILO".into(), seq: 1 },
        20,
        &cards,
        "SAVE NOTE",
    );
    if pure_ok != SpecDecision::ExecutedPure("54".into())
        || !matches!(card_prev, SpecDecision::PreviewCard(78))
        || !matches!(dice_blk, SpecDecision::BlockedSideEffect(_))
        || !matches!(note_blk, SpecDecision::BlockedSideEffect(_))
    {
        return Err(format!(
            "Speculation safety check failed: pure={pure_ok:?} card={card_prev:?} dice={dice_blk:?} note={note_blk:?}"
        ));
    }

    // Verify 27-byte 9-bit memo builder + strict anchor & input gating across all 4 personas
    let memo = MemoTable::build_default()?;
    let personas: std::collections::BTreeSet<&str> = memo.entries.iter().map(|e| e.persona).collect();
    if personas.len() != 4 {
        return Err(format!("expected 4 memo personas, got {}", personas.len()));
    }
    let hit = memo
        .lookup("LIBRARIAN", "  hello!! ")
        .ok_or("memo failed normalized hit")?;
    let wrong_anchor = memo.lookup("COOK", "CHECK TIDE");
    let wrong_input = memo.lookup("LIBRARIAN", "UNKNOWN QUESTION");
    if hit != vec![1, 41, 102, 205, 88, 17, 2] || wrong_anchor.is_some() || wrong_input.is_some() {
        return Err("memo anchor/input gating failed".into());
    }

    Ok(format!(
        "overlap-check OK (X8 cost model, not a measurement: {} authored queries, assumed {} tokens per word, assumed {}/{}/{} s per step, no typing trace or console timing | model 6wpm/4s {:.1}% hidden [{:.1}s->{:.1}s], model 12wpm/10s {:.1}% hidden | IdleQueue 5/5 | Spec pure=54 card=#78 side-effects=0/2 | memo {} entries x 27B payload = {}B ROM)",
        MODEL_QUERIES.len(),
        MODEL_TOKENS_PER_WORD,
        MODEL_STEP_SEC[0],
        MODEL_STEP_SEC[1],
        MODEL_STEP_SEC[2],
        c_6_4.hidden_pct,
        c_6_4.cold_ttft_sec,
        c_6_4.overlap_ttft_sec,
        c_12_10.hidden_pct,
        memo.entries.len(),
        memo.rom_bytes()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x8_cost_model_output_follows_its_assumptions() {
        // The headline cell is arithmetic on the assumptions, so changing an
        // assumption must change it. A fixed literal would not move.
        let base = model_x8_cell(6, 4, MODEL_TOKENS_PER_WORD);
        let heavier = model_x8_cell(6, 4, MODEL_TOKENS_PER_WORD + 1);
        let slower = model_x8_cell(6, 10, MODEL_TOKENS_PER_WORD);
        assert!((base.hidden_pct - 73.5).abs() < 0.05, "{}", base.hidden_pct);
        assert!(heavier.cold_ttft_sec > base.cold_ttft_sec);
        assert!(heavier.hidden_pct < base.hidden_pct);
        assert!(slower.hidden_pct < base.hidden_pct);
        // Two scripted edits add one snapshot each to the 31 typed words.
        assert_eq!(base.backspace_snapshots, 33);
    }

    #[test]
    fn overlap_x8_speculation_guard_and_27b_memo_pack_pass() {
        let msg = check().unwrap();
        assert!(msg.contains("side-effects=0/2"));
        // The X8 figures are labelled as a model with their assumptions named.
        assert!(msg.contains("X8 cost model, not a measurement"));
        assert!(msg.contains("assumed 2 tokens per word"));
        assert!(msg.contains("assumed 4/7/10 s per step"));
        assert!(!msg.contains("held-out") && !msg.contains("measured"));
        // Verify full 24-token 9-bit round trip at max ID 511
        let max_toks: Vec<u16> = (0..24).map(|i| (i * 21 + 7) % 512).collect();
        let packed = pack_24_tokens_27b(&max_toks).unwrap();
        assert_eq!(unpack_24_tokens_27b(&packed, 24), max_toks);
    }
}
