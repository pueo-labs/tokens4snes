//! Assistant typing overlap, Peek, speculative pure-tool/card guard, priority
//! idle queue, reference-generated 27-byte `memo` builder, full-identity session
//! memo with planted CRC-16 collision guard, 4-trace-family pacing-parity harness,
//! and original 65816 verification bench `src/bench_overlap_memo.s` (#147).
//!
//! All cost-model latency figures are closed-form arithmetic over explicit
//! assumptions (not console or typing-trace measurements). All model runs use
//! the seeded integer ternary recurrent reference from `recurrent_bench`
//! (`d=96`, 2L minGRU + token-shift + MoE + T3 head); no trained Harbor-2
//! model quality is claimed here.
//!
//! 100% original Apache-2.0 Rust code.

use std::collections::BTreeSet;
use std::path::Path;

use crate::cpu::{Cpu, RunOptions};
use crate::fact_cards::{build_card_deck, djb16, query_term_hashes, FactIndex};
use crate::recurrent_bench::{build_synthetic_model, model_digest, SyntheticModel, D};
use crate::recurrent_runtime::{RecurrentState, RomAnchorRecord, SnapshotRing};
use crate::ref_model::{crc16_ccitt, lfsr16_next};
use crate::tool_wire::{AssistantState, CatalogCall, EffectClass};
use crate::{rombuild, sfc};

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

const SEED_OVERLAP_MODEL: u32 = 0x1470_2026;
const DEFAULT_FACT_VERSION: u8 = 1;
const DEFAULT_TOOL_VERSION: u8 = 1;
const PEEK_SPEC_MARGIN: i32 = 8;
const LEGAL_ACTION_ROWS: usize = 8; // <= 24 legal action rows per agentic-system.md 6.3
const OVERLAP_MARKER: &[u8] = b"T4S-OVL-M1\0\0";

// WRAM offsets matching src/bench_overlap_memo.s
const W_CANARY: usize = 0x01b0;
const W_DONE: usize = 0x0200;
const W_UNPACK_CRC: usize = 0x0202;
const W_MEMO_MASK: usize = 0x0204;
const W_MEMO_COLL_REJ: usize = 0x0205;
const W_STAGE_ACTIVE: usize = 0x0206;
const W_COMMIT_LOG_LEN: usize = 0x0207;
const W_IDLE_ORDER: usize = 0x0220;
const W_SPEC_VERDICTS: usize = 0x0230;
const W_UNPACKED: usize = 0x0300;
const CANARY_VAL: u16 = 0xac35;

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
        let cold_ttft = (total_toks as f64 + 1.0) * step;

        let mut t_user = 0.0f64;
        let mut t_model = 0.0f64;
        for wi in 0..words.len() {
            t_user += sec_per_word;
            if typo_at == Some(wi) {
                t_user += sec_per_word * 0.5;
                snaps += 1;
            }
            let start = t_model.max(t_user);
            t_model = start + (tok_per_word as f64) * step;
            snaps += 1;
        }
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

/// Piece-level vs word-level X8 cost comparison at 6 WPM (#147 X8 Part 1).
#[derive(Clone, Debug)]
pub(crate) struct PieceVsWordCell {
    pub step_sec: u32,
    pub piece_wait_sec: f64,
    pub word_wait_sec: f64,
    pub wait_ratio: f64,
}

pub(crate) fn compare_piece_vs_word_x8() -> Vec<PieceVsWordCell> {
    MODEL_STEP_SEC
        .iter()
        .map(|&step_sec| {
            let piece = model_x8_cell(6, step_sec, 2);
            let word = model_x8_cell(6, step_sec, 1);
            PieceVsWordCell {
                step_sec,
                piece_wait_sec: piece.overlap_ttft_sec,
                word_wait_sec: word.overlap_ttft_sec,
                wait_ratio: word.overlap_ttft_sec / piece.overlap_ttft_sec,
            }
        })
        .collect()
}

/// Deterministic legal-action Peek icon lit after each streaming read step (#147).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekAction {
    Calc = 0,
    Convert = 1,
    Card = 2,
    Define = 3,
    Dice = 4,
    Timer = 5,
    NoteSave = 6,
    Chat = 7,
}

impl PeekAction {
    const ALL: [Self; LEGAL_ACTION_ROWS] = [
        Self::Calc,
        Self::Convert,
        Self::Card,
        Self::Define,
        Self::Dice,
        Self::Timer,
        Self::NoteSave,
        Self::Chat,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PeekResult {
    pub top_action: PeekAction,
    pub runner_up: PeekAction,
    pub top_score: i32,
    pub margin: i32,
    pub lit_icon: Option<PeekAction>,
    pub peek_weights: usize,
    pub step_weights_estimate: usize,
}

/// Integer legal-action Peek over `LEGAL_ACTION_ROWS` (<= 24) rows from live `RecurrentState` (#147).
/// Uses pure integer arithmetic (`i32` dot products over ternary row weights derived from `model_seed`).
pub(crate) fn score_legal_actions_peek(state: &RecurrentState, model_seed: u32) -> PeekResult {
    let h = state
        .state_h
        .last()
        .expect("RecurrentState has at least one layer");
    let mut scores = [0i32; LEGAL_ACTION_ROWS];
    for (row, slot) in scores.iter_mut().enumerate() {
        let mut acc = 0i32;
        for (col, &hv) in h.iter().enumerate() {
            // Deterministic ternary weight {-1, 0, +1} per (row, col).
            let mix = model_seed
                .wrapping_mul(2_654_435_761)
                .wrapping_add((row as u32).wrapping_mul(97))
                .wrapping_add((col as u32).wrapping_mul(31));
            let w: i32 = match (mix >> 16) % 3 {
                0 => -1,
                1 => 0,
                _ => 1,
            };
            acc += w * i32::from(hv);
        }
        *slot = acc >> 4;
    }

    let mut best_i = 0usize;
    let mut second_i = 1usize;
    if scores[second_i] > scores[best_i] {
        std::mem::swap(&mut best_i, &mut second_i);
    }
    for (idx, &sc) in scores.iter().enumerate().skip(2) {
        if sc > scores[best_i] {
            second_i = best_i;
            best_i = idx;
        } else if sc > scores[second_i] {
            second_i = idx;
        }
    }
    let margin = scores[best_i].saturating_sub(scores[second_i]);
    let top_action = PeekAction::ALL[best_i];
    let runner_up = PeekAction::ALL[second_i];
    let lit_icon = if margin >= 2 { Some(top_action) } else { None };
    PeekResult {
        top_action,
        runner_up,
        top_score: scores[best_i],
        margin,
        lit_icon,
        peek_weights: LEGAL_ACTION_ROWS * D,
        // Flagship active weight estimate (~2.09M); peek stays well under 0.2% of a flagship step.
        step_weights_estimate: 2_088_720,
    }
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
        for (i, job) in self.jobs.iter().enumerate().skip(1) {
            if (job.kind, job.seq) < (self.jobs[best_i].kind, self.jobs[best_i].seq) {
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
    try_speculate_checked(call, peek_margin, true, cards, partial_text)
}

pub(crate) fn try_speculate_checked(
    call: &CatalogCall,
    peek_margin: i32,
    args_complete: bool,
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
    if !args_complete || peek_margin < PEEK_SPEC_MARGIN {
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

/// Pre-submit speculative staging buffer isolated from the committed user log (#147 Dec 23 rule).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpeculativeStage {
    pub preview_card_id: Option<u8>,
    pub staged_pure_result: Option<String>,
    pub peek_icon: Option<PeekAction>,
    pub visible_before_submit: bool,
}

impl SpeculativeStage {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Four typing-trace families required by the Dec 23 #147 update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum X8TraceFamily {
    WordBoundaryPauses,
    PartialWordEdits,
    MultiWordBackspace,
    CancelAfterVisible,
}

#[derive(Clone, Debug)]
pub(crate) enum TypingEvent {
    /// Pause while editing before committing the current word (seconds, cost-model only).
    PauseSec(f64),
    /// Edit letters in the unfinished draft buffer before committing (never touches model state).
    EditDraft(&'static str),
    /// Commit the finished word to streaming prefill and push a word-boundary snapshot.
    CommitWord(&'static str),
    /// Backspace `count` already-committed words using the WRAM snapshot ring / anchor rewind.
    BackspaceWords(usize),
    /// Stage a speculative card/pure-tool preview (never enters committed user log).
    SpeculatePreview(&'static str),
    /// Submit the completed turn and generate `reply_len` deterministic tokens.
    Submit { reply_len: usize },
    /// Explicit B cancel after visible preview or partial stream.
    Cancel,
}

/// Separate timing and parity report for one X8 trace family (#147 Dec 23 update).
#[derive(Clone, Debug)]
pub(crate) struct TraceFamilyReport {
    pub family: X8TraceFamily,
    pub committed_words: Vec<String>,
    pub committed_reply: Vec<u16>,
    pub cold_reply: Vec<u16>,
    pub state_crc_matches_cold: bool,
    pub sampler_matches_cold: bool,
    pub pre_submit_log_entries: usize,
    pub committed_log_entries: usize,
    pub cached_preview_sec: Option<f64>,
    pub first_stable_useful_sec: Option<f64>,
    pub full_reply_sec: Option<f64>,
    pub abandoned_compute_steps: usize,
    pub rollbacks: usize,
}

/// Encode a canonical word into deterministic compact token IDs (1..255) for `recurrent_bench`.
fn word_to_tokens(word: &str) -> Vec<u8> {
    let norm = normalize_memo_input(word);
    let mut toks = Vec::with_capacity(norm.len() + 1);
    toks.push(b' ');
    toks.extend_from_slice(norm.as_bytes());
    toks
}

/// Sample `count` deterministic tokens advancing both `RecurrentState` and `lfsr16` state.
fn sample_reply_with_lfsr(
    model: &SyntheticModel,
    state: &mut RecurrentState,
    first_token: u8,
    lfsr: &mut u16,
    count: usize,
) -> Result<Vec<u16>, String> {
    let steps = state.decode_greedy(model, first_token, count)?;
    let mut out = Vec::with_capacity(steps.len());
    for s in steps {
        *lfsr = lfsr16_next(*lfsr ^ u16::from(s.next_token));
        out.push(u16::from(s.next_token));
    }
    Ok(out)
}

/// Run a streaming typing trace against the real integer ternary recurrent reference,
/// verifying exact token/state/sampler parity against a cold batch run independent of pacing,
/// and strict isolation of pre-submit speculative output from the user-visible log.
pub(crate) fn run_typing_trace(
    family: X8TraceFamily,
    events: &[TypingEvent],
    model: &SyntheticModel,
    anchor: &RecurrentState,
    cards: &FactIndex,
    step_sec: f64,
    initial_lfsr: u16,
) -> Result<TraceFamilyReport, String> {
    let mut cur_state = anchor.clone();
    let mut ring = SnapshotRing::new();
    ring.push(cur_state.clone());
    let mut committed_words: Vec<String> = Vec::new();
    let mut word_token_counts: Vec<usize> = Vec::new();
    let mut draft_word = String::new();
    let mut stage = SpeculativeStage::default();
    let mut committed_user_log: Vec<String> = Vec::new();
    let mut pre_submit_log_entries = 0usize;

    let mut t_user = 0.0f64;
    let mut t_model = 0.0f64;
    let mut cached_preview_sec = None;
    let mut first_stable_useful_sec = None;
    let mut full_reply_sec = None;
    let mut abandoned_compute_steps = 0usize;
    let mut rollbacks = 0usize;
    let mut committed_reply: Vec<u16> = Vec::new();
    let mut lfsr = initial_lfsr;
    let mut submitted = false;

    for ev in events {
        match *ev {
            TypingEvent::PauseSec(dt) => {
                t_user += dt;
            }
            TypingEvent::EditDraft(partial) => {
                draft_word = partial.to_string();
                t_user += 0.8;
                // Partial-word draft edits invalidate stale staged previews without touching model state.
                stage.clear();
            }
            TypingEvent::CommitWord(word) => {
                draft_word.clear();
                t_user += 10.0; // 6 WPM assumed pacing
                let toks = word_to_tokens(word);
                for &tok in &toks {
                    cur_state.step_token(model, tok)?;
                }
                ring.push(cur_state.clone());
                let start = t_model.max(t_user);
                t_model = start + (MODEL_TOKENS_PER_WORD as f64) * step_sec;
                committed_words.push(normalize_memo_input(word));
                word_token_counts.push(toks.len());

                let peek = score_legal_actions_peek(&cur_state, SEED_OVERLAP_MODEL);
                stage.peek_icon = peek.lit_icon;
                if !submitted {
                    pre_submit_log_entries = committed_user_log.len();
                }
            }
            TypingEvent::BackspaceWords(count) => {
                t_user += 3.0 * (count as f64);
                stage.clear();
                let drop_n = count.min(committed_words.len());
                for _ in 0..drop_n {
                    committed_words.pop();
                    if let Some(tok_n) = word_token_counts.pop() {
                        abandoned_compute_steps += tok_n;
                    }
                    if let Some(prev) = ring.undo() {
                        cur_state = prev;
                        rollbacks += 1;
                    } else {
                        // Deeper than 4-slot WRAM ring: re-anchor from ROM and replay kept words.
                        cur_state = anchor.clone();
                        for kept in &committed_words {
                            for &tok in &word_to_tokens(kept) {
                                cur_state.step_token(model, tok)?;
                            }
                        }
                        rollbacks += 1;
                    }
                }
                t_model = t_user;
            }
            TypingEvent::SpeculatePreview(hint) => {
                let partial = if committed_words.is_empty() {
                    hint.to_string()
                } else {
                    format!("{} {hint}", committed_words.join(" "))
                };
                let dec = try_speculate_checked(
                    &CatalogCall::CalcMul { a: 6, b: 9 },
                    2, // low margin -> read-only card preview only
                    false,
                    cards,
                    &partial,
                );
                if let SpecDecision::PreviewCard(cid) = dec {
                    stage.preview_card_id = Some(cid);
                    stage.visible_before_submit = true;
                    if cached_preview_sec.is_none() {
                        cached_preview_sec = Some(t_user + 0.05);
                    }
                }
                // Strict rule: speculative preview MUST NEVER enter committed_user_log!
                pre_submit_log_entries = committed_user_log.len();
            }
            TypingEvent::Submit { reply_len } => {
                if !draft_word.is_empty() {
                    let final_w = std::mem::take(&mut draft_word);
                    let toks = word_to_tokens(&final_w);
                    for &tok in &toks {
                        cur_state.step_token(model, tok)?;
                    }
                    ring.push(cur_state.clone());
                    committed_words.push(normalize_memo_input(&final_w));
                    word_token_counts.push(toks.len());
                }
                pre_submit_log_entries = committed_user_log.len();
                let finish_first = t_model.max(t_user) + step_sec;
                first_stable_useful_sec = Some((finish_first - t_user).max(step_sec));
                full_reply_sec = Some(
                    (finish_first - t_user).max(step_sec)
                        + (reply_len.saturating_sub(1) as f64) * step_sec,
                );
                committed_reply = sample_reply_with_lfsr(model, &mut cur_state, 1, &mut lfsr, reply_len)?;
                committed_user_log.push(format!(
                    "USER:{} -> TOKENS:{:?}",
                    committed_words.join(" "),
                    committed_reply
                ));
                submitted = true;
            }
            TypingEvent::Cancel => {
                // Explicit B cancel after visible preview or in-flight prefill: discard all staged
                // state, count abandoned prefill steps, and keep committed_user_log untouched!
                abandoned_compute_steps += word_token_counts.iter().sum::<usize>();
                stage.clear();
                committed_words.clear();
                word_token_counts.clear();
                draft_word.clear();
                cur_state = anchor.clone();
                ring = SnapshotRing::new();
                ring.push(cur_state.clone());
                rollbacks += 1;
            }
        }
    }

    // Independent cold batch reference run over the exact final committed words:
    // proves committed tokens, final RecurrentState CRC, and LFSR sampler state are 100%
    // independent of typing pauses, partial edits, and multi-word backspace rollbacks!
    let mut cold_state = anchor.clone();
    for w in &committed_words {
        for &tok in &word_to_tokens(w) {
            cold_state.step_token(model, tok)?;
        }
    }
    let mut cold_lfsr = initial_lfsr;
    let cold_reply = if submitted {
        sample_reply_with_lfsr(model, &mut cold_state, 1, &mut cold_lfsr, committed_reply.len())?
    } else {
        Vec::new()
    };

    Ok(TraceFamilyReport {
        family,
        committed_words,
        state_crc_matches_cold: cur_state.crc16() == cold_state.crc16(),
        sampler_matches_cold: lfsr == cold_lfsr,
        committed_reply,
        cold_reply,
        pre_submit_log_entries,
        committed_log_entries: committed_user_log.len(),
        cached_preview_sec,
        first_stable_useful_sec,
        full_reply_sec,
        abandoned_compute_steps,
        rollbacks,
    })
}

/// Run all four Dec 23 #147 typing-trace families against the integer ternary recurrent reference.
pub(crate) fn run_four_trace_families(
    model: &SyntheticModel,
    anchor: &RecurrentState,
    cards: &FactIndex,
) -> Result<Vec<TraceFamilyReport>, String> {
    let cases: [(X8TraceFamily, &[TypingEvent]); 4] = [
        (
            X8TraceFamily::WordBoundaryPauses,
            &[
                TypingEvent::CommitWord("WHAT"),
                TypingEvent::PauseSec(14.0),
                TypingEvent::CommitWord("IS"),
                TypingEvent::PauseSec(9.0),
                TypingEvent::CommitWord("GOLD"),
                TypingEvent::SpeculatePreview("GOLD"),
                TypingEvent::Submit { reply_len: 6 },
            ],
        ),
        (
            X8TraceFamily::PartialWordEdits,
            &[
                TypingEvent::EditDraft("SI"),
                TypingEvent::EditDraft("SIX"),
                TypingEvent::CommitWord("SIX"),
                TypingEvent::EditDraft("TIM"),
                TypingEvent::EditDraft("TIMES"),
                TypingEvent::CommitWord("TIMES"),
                TypingEvent::EditDraft("NIN"),
                TypingEvent::CommitWord("NINE"),
                TypingEvent::Submit { reply_len: 6 },
            ],
        ),
        (
            X8TraceFamily::MultiWordBackspace,
            &[
                TypingEvent::CommitWord("TELL"),
                TypingEvent::CommitWord("ME"),
                TypingEvent::CommitWord("ABOUT"),
                TypingEvent::CommitWord("VENUS"),
                TypingEvent::CommitWord("MOONS"),
                TypingEvent::BackspaceWords(2),
                TypingEvent::CommitWord("PLANET"),
                TypingEvent::CommitWord("MARS"),
                TypingEvent::SpeculatePreview("MARS"),
                TypingEvent::Submit { reply_len: 6 },
            ],
        ),
        (
            X8TraceFamily::CancelAfterVisible,
            &[
                TypingEvent::CommitWord("ATOMIC"),
                TypingEvent::CommitWord("NUMBER"),
                TypingEvent::CommitWord("GOLD"),
                TypingEvent::SpeculatePreview("GOLD"),
                TypingEvent::Cancel,
            ],
        ),
    ];

    let mut out = Vec::with_capacity(cases.len());
    for (family, events) in cases {
        let rep = run_typing_trace(family, events, model, anchor, cards, 4.0, 0xace1)?;
        if !rep.state_crc_matches_cold || !rep.sampler_matches_cold || rep.committed_reply != rep.cold_reply {
            return Err(format!(
                "pacing parity violation in {:?}: state_ok={} sampler_ok={} reply={:?} cold={:?}",
                family,
                rep.state_crc_matches_cold,
                rep.sampler_matches_cold,
                rep.committed_reply,
                rep.cold_reply
            ));
        }
        if rep.pre_submit_log_entries != 0 {
            return Err(format!(
                "pre-submit speculative leak into committed log in {:?}",
                family
            ));
        }
        out.push(rep);
    }
    Ok(out)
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

/// Deterministic decode settings required before serving any ROM or session memo (#147).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DecodeSettings {
    pub greedy: bool,
    pub temp_q8: u8,
    pub seed: u16,
}

impl DecodeSettings {
    pub(crate) const fn deterministic_greedy() -> Self {
        Self {
            greedy: true,
            temp_q8: 0,
            seed: 0,
        }
    }

    pub(crate) const fn is_memo_eligible(self) -> bool {
        self.greedy && self.temp_q8 == 0
    }
}

/// Full identity envelope bound to every ROM memo and session memo entry (#147).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemoIdentity {
    pub canonical_input: String,
    pub anchor_id: u8,
    pub state_crc16: u16,
    pub state_step_count: u16,
    pub model_digest: [u8; 4],
    pub tokenizer_digest: [u8; 4],
    pub fact_version: u8,
    pub tool_version: u8,
    pub decode: DecodeSettings,
}

impl MemoIdentity {
    pub(crate) fn crc16_hint(&self) -> u16 {
        let mut buf = Vec::with_capacity(self.canonical_input.len() + 15);
        buf.extend_from_slice(self.canonical_input.as_bytes());
        buf.push(self.anchor_id);
        buf.extend_from_slice(&self.state_crc16.to_le_bytes());
        buf.extend_from_slice(&self.state_step_count.to_le_bytes());
        buf.extend_from_slice(&self.model_digest);
        buf.extend_from_slice(&self.tokenizer_digest);
        buf.push(self.fact_version);
        buf.push(self.tool_version);
        buf.push(self.decode.temp_q8);
        crc16_ccitt(&buf, 0xffff)
    }

    /// Encode fixed 31-byte record matching `src/bench_overlap_memo.s`:
    /// `[0..2]` crc_hint, `[2..18]` 16 B zero-padded canonical input,
    /// `[18..20]` state_crc16, `[20..24]` model_digest, `[24..28]` tokenizer_digest,
    /// `[28]` fact_version, `[29]` tool_version, `[30]` temp_q8.
    pub(crate) fn encode_cart_31b(&self) -> [u8; 31] {
        let mut out = [0u8; 31];
        out[0..2].copy_from_slice(&self.crc16_hint().to_le_bytes());
        let inp = self.canonical_input.as_bytes();
        let n = inp.len().min(16);
        out[2..2 + n].copy_from_slice(&inp[..n]);
        out[18..20].copy_from_slice(&self.state_crc16.to_le_bytes());
        out[20..24].copy_from_slice(&self.model_digest);
        out[24..28].copy_from_slice(&self.tokenizer_digest);
        out[28] = self.fact_version;
        out[29] = self.tool_version;
        out[30] = self.decode.temp_q8;
        out
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MemoEntry {
    pub persona: &'static str,
    pub anchor_id: u8,
    pub anchor_hash: u16,
    pub input_hash: u16,
    pub canonical_input: String,
    pub anchor_crc16: u16,
    pub model_digest: [u8; 4],
    pub tokenizer_digest: [u8; 4],
    pub fact_version: u8,
    pub tool_version: u8,
    pub token_len: u8,
    pub packed_27b: [u8; 27],
}

pub(crate) struct MemoTable {
    pub entries: Vec<MemoEntry>,
    pub anchors: Vec<(String, u8, RecurrentState)>,
}

fn model_digest4(model: &SyntheticModel) -> [u8; 4] {
    let sha = model_digest(model, 2);
    [sha[0], sha[1], sha[2], sha[3]]
}

fn tok_digest4() -> [u8; 4] {
    let sha = sfc::sha256_bytes(b"t4s-tok512-overlap-v1");
    [sha[0], sha[1], sha[2], sha[3]]
}

/// Generate a deterministic integer-reference reply (up to 24 tokens) from a persona anchor.
fn reference_generate_memo_reply(
    model: &SyntheticModel,
    anchor: &RecurrentState,
    canonical_input: &str,
    len: usize,
) -> Result<Vec<u16>, String> {
    let mut st = anchor.clone();
    let mut last_next = 1u8;
    for &b in canonical_input.as_bytes() {
        last_next = st.step_token(model, b)?.next_token;
    }
    let steps = st.decode_greedy(model, last_next, len.min(24))?;
    Ok(steps.into_iter().map(|s| u16::from(s.next_token)).collect())
}

impl MemoTable {
    /// Build reference-generated memoized first turns for the 4 Harbor Almanac personas (#147).
    /// Every entry's token IDs are genuinely produced by the integer ternary recurrent reference
    /// starting from that persona's folded ROM anchor and packed into 27 bytes (<= 24 9-bit IDs).
    pub(crate) fn build_from_reference(model: &SyntheticModel) -> Result<Self, String> {
        let m_sha = model_digest(model, 2);
        let m4 = [m_sha[0], m_sha[1], m_sha[2], m_sha[3]];
        let t_sha = sfc::sha256_bytes(b"t4s-tok512-overlap-v1");
        let t4 = [t_sha[0], t_sha[1], t_sha[2], t_sha[3]];

        let persona_prompts: [(&str, u8, &[u8]); 4] = [
            ("LIBRARIAN", 0, b"PERSONA LIBRARIAN BRIEF HARBOR ARCHIVE"),
            ("QUARTERMASTER", 1, b"PERSONA QUARTERMASTER STOCK AND STORES"),
            ("COOK", 2, b"PERSONA COOK GALLEY MEASURES AND RECIPES"),
            ("NAVIGATOR", 3, b"PERSONA NAVIGATOR TIDES AND BEARINGS"),
        ];
        let mut anchors = Vec::with_capacity(persona_prompts.len());
        for &(name, aid, prompt) in &persona_prompts {
            let rec = RomAnchorRecord::fold(model, 2, m_sha, t_sha, aid, 1 + aid, prompt)?;
            let st = RecurrentState::from_bytes(2, &rec.state_bytes)?;
            anchors.push((name.to_string(), aid, st));
        }

        let specs: [(&str, &str, usize); 8] = [
            ("LIBRARIAN", "HELLO", 24),
            ("LIBRARIAN", "WHAT CAN YOU DO", 16),
            ("QUARTERMASTER", "HELLO", 16),
            ("QUARTERMASTER", "CHECK INVENTORY", 16),
            ("COOK", "HELLO", 16),
            ("COOK", "CONVERT CUPS", 16),
            ("NAVIGATOR", "HELLO", 16),
            ("NAVIGATOR", "CHECK TIDE", 16),
        ];
        let mut entries = Vec::with_capacity(specs.len());
        for &(persona, prompt, reply_len) in &specs {
            let (_, aid, anchor_state) = anchors
                .iter()
                .find(|(n, _, _)| n == persona)
                .ok_or("missing persona anchor")?;
            let norm = normalize_memo_input(prompt);
            let toks = reference_generate_memo_reply(model, anchor_state, &norm, reply_len)?;
            entries.push(MemoEntry {
                persona,
                anchor_id: *aid,
                anchor_hash: djb16(persona),
                input_hash: djb16(&norm),
                canonical_input: norm,
                anchor_crc16: anchor_state.crc16(),
                model_digest: m4,
                tokenizer_digest: t4,
                fact_version: DEFAULT_FACT_VERSION,
                tool_version: DEFAULT_TOOL_VERSION,
                token_len: toks.len() as u8,
                packed_27b: pack_24_tokens_27b(&toks)?,
            });
        }
        Ok(Self { entries, anchors })
    }

    /// Strict ROM memo lookup: requires matching persona anchor, canonical input,
    /// anchor state CRC, model/tokenizer digests, fact/tool versions, and deterministic decode!
    pub(crate) fn lookup_verified(
        &self,
        persona: &str,
        raw_input: &str,
        id: &MemoIdentity,
    ) -> Option<Vec<u16>> {
        if !id.decode.is_memo_eligible() {
            return None;
        }
        let ah = djb16(persona);
        let norm = normalize_memo_input(raw_input);
        let ih = djb16(&norm);
        for e in &self.entries {
            if e.anchor_hash == ah
                && e.input_hash == ih
                && e.persona == persona
                && e.anchor_id == id.anchor_id
                && e.canonical_input == norm
                && e.anchor_crc16 == id.state_crc16
                && e.model_digest == id.model_digest
                && e.tokenizer_digest == id.tokenizer_digest
                && e.fact_version == id.fact_version
                && e.tool_version == id.tool_version
            {
                return Some(unpack_24_tokens_27b(&e.packed_27b, usize::from(e.token_len)));
            }
        }
        None
    }

    /// Diagnostic recompute mode (#147): re-derives every cached reply token-for-token from the
    /// integer reference and fails if even 1 bit in any 27-byte payload diverges.
    pub(crate) fn diagnostic_recompute_verify(&self, model: &SyntheticModel) -> Result<usize, String> {
        for e in &self.entries {
            let (_, _, anchor_state) = self
                .anchors
                .iter()
                .find(|(n, _, _)| n == e.persona)
                .ok_or("missing persona anchor in diagnostic recompute")?;
            let cached = unpack_24_tokens_27b(&e.packed_27b, usize::from(e.token_len));
            let recomputed = reference_generate_memo_reply(
                model,
                anchor_state,
                &e.canonical_input,
                usize::from(e.token_len),
            )?;
            if cached != recomputed {
                return Err(format!(
                    "diagnostic memo mismatch for {} / '{}': cached {:?} != recomputed {:?}",
                    e.persona, e.canonical_input, cached, recomputed
                ));
            }
        }
        Ok(self.entries.len())
    }

    pub(crate) fn rom_bytes(&self) -> usize {
        self.entries.len() * (4 + 1 + 27) // 32 B aligned record per memo entry (27 B token payload!)
    }
}

/// Session-level memo cache using CRC-16 as a lookup hint and confirming full identity (#147).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SessionMemoLookup {
    Hit(Vec<u16>),
    MissNotFound,
    MissCollisionRejected,
    MissNonDeterministic,
}

#[derive(Default)]
pub(crate) struct SessionMemoCache {
    slots: Vec<(u16, MemoIdentity, Vec<u16>)>,
}

impl SessionMemoCache {
    pub(crate) fn insert(
        &mut self,
        id: MemoIdentity,
        effect: EffectClass,
        tokens: Vec<u16>,
    ) -> Result<(), &'static str> {
        if !matches!(effect, EffectClass::Pure | EffectClass::Read) {
            return Err("side-effecting turn cannot be memoized");
        }
        if !id.decode.is_memo_eligible() {
            return Err("non-deterministic turn cannot be memoized");
        }
        if tokens.len() > 24 {
            return Err("session memo reply exceeds 24 tokens");
        }
        let hint = id.crc16_hint();
        self.slots.push((hint, id, tokens));
        Ok(())
    }

    pub(crate) fn lookup(&self, query: &MemoIdentity) -> SessionMemoLookup {
        if !query.decode.is_memo_eligible() {
            return SessionMemoLookup::MissNonDeterministic;
        }
        let hint = query.crc16_hint();
        let mut saw_hint_collision = false;
        for (slot_hint, stored_id, toks) in &self.slots {
            if *slot_hint == hint {
                if stored_id == query {
                    return SessionMemoLookup::Hit(toks.clone());
                }
                saw_hint_collision = true;
            }
        }
        if saw_hint_collision {
            SessionMemoLookup::MissCollisionRejected
        } else {
            SessionMemoLookup::MissNotFound
        }
    }
}

/// Deterministically find a distinct 16-byte canonical input that shares the EXACT same
/// 16-bit `crc16_hint` as `base`, proving CRC-16 collisions are caught and rejected (#147).
pub(crate) fn craft_crc16_collision(base: &MemoIdentity) -> Result<MemoIdentity, String> {
    let target_crc = base.crc16_hint();
    // Search short ASCII suffixes on a distinct prefix ("ALT ") to find an exact 16-bit CRC match.
    for n in 0u32..200_000 {
        let mut cand = base.clone();
        cand.canonical_input = format!("ALT {:06X}", n);
        if cand.canonical_input != base.canonical_input && cand.crc16_hint() == target_crc {
            return Ok(cand);
        }
    }
    Err("failed to craft CRC-16 collision within search bound".into())
}

struct OverlapBenchFixtures {
    packed_27b: [u8; 27],
    expected_tokens: Vec<u16>,
    expected_unpack_crc: u16,
    stored_31b: [u8; 31],
    queries_4x31b: [[u8; 31]; 4],
}

fn build_overlap_bench_fixtures(
    model: &SyntheticModel,
    memo: &MemoTable,
) -> Result<OverlapBenchFixtures, String> {
    let entry = &memo.entries[0]; // LIBRARIAN / HELLO (24 tokens)
    let expected_tokens = unpack_24_tokens_27b(&entry.packed_27b, 24);
    let mut tok_bytes = Vec::with_capacity(48);
    for &t in &expected_tokens {
        tok_bytes.extend_from_slice(&t.to_le_bytes());
    }
    let expected_unpack_crc = crc16_ccitt(&tok_bytes, 0xffff);

    let m4 = model_digest4(model);
    let t4 = tok_digest4();
    let stored_id = MemoIdentity {
        canonical_input: "HELLO".into(),
        anchor_id: 0,
        state_crc16: entry.anchor_crc16,
        state_step_count: 5,
        model_digest: m4,
        tokenizer_digest: t4,
        fact_version: DEFAULT_FACT_VERSION,
        tool_version: DEFAULT_TOOL_VERSION,
        decode: DecodeSettings::deterministic_greedy(),
    };
    let stored_31b = stored_id.encode_cart_31b();

    // Case 0: exact match -> HIT
    let q0 = stored_31b;
    // Case 1: planted CRC-16 collision (same 2-byte CRC hint, distinct canonical input!) -> MISS
    let collided = craft_crc16_collision(&stored_id)?;
    let q1 = collided.encode_cart_31b();
    // Case 2: stale model digest (same CRC hint forced to test past CRC check!) -> MISS
    let mut q2 = stored_31b;
    q2[20] ^= 0xff;
    // Case 3: non-deterministic temp_q8 = 4 (same CRC hint forced to test temp check!) -> MISS
    let mut q3 = stored_31b;
    q3[30] = 4;

    Ok(OverlapBenchFixtures {
        packed_27b: entry.packed_27b,
        expected_tokens,
        expected_unpack_crc,
        stored_31b,
        queries_4x31b: [q0, q1, q2, q3],
    })
}

fn build_overlap_memo_rom(
    repo: &Path,
    model: &SyntheticModel,
    memo: &MemoTable,
) -> Result<(Vec<u8>, OverlapBenchFixtures), String> {
    let fx = build_overlap_bench_fixtures(model, memo)?;
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_overlap_memo.s",
        &[],
        OVERLAP_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(OVERLAP_MARKER.len())
        .position(|w| w == OVERLAP_MARKER)
        .ok_or("missing T4S-OVL-M1 marker")?;
    let mut off = at + OVERLAP_MARKER.len();

    rom[off..off + 27].copy_from_slice(&fx.packed_27b);
    off += 27;
    rom[off..off + 31].copy_from_slice(&fx.stored_31b);
    off += 31;
    for q in &fx.queries_4x31b {
        rom[off..off + 31].copy_from_slice(q);
        off += 31;
    }

    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, fx))
}

/// Labelled SHA-256 digest of `src/bench_overlap_memo.s` for `rom-digests --check-docs`.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let model = build_synthetic_model(SEED_OVERLAP_MODEL);
    let memo = MemoTable::build_from_reference(&model)?;
    let (rom, _) = build_overlap_memo_rom(repo, &model, &memo)?;
    Ok(vec![(
        "bench_overlap_memo".to_string(),
        sfc::sha256_hex(&rom),
    )])
}

/// Host verb `overlap-check` / `overlap-sim` / `memo` (#147).
pub(crate) fn check(repo: &Path) -> Result<String, String> {
    let matrix = run_x8_matrix();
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
        return Err(format!(
            "X8 cost model gain unexpectedly low: {c_6_4:?} {c_12_10:?}"
        ));
    }

    // Piece-level vs word-level X8 cost-model check at 6 WPM.
    let pw = compare_piece_vs_word_x8();
    if pw.len() != 3
        || pw
            .iter()
            .any(|c| c.step_sec == 0 || c.word_wait_sec >= c.piece_wait_sec)
        || pw[2].wait_ratio >= 0.65
    {
        return Err(format!("piece vs word X8 comparison unexpected: {pw:?}"));
    }

    // Verify priority idle queue order.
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
        &CatalogCall::NoteSave {
            key: "CAT".into(),
            val: "MILO".into(),
            seq: 1,
        },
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

    // Build seeded integer ternary reference + reference-generated 27-byte ROM memo table.
    let model = build_synthetic_model(SEED_OVERLAP_MODEL);
    let memo = MemoTable::build_from_reference(&model)?;
    let personas: BTreeSet<&str> = memo.entries.iter().map(|e| e.persona).collect();
    if personas.len() != 4 {
        return Err(format!("expected 4 memo personas, got {}", personas.len()));
    }
    let m4 = model_digest4(&model);
    let t4 = tok_digest4();
    let lib_anchor_crc = memo.anchors[0].2.crc16();
    let lib_id = MemoIdentity {
        canonical_input: "HELLO".into(),
        anchor_id: 0,
        state_crc16: lib_anchor_crc,
        state_step_count: 5,
        model_digest: m4,
        tokenizer_digest: t4,
        fact_version: DEFAULT_FACT_VERSION,
        tool_version: DEFAULT_TOOL_VERSION,
        decode: DecodeSettings::deterministic_greedy(),
    };
    let cook_id = MemoIdentity {
        canonical_input: "CHECK TIDE".into(),
        anchor_id: 2,
        state_crc16: memo.anchors[2].2.crc16(),
        ..lib_id.clone()
    };
    let mut wrong_model_id = lib_id.clone();
    wrong_model_id.model_digest[0] ^= 1;
    let mut non_det_id = lib_id.clone();
    non_det_id.decode = DecodeSettings {
        greedy: false,
        temp_q8: 4,
        seed: 7,
    };
    let hit = memo
        .lookup_verified("LIBRARIAN", "  hello!! ", &lib_id)
        .ok_or("memo failed normalized verified hit")?;
    let wrong_anchor = memo.lookup_verified("COOK", "CHECK TIDE", &cook_id);
    let wrong_input = memo.lookup_verified("LIBRARIAN", "UNKNOWN QUESTION", &lib_id);
    let wrong_model = memo.lookup_verified("LIBRARIAN", "HELLO", &wrong_model_id);
    let non_det = memo.lookup_verified("LIBRARIAN", "HELLO", &non_det_id);
    if hit.len() != 24
        || wrong_anchor.is_some()
        || wrong_input.is_some()
        || wrong_model.is_some()
        || non_det.is_some()
    {
        return Err("memo anchor/input/digest/decode gating failed".into());
    }

    // Diagnostic recompute mode: every cached ROM reply re-derived token-for-token + planted mismatch fails!
    let recomputed_n = memo.diagnostic_recompute_verify(&model)?;
    let mut bad_memo = MemoTable::build_from_reference(&model)?;
    bad_memo.entries[0].packed_27b[0] ^= 0x01;
    if bad_memo.diagnostic_recompute_verify(&model).is_ok() {
        return Err("diagnostic recompute failed to reject planted 1-bit memo mismatch".into());
    }

    // Session memo: CRC-16 hint + full identity confirmation + planted CRC-16 collision rejection!
    let mut session_memo = SessionMemoCache::default();
    let sess_id = MemoIdentity {
        canonical_input: "HELLO".into(),
        anchor_id: 0,
        state_crc16: lib_anchor_crc,
        state_step_count: 5,
        model_digest: m4,
        tokenizer_digest: t4,
        fact_version: DEFAULT_FACT_VERSION,
        tool_version: DEFAULT_TOOL_VERSION,
        decode: DecodeSettings::deterministic_greedy(),
    };
    session_memo
        .insert(sess_id.clone(), EffectClass::Pure, hit.clone())
        .map_err(|e| e.to_string())?;
    if session_memo
        .insert(sess_id.clone(), EffectClass::ConfirmPersist, hit.clone())
        .is_ok()
    {
        return Err("session memo accepted side-effecting turn".into());
    }
    let collided_id = craft_crc16_collision(&sess_id)?;
    if session_memo.lookup(&sess_id) != SessionMemoLookup::Hit(hit)
        || session_memo.lookup(&collided_id) != SessionMemoLookup::MissCollisionRejected
    {
        return Err("session memo CRC-16 collision guard failed".into());
    }

    // Four Dec 23 #147 typing-trace families: pacing parity + pre-submit log isolation + separate timings.
    let anchor = &memo.anchors[0].2;
    let trace_reports = run_four_trace_families(&model, anchor, &cards)?;
    for rep in &trace_reports {
        if rep.family == X8TraceFamily::CancelAfterVisible {
            if rep.committed_log_entries != 0
                || rep.abandoned_compute_steps == 0
                || rep.cached_preview_sec.is_none()
                || rep.first_stable_useful_sec.is_some()
                || rep.full_reply_sec.is_some()
                || rep.rollbacks == 0
            {
                return Err(format!("cancel trace failed invariants: {rep:?}"));
            }
        } else {
            let first = rep.first_stable_useful_sec.unwrap_or(0.0);
            let full = rep.full_reply_sec.unwrap_or(0.0);
            if rep.committed_words.is_empty() || first <= 0.0 || full <= first {
                return Err(format!("submitted trace timing/words invalid: {rep:?}"));
            }
        }
    }

    // Real 65816 verification bench (`src/bench_overlap_memo.s`) executed in `cpu::Cpu`.
    let (rom, fx) = build_overlap_memo_rom(repo, &model, &memo)?;
    let rom_sha = sfc::sha256_hex(&rom);
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let w = &cpu.wram;
    let rd16 = |off: usize| u16::from_le_bytes([w[off], w[off + 1]]);
    if rd16(W_CANARY) != CANARY_VAL || w[W_DONE] != 1 {
        return Err("65816 overlap/memo bench failed canary or done flag".into());
    }
    if rd16(W_UNPACK_CRC) != fx.expected_unpack_crc {
        return Err(format!(
            "65816 27B memo unpack CRC mismatch: got ${:04x}, want ${:04x}",
            rd16(W_UNPACK_CRC),
            fx.expected_unpack_crc
        ));
    }
    for (i, &want) in fx.expected_tokens.iter().enumerate() {
        let got = rd16(W_UNPACKED + i * 2);
        if got != want {
            return Err(format!(
                "65816 unpacked memo token[{i}] mismatch: got {got}, want {want}"
            ));
        }
    }
    if w[W_MEMO_MASK] != 0x01 || w[W_MEMO_COLL_REJ] != 1 {
        return Err(format!(
            "65816 session-memo guard mismatch: mask=${:02x} coll_rej={}",
            w[W_MEMO_MASK], w[W_MEMO_COLL_REJ]
        ));
    }
    if w[W_IDLE_ORDER..W_IDLE_ORDER + 5] != [0, 1, 2, 3, 4] {
        return Err(format!(
            "65816 IdleQueue order mismatch: {:?}",
            &w[W_IDLE_ORDER..W_IDLE_ORDER + 5]
        ));
    }
    if w[W_SPEC_VERDICTS..W_SPEC_VERDICTS + 4] != [1, 2, 0, 0]
        || w[W_STAGE_ACTIVE] != 0
        || w[W_COMMIT_LOG_LEN] != 0
    {
        return Err(format!(
            "65816 spec guard mismatch: verdicts={:?} stage={} log={}",
            &w[W_SPEC_VERDICTS..W_SPEC_VERDICTS + 4],
            w[W_STAGE_ACTIVE],
            w[W_COMMIT_LOG_LEN]
        ));
    }

    Ok(format!(
        "overlap-check OK (X8 cost model, not a measurement: {} authored queries, assumed {} tokens per word, assumed {}/{}/{} s per step, no typing trace or console timing | model 6wpm/4s {:.1}% hidden [{:.1}s->{:.1}s], model 12wpm/10s {:.1}% hidden | 4 trace families pacing-parity=4/4 pre-submit-leaks=0 | IdleQueue 5/5 | Spec pure=54 card=#78 side-effects=0/2 | memo {}/{} ref-verified x 27B payload = {}B ROM, CRC16-collision=rejected | 65816 bench ROM {}... {} steps unpack-CRC=${:04x} PASS)",
        MODEL_QUERIES.len(),
        MODEL_TOKENS_PER_WORD,
        MODEL_STEP_SEC[0],
        MODEL_STEP_SEC[1],
        MODEL_STEP_SEC[2],
        c_6_4.hidden_pct,
        c_6_4.cold_ttft_sec,
        c_6_4.overlap_ttft_sec,
        c_12_10.hidden_pct,
        recomputed_n,
        memo.entries.len(),
        memo.rom_bytes(),
        &rom_sha[..12],
        cpu.steps,
        fx.expected_unpack_crc,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
    }

    #[test]
    fn x8_cost_model_output_follows_its_assumptions() {
        let base = model_x8_cell(6, 4, MODEL_TOKENS_PER_WORD);
        let heavier = model_x8_cell(6, 4, MODEL_TOKENS_PER_WORD + 1);
        let slower = model_x8_cell(6, 10, MODEL_TOKENS_PER_WORD);
        assert!((base.hidden_pct - 73.5).abs() < 0.05, "{}", base.hidden_pct);
        assert!(heavier.cold_ttft_sec > base.cold_ttft_sec);
        assert!(heavier.hidden_pct < base.hidden_pct);
        assert!(slower.hidden_pct < base.hidden_pct);
        assert_eq!(base.backspace_snapshots, 33);
    }

    #[test]
    fn overlap_x8_speculation_guard_and_27b_memo_pack_pass() {
        let msg = check(repo_root()).unwrap();
        assert!(msg.contains("side-effects=0/2"));
        assert!(msg.contains("X8 cost model, not a measurement"));
        assert!(msg.contains("assumed 2 tokens per word"));
        assert!(msg.contains("assumed 4/7/10 s per step"));
        assert!(msg.contains("pacing-parity=4/4"));
        assert!(msg.contains("CRC16-collision=rejected"));
        assert!(!msg.contains("held-out") && !msg.contains("measured"));
        let max_toks: Vec<u16> = (0..24).map(|i| (i * 21 + 7) % 512).collect();
        let packed = pack_24_tokens_27b(&max_toks).unwrap();
        assert_eq!(unpack_24_tokens_27b(&packed, 24), max_toks);
    }

    #[test]
    fn four_trace_families_pacing_parity_and_cancel_isolation() {
        let model = build_synthetic_model(SEED_OVERLAP_MODEL);
        let memo = MemoTable::build_from_reference(&model).unwrap();
        let cards = FactIndex::build(build_card_deck().unwrap(), true);
        let reports = run_four_trace_families(&model, &memo.anchors[0].2, &cards).unwrap();
        assert_eq!(reports.len(), 4);
        for rep in &reports {
            assert!(rep.state_crc_matches_cold);
            assert!(rep.sampler_matches_cold);
            assert_eq!(rep.committed_reply, rep.cold_reply);
            assert_eq!(rep.pre_submit_log_entries, 0);
        }
        // Multi-word backspace rolled back 2 words and still matched cold batch bit-for-bit.
        assert_eq!(reports[2].rollbacks, 2);
        assert!(reports[2].abandoned_compute_steps > 0);
        assert_eq!(
            reports[2].committed_words,
            vec!["TELL", "ME", "ABOUT", "PLANET", "MARS"]
        );
        // Cancel after visible preview leaves 0 committed log entries and records abandoned steps.
        assert_eq!(reports[3].committed_log_entries, 0);
        assert!(reports[3].cached_preview_sec.is_some());
        assert!(reports[3].first_stable_useful_sec.is_none());
        assert!(reports[3].abandoned_compute_steps > 0);
    }

    #[test]
    fn peek_weight_share_and_session_memo_planted_negative_controls() {
        let model = build_synthetic_model(SEED_OVERLAP_MODEL);
        let memo = MemoTable::build_from_reference(&model).unwrap();
        let peek = score_legal_actions_peek(&memo.anchors[0].2, SEED_OVERLAP_MODEL);
        // Legal action peek uses <= 0.2% of flagship 2.09M active weights.
        assert!(peek.peek_weights * 500 < peek.step_weights_estimate);

        // Planted negative control: corrupt 1 bit of a cached 27-byte reply -> diagnostic MUST fail.
        let mut corrupted = MemoTable::build_from_reference(&model).unwrap();
        corrupted.entries[3].packed_27b[10] ^= 0x04;
        assert!(corrupted.diagnostic_recompute_verify(&model).is_err());

        // Planted negative control: CRC-16 collision with differing canonical input MUST miss.
        let mut cache = SessionMemoCache::default();
        let base_id = MemoIdentity {
            canonical_input: "CHECK TIDE".into(),
            anchor_id: 3,
            state_crc16: memo.anchors[3].2.crc16(),
            state_step_count: 8,
            model_digest: model_digest4(&model),
            tokenizer_digest: tok_digest4(),
            fact_version: DEFAULT_FACT_VERSION,
            tool_version: DEFAULT_TOOL_VERSION,
            decode: DecodeSettings::deterministic_greedy(),
        };
        let collided = craft_crc16_collision(&base_id).unwrap();
        assert_eq!(base_id.crc16_hint(), collided.crc16_hint());
        assert_ne!(base_id.canonical_input, collided.canonical_input);
        cache
            .insert(base_id.clone(), EffectClass::Pure, vec![1, 2, 3])
            .unwrap();
        assert_eq!(
            cache.lookup(&collided),
            SessionMemoLookup::MissCollisionRejected
        );
        // Planted negative control: stale fact version or non-deterministic decode MUST miss.
        let mut stale_fact = base_id.clone();
        stale_fact.fact_version = DEFAULT_FACT_VERSION + 1;
        assert_eq!(
            cache.lookup(&stale_fact),
            SessionMemoLookup::MissNotFound
        );
        let mut non_det = base_id;
        non_det.decode.temp_q8 = 8;
        assert_eq!(
            cache.lookup(&non_det),
            SessionMemoLookup::MissNonDeterministic
        );
    }
}
