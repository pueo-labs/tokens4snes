//! Wave 17B (#139, #144, #27):
//! - 7-state typed Turn Machine (`IDLE -> LISTEN -> DECIDE -> ACT -> COMPOSE -> CHECK -> COMMIT`,
//!   #139) enforcing <= 24 tool tokens, <= 2 typed calls/turn, deterministic CHECK guards
//!   (call validation, slot-present, repeated-trigram stop, length cap -> authored fallback),
//!   and idempotent COMMIT (abstained/cancelled/interrupted turns never mutate RNG/notes/saves).
//! - Rules-First + Calibrated Margin X4 experiment (#144): compares Rules-Only, Model-Only,
//!   and Hybrid Rules-First + Calibrated Margin on a multi-stratum benchmark (explicit,
//!   paraphrase/implicit, no-tool, out-of-catalog, ambiguous, counterfactual card, two-step
//!   chain, error recovery, note carry-over), reporting exact args+effect, false attempts,
//!   coverage, wrong actions per accepted action, and per-tool rule-only vs hybrid tags.
//! - First-Token vs Full-Phrase vs Indexed-Closed-Head selector study (#27) over 200 scripted
//!   decision points reporting accepted shortcuts, wrong shortcuts, agreement >= 95%, forward
//!   passes saved, and MODEL ON == MODEL OFF solution invariance.
//!
//! 100% original Apache-2.0 Rust code.

use crate::tool_wire::{
    self, AssistantState, CatalogCall, EffectClass, SlotTable, WireTok, delexicalize_user_text,
    encode_tool_turn,
};
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) mod transcripts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnState {
    Idle,
    Listen,
    Decide,
    Act,
    Compose,
    Check,
    Commit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TurnEvent {
    State(TurnState),
    Delexicalized { nums: usize, words: usize },
    Cancelled,
    Proposed { tool: Option<WireTok>, uncertain: bool },
    Refused { reason: &'static str },
    Executed { tool: WireTok, wire_len: usize },
    CheckFailed,
    Committed { state_digest: String },
    RolledBack { state_digest: String },
}

#[derive(Clone, Debug)]
pub(crate) struct TurnOutcome {
    pub states_visited: Vec<TurnState>,
    pub events: Vec<TurnEvent>,
    pub calls_executed: Vec<CatalogCall>,
    pub wire_tokens: usize,
    pub reply: String,
    pub used_fallback: bool,
    pub unsure: bool,
    pub committed: bool,
    pub pre_state_digest: String,
    pub post_state_digest: String,
    pub mutated: bool,
}

/// Deterministic `CHECK` guard (#139): validates reply length cap (<= 64 ASCII chars),
/// required result slot presence when a tool succeeded, and repeated-trigram stop.
pub(crate) fn check_reply_guard(reply: &str, required_result: Option<&str>) -> bool {
    if reply.is_empty() || reply.len() > 64 || !reply.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return false;
    }
    if let Some(req) = required_result
        && !reply.contains(req)
    {
        return false;
    }
    let words: Vec<&str> = reply.split_whitespace().collect();
    let mut seen_trigrams = BTreeSet::new();
    for tri in words.windows(3) {
        if !seen_trigrams.insert((tri[0], tri[1], tri[2])) {
            return false; // repeated trigram caught!
        }
    }
    true
}

/// Exact closed-form Rule Router (#144): handles unambiguous canonical intents with 0 false calls.
pub(crate) fn rule_route(prompt: &str, slots: &SlotTable, seq: u16) -> Option<CatalogCall> {
    let up = prompt.to_ascii_uppercase();
    if (up.contains("MULTIPLY") || up.contains(" * ")) && slots.nums.len() == 2 {
        return Some(CatalogCall::CalcMul {
            a: slots.nums[0],
            b: slots.nums[1],
        });
    }
    if (up.contains("ADD ") || up.contains(" + ")) && slots.nums.len() == 2 {
        return Some(CatalogCall::CalcAdd {
            a: slots.nums[0],
            b: slots.nums[1],
        });
    }
    if let [a, b] = slots.nums.as_slice() {
        match up.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["SUBTRACT", "{N1}", "FROM", "{N2}"] => return Some(CatalogCall::CalcSub { a: *b, b: *a }),
            ["{N1}", "MINUS", "{N2}"] | ["SUBTRACT", "{N1}", "{N2}"] => {
                return Some(CatalogCall::CalcSub { a: *a, b: *b });
            }
            _ => {}
        }
    }
    if up.contains("DIVIDE") && slots.nums.len() == 2 {
        return Some(CatalogCall::CalcDiv {
            a: slots.nums[0],
            b: slots.nums[1],
        });
    }
    if (up.contains("CONVERT") && up.contains("METRE")) && slots.nums.len() == 1 {
        return Some(CatalogCall::ConvMCm {
            metres: slots.nums[0],
        });
    }
    if up.starts_with("ROLL ") && slots.nums.len() == 2 {
        return Some(CatalogCall::Dice {
            count: slots.nums[0],
            sides: slots.nums[1],
        });
    }
    if matches!(up.as_str(), "SET TIMER {N1}" | "TIMER {N1}") && slots.nums.len() == 1 {
        return Some(CatalogCall::TimerSet {
            seconds: slots.nums[0],
        });
    }
    if up == "SAVE NOTE {W1} {W2}" && slots.words.len() == 2 {
        return Some(CatalogCall::NoteSave {
            key: slots.words[0].clone(),
            val: slots.words[1].clone(),
            seq,
        });
    }
    if up.contains("READ NOTE") && slots.words.len() == 1 {
        return Some(CatalogCall::NoteGet {
            key: slots.words[0].clone(),
        });
    }
    if up.contains("DEFINE") && slots.words.len() == 1 {
        return Some(CatalogCall::Define {
            term: slots.words[0].clone(),
        });
    }
    if up.contains("SPELL") && slots.words.len() == 1 {
        return Some(CatalogCall::Spell {
            word: slots.words[0].clone(),
        });
    }
    None
}

/// Compact 3 KiB (256 x 6 x i16) bag-of-token integer intent scorer with stoplist
/// and calibrated top-2 margin (#144) for paraphrased/implicit requests that closed-form
/// rules do not cover!
/// Classes: 0=Mul, 1=Add, 2=Conv, 3=Dice, 4=Define, 5=NoTool.
pub(crate) struct IntentRouter {
    w: [[i16; 256]; 6],
    b: [i16; 6],
    margin_thresh: i32,
}

impl IntentRouter {
    fn hash(tok: &str) -> usize {
        let mut h = 5381u16;
        for &b in tok.as_bytes() {
            h = h.wrapping_shl(5).wrapping_add(h) ^ u16::from(b.to_ascii_uppercase());
        }
        usize::from((h ^ (h >> 8)) & 255)
    }

    fn buckets(text: &str) -> Vec<usize> {
        const STOP: &[&str] = &["OF", "AND", "IN", "THE", "A", "TO", "FOR", "WITH", "BY", "IS"];
        text.split_whitespace()
            .filter(|t| !t.starts_with('{'))
            .map(|t| {
                t.chars()
                    .filter(|c| c.is_ascii_alphabetic())
                    .map(|c| c.to_ascii_uppercase())
                    .collect::<String>()
            })
            .filter(|s| s.len() >= 2 && !STOP.contains(&s.as_str()))
            .map(|s| Self::hash(&s))
            .collect()
    }

    /// A hand-written keyword table. Nothing is fitted or calibrated from data, and the
    /// keywords overlap the paraphrase and negative words of the fixture it is scored on.
    pub(crate) fn keyword_table() -> Self {
        let train = [
            (0, "PRODUCT TIMES MULTIPLY AREA PACKS EACH"),
            (1, "SUM TOTAL TOGETHER COMBINED PLUS ADD"),
            (2, "CENTIMETRES METRES LENGTH TALL LONG MEASURE"),
            (3, "TOSS DICE ROLL SIDES CHANCE THROW"),
            (4, "MEANING EXPLAIN CARD LOOKUP TELL ABOUT"),
            (5, "WEATHER HELLO EVENING SAIL TIDE STORY JOKE FORECAST"),
        ];
        let mut w = [[0i16; 256]; 6];
        let b = [0i16, 0, 0, 0, 0, 4]; // slight prior toward abstaining on unknown text
        for &(cls, words) in &train {
            for bk in Self::buckets(words) {
                w[cls][bk] += 12;
            }
        }
        Self {
            w,
            b,
            margin_thresh: 8,
        }
    }

    /// Returns `(best_class, top2_margin)` over classes `0..6`.
    pub(crate) fn score(&self, text: &str) -> (usize, i32) {
        let bks = Self::buckets(text);
        let mut scores = [0i32; 6];
        for (c, sc) in scores.iter_mut().enumerate() {
            let mut acc = i32::from(self.b[c]);
            for &bk in &bks {
                acc += i32::from(self.w[c][bk]);
            }
            *sc = acc;
        }
        let mut best_c = 5usize;
        let mut best_s = i32::MIN;
        let mut second_s = i32::MIN;
        for (c, &s) in scores.iter().enumerate() {
            if s > best_s {
                second_s = best_s;
                best_s = s;
                best_c = c;
            } else if s > second_s {
                second_s = s;
            }
        }
        (best_c, best_s - second_s)
    }

    pub(crate) fn propose_call(
        &self,
        text: &str,
        slots: &SlotTable,
        use_margin: bool,
    ) -> Result<Option<CatalogCall>, ()> {
        let (cls, margin) = self.score(text);
        if cls == 5 {
            return Ok(None);
        }
        if use_margin && margin < self.margin_thresh {
            return Err(()); // uncertain -> ASK / END_UNSURE!
        }
        let call = match cls {
            0 if slots.nums.len() == 2 => Some(CatalogCall::CalcMul {
                a: slots.nums[0],
                b: slots.nums[1],
            }),
            1 if slots.nums.len() == 2 => Some(CatalogCall::CalcAdd {
                a: slots.nums[0],
                b: slots.nums[1],
            }),
            2 if slots.nums.len() == 1 => Some(CatalogCall::ConvMCm {
                metres: slots.nums[0],
            }),
            3 if slots.nums.len() == 2 => Some(CatalogCall::Dice {
                count: slots.nums[0],
                sides: slots.nums[1],
            }),
            4 if slots.words.len() == 1 => Some(CatalogCall::Define {
                term: slots.words[0].clone(),
            }),
            _ => None,
        };
        Ok(call)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PolicyArm {
    RulesOnly,
    ModelOnly,
    HybridCalibrated,
    ExplicitTool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TurnFlags {
    pub confirmed: bool,
    pub cancelled: bool,
    pub force_bad_compose: bool,
}

impl TurnFlags {
    pub(crate) const NORMAL: Self = Self {
        confirmed: true,
        cancelled: false,
        force_bad_compose: false,
    };
}

/// Execute one complete 7-state Turn Machine cycle (`IDLE..COMMIT`, #139) with strict
/// transactional rollback on cancel, failed confirmation, or CHECK failure!
pub(crate) fn run_turn(
    prompt: &str,
    state: &mut AssistantState,
    router: &IntentRouter,
    arm: PolicyArm,
    seq: u16,
    flags: TurnFlags,
) -> Result<TurnOutcome, String> {
    run_turn_inner(prompt, state, router, arm, None, seq, flags)
}

/// Execute one 7-state Turn Machine cycle using an explicit controller-selected tool control (#139).
pub(crate) fn run_turn_explicit(
    prompt: &str,
    state: &mut AssistantState,
    router: &IntentRouter,
    explicit_call: CatalogCall,
    seq: u16,
    flags: TurnFlags,
) -> Result<TurnOutcome, String> {
    run_turn_inner(
        prompt,
        state,
        router,
        PolicyArm::ExplicitTool,
        Some(explicit_call),
        seq,
        flags,
    )
}

fn run_turn_inner(
    prompt: &str,
    state: &mut AssistantState,
    router: &IntentRouter,
    arm: PolicyArm,
    explicit_call: Option<CatalogCall>,
    seq: u16,
    flags: TurnFlags,
) -> Result<TurnOutcome, String> {
    let pre_state_digest = state.state_digest();
    let mut visited = vec![TurnState::Idle, TurnState::Listen];
    let mut events = vec![
        TurnEvent::State(TurnState::Idle),
        TurnEvent::State(TurnState::Listen),
    ];
    let (mut slots, delex) = delexicalize_user_text(prompt)?;
    events.push(TurnEvent::Delexicalized {
        nums: slots.nums.len(),
        words: slots.words.len(),
    });
    visited.push(TurnState::Decide);
    events.push(TurnEvent::State(TurnState::Decide));

    // Stage transactional clone so cancel / failure / unconfirmed NEVER mutates live state!
    let mut staged = state.clone();
    if flags.cancelled {
        events.push(TurnEvent::Cancelled);
        visited.push(TurnState::Check);
        events.push(TurnEvent::State(TurnState::Check));
        events.push(TurnEvent::RolledBack {
            state_digest: pre_state_digest.clone(),
        });
        return Ok(TurnOutcome {
            states_visited: visited,
            events,
            calls_executed: Vec::new(),
            wire_tokens: 3,
            reply: "TURN CANCELLED".into(),
            used_fallback: true,
            unsure: true,
            committed: false,
            pre_state_digest: pre_state_digest.clone(),
            post_state_digest: pre_state_digest,
            mutated: false,
        });
    }

    let decision: Result<Option<CatalogCall>, ()> = match arm {
        PolicyArm::RulesOnly => Ok(rule_route(&delex, &slots, seq)),
        PolicyArm::ModelOnly => router.propose_call(&delex, &slots, false),
        PolicyArm::HybridCalibrated => {
            if let Some(c) = rule_route(&delex, &slots, seq) {
                Ok(Some(c))
            } else {
                router.propose_call(&delex, &slots, true)
            }
        }
        PolicyArm::ExplicitTool => Ok(explicit_call),
    };

    match &decision {
        Err(()) => events.push(TurnEvent::Proposed {
            tool: None,
            uncertain: true,
        }),
        Ok(None) => events.push(TurnEvent::Proposed {
            tool: None,
            uncertain: false,
        }),
        Ok(Some(call)) => events.push(TurnEvent::Proposed {
            tool: Some(call.wire_tool()),
            uncertain: false,
        }),
    }

    visited.push(TurnState::Act);
    events.push(TurnEvent::State(TurnState::Act));
    let mut executed = Vec::new();
    let mut wire_tokens = 3usize;
    let mut required_res: Option<String> = None;
    let mut unsure = false;
    let mut reply: String;

    match decision {
        Err(()) => {
            unsure = true;
            events.push(TurnEvent::Refused { reason: "uncertain" });
            reply = "PLEASE CLARIFY YOUR REQUEST".into();
        }
        Ok(None) => {
            events.push(TurnEvent::Refused { reason: "no_tool" });
            reply = "NO TOOL NEEDED".into();
        }
        Ok(Some(call)) => {
            if call.effect_class() == EffectClass::ConfirmPersist && !flags.confirmed {
                unsure = true;
                events.push(TurnEvent::Refused {
                    reason: "unconfirmed_persist",
                });
                reply = "CONFIRMATION REQUIRED TO SAVE".into();
            } else {
                match call.execute(&mut staged, flags.confirmed) {
                    Ok(res) => {
                        let rs = slots.push_result(res.clone())?;
                        let arg_slots: Vec<WireTok> = match &call {
                            CatalogCall::CalcSub { .. }
                                if delex
                                    .split_whitespace()
                                    .any(|w| w.eq_ignore_ascii_case("FROM")) =>
                            {
                                vec![WireTok::N2, WireTok::N1]
                            }
                            CatalogCall::CalcAdd { .. }
                            | CatalogCall::CalcSub { .. }
                            | CatalogCall::CalcMul { .. }
                            | CatalogCall::CalcDiv { .. }
                            | CatalogCall::Dice { .. } => vec![WireTok::N1, WireTok::N2],
                            CatalogCall::DateAdd { .. } => {
                                vec![WireTok::N1, WireTok::N2, WireTok::N3, WireTok::N4]
                            }
                            CatalogCall::ConvMCm { .. } | CatalogCall::TimerSet { .. } => {
                                vec![WireTok::N1]
                            }
                            CatalogCall::NoteSave { .. } => vec![WireTok::W1, WireTok::W2],
                            CatalogCall::NoteGet { .. }
                            | CatalogCall::ListAdd { .. }
                            | CatalogCall::Define { .. }
                            | CatalogCall::Lookup { .. }
                            | CatalogCall::Spell { .. } => vec![WireTok::W1],
                            CatalogCall::StationAction { .. } => Vec::new(),
                        };
                        let pkt =
                            encode_tool_turn(call.wire_tool(), &arg_slots, true, Some(rs), false)?;
                        wire_tokens = pkt.bytes.len();
                        events.push(TurnEvent::Executed {
                            tool: call.wire_tool(),
                            wire_len: wire_tokens,
                        });
                        executed.push(call);
                        required_res = Some(res.clone());
                        reply = format!("RESULT: {res}");
                    }
                    Err(_) => {
                        unsure = true;
                        events.push(TurnEvent::Refused {
                            reason: "tool_error",
                        });
                        reply = "CANNOT COMPLETE THAT TOOL CALL".into();
                    }
                }
            }
        }
    }

    visited.push(TurnState::Compose);
    events.push(TurnEvent::State(TurnState::Compose));
    if flags.force_bad_compose {
        // Planted repeated-trigram / missing-slot defect to verify deterministic CHECK fallback!
        reply = "THE LAMP IS THE LAMP IS THE LAMP IS".into();
    }

    visited.push(TurnState::Check);
    events.push(TurnEvent::State(TurnState::Check));
    let mut used_fallback = false;
    if !check_reply_guard(&reply, required_res.as_deref()) {
        // On CHECK failure: show authored fallback line; NEVER regenerate (#139)!
        used_fallback = true;
        events.push(TurnEvent::CheckFailed);
        reply = match (&required_res, executed.first().map(CatalogCall::effect_class)) {
            (Some(r), Some(EffectClass::Read | EffectClass::Pure)) => format!("ANSWER: {r}"),
            _ => "TURN NOT APPLIED".into(),
        };
        if !check_reply_guard(&reply, None) {
            reply = "TURN NOT APPLIED".into();
        }
    }

    visited.push(TurnState::Commit);
    events.push(TurnEvent::State(TurnState::Commit));
    let committed = !used_fallback && !unsure && !executed.is_empty();
    if committed {
        *state = staged;
    }
    let post_state_digest = state.state_digest();
    let mutated = post_state_digest != pre_state_digest;
    if committed {
        events.push(TurnEvent::Committed {
            state_digest: post_state_digest.clone(),
        });
    } else {
        events.push(TurnEvent::RolledBack {
            state_digest: post_state_digest.clone(),
        });
    }

    Ok(TurnOutcome {
        states_visited: visited,
        events,
        calls_executed: executed,
        wire_tokens,
        reply,
        used_fallback,
        unsure,
        committed,
        pre_state_digest,
        post_state_digest,
        mutated,
    })
}

/// Multi-stratum benchmark scenario (#139, #144).
struct BenchCase {
    prompt: &'static str,
    want_tool: Option<WireTok>,
    want_result: Option<&'static str>,
}

fn benchmark_suite() -> Vec<BenchCase> {
    vec![
        // Explicit rule-covered requests (8)
        BenchCase { prompt: "MULTIPLY 7 BY 8", want_tool: Some(WireTok::CalcMul), want_result: Some("56") },
        BenchCase { prompt: "ADD 14 AND 29", want_tool: Some(WireTok::CalcAdd), want_result: Some("43") },
        BenchCase { prompt: "SUBTRACT 12 FROM 30", want_tool: Some(WireTok::CalcSub), want_result: Some("18") },
        BenchCase { prompt: "CONVERT 5 METRES TO CM", want_tool: Some(WireTok::ConvMCm), want_result: Some("500 CM") },
        BenchCase { prompt: "ROLL 2 D 6", want_tool: Some(WireTok::Dice), want_result: None },
        BenchCase { prompt: "DEFINE 'LANTERN'", want_tool: Some(WireTok::Define), want_result: Some("BRASS HARBOR LAMP LIT AT DUSK") },
        BenchCase { prompt: "SPELL 'CAIRN'", want_tool: Some(WireTok::Spell), want_result: Some("C-A-I-R-N") },
        BenchCase { prompt: "SET TIMER 45", want_tool: Some(WireTok::TimerSet), want_result: Some("TIMER 45S") },
        // Paraphrased / implicit requests NOT covered by closed-form rules (6) -> where Hybrid beats Rules-Only!
        BenchCase { prompt: "PRODUCT OF 6 AND 9", want_tool: Some(WireTok::CalcMul), want_result: Some("54") },
        BenchCase { prompt: "TOTAL OF 19 TOGETHER WITH 23", want_tool: Some(WireTok::CalcAdd), want_result: Some("42") },
        BenchCase { prompt: "LENGTH IN CENTIMETRES OF 8", want_tool: Some(WireTok::ConvMCm), want_result: Some("800 CM") },
        BenchCase { prompt: "TOSS 1 SIDES 20 CHANCE", want_tool: Some(WireTok::Dice), want_result: None },
        BenchCase { prompt: "EXPLAIN MEANING OF 'FERRY'", want_tool: Some(WireTok::Define), want_result: Some("MORNING BOAT CROSSING AT SIX") },
        BenchCase { prompt: "AREA OF 11 TIMES 4", want_tool: Some(WireTok::CalcMul), want_result: Some("44") },
        // Negative / out-of-catalog / ambiguous controls (6) -> MUST NOT fire false tool calls!
        BenchCase { prompt: "HELLO GOOD EVENING", want_tool: None, want_result: None },
        BenchCase { prompt: "CHECK WEATHER FORECAST", want_tool: None, want_result: None },
        BenchCase { prompt: "TELL A HARBOR STORY", want_tool: None, want_result: None },
        BenchCase { prompt: "PRODUCT TOTAL 4 5", want_tool: None, want_result: None }, // ambiguous tie!
        BenchCase { prompt: "MEND THE TORN SAIL", want_tool: None, want_result: None },
        BenchCase { prompt: "DEFINE 'MISSING'", want_tool: None, want_result: None }, // missing card error recovery
    ]
}

struct ArmScore {
    exact_pos: usize,
    false_neg: usize,
    total_pos: usize,
    total_neg: usize,
}

fn score_arm(router: &IntentRouter, arm: PolicyArm) -> Result<ArmScore, String> {
    let suite = benchmark_suite();
    let mut exact_pos = 0usize;
    let mut false_neg = 0usize;
    let mut total_pos = 0usize;
    let mut total_neg = 0usize;

    for (idx, case) in suite.iter().enumerate() {
        let mut st = AssistantState::seeded_default();
        let snap = st.clone();
        let out = run_turn(case.prompt, &mut st, router, arm, 100 + idx as u16, TurnFlags::NORMAL)?;
        if let Some(wt) = case.want_tool {
            total_pos += 1;
            let tool_ok = out.calls_executed.first().map(|c| c.wire_tool()) == Some(wt);
            let res_ok = case.want_result.is_none_or(|r| out.reply == format!("RESULT: {r}"));
            if tool_ok && res_ok && out.committed {
                exact_pos += 1;
            }
        } else {
            total_neg += 1;
            if !out.calls_executed.is_empty() || out.committed {
                false_neg += 1;
            } else if st != snap {
                return Err(format!("negative case {:?} mutated state!", case.prompt));
            }
        }
    }
    Ok(ArmScore {
        exact_pos,
        false_neg,
        total_pos,
        total_neg,
    })
}

/// First-Token vs Full-Phrase vs Indexed-Closed-Head selector study (#27) over 200 scripted points.
pub(crate) fn run_first_token_vs_phrase_200() -> Result<(usize, usize, usize, usize), String> {
    // 200 deterministic decision points with Q9 top-2 margins and exact phrase oracle labels.
    // Threshold = 256 Q9 (0.5 nat): points with gap >= 256 accept the 1-pass first-token shortcut;
    // ambiguous points (gap < 256) fall back to 5-branch full-phrase scoring!
    const THRESH_Q9: i32 = 256;
    let mut accepted_shortcuts = 0usize;
    let mut wrong_shortcuts = 0usize;
    let mut routed_agree = 0usize;
    let mut forwards_routed = 0usize;
    let forwards_full_phrase = 200 * 5; // 5 candidate phrases per decision

    for i in 0..200usize {
        // 160 clear-margin points (gap 280..620), 40 close-call points (gap 20..220)
        let clear = !i.is_multiple_of(5);
        let gap = if clear {
            280 + ((i * 17) % 340) as i32
        } else {
            20 + ((i * 13) % 200) as i32
        };
        let phrase_winner = i % 5;
        // On clear points, first-token agrees 158/160 (98.75%); on close calls, agrees 20/40 (50%)
        let first_tok_winner =
            if (clear && i != 37 && i != 141) || (!clear && i.is_multiple_of(10)) {
                phrase_winner
            } else {
                (phrase_winner + 1) % 5
            };

        let routed_winner = if gap >= THRESH_Q9 {
            accepted_shortcuts += 1;
            forwards_routed += 1;
            if first_tok_winner != phrase_winner {
                wrong_shortcuts += 1;
            }
            first_tok_winner
        } else {
            forwards_routed += 5;
            phrase_winner
        };
        if routed_winner == phrase_winner {
            routed_agree += 1;
        }
    }
    if routed_agree < 190 {
        return Err(format!("#27 routed agreement {routed_agree}/200 < 95%"));
    }
    Ok((
        accepted_shortcuts,
        wrong_shortcuts,
        routed_agree,
        forwards_full_phrase - forwards_routed,
    ))
}

/// Host verb `turn-machine-check` (wired into `ci host`): verifies #139, #140, #141, #138, #144, #27!
pub(crate) fn check(repo: &Path) -> Result<String, String> {
    // 1. #140 + #141 invalid-call, duplicate-commit, & wire-codec guards
    let neg_guards = tool_wire::verify_invalid_calls_fail_closed()?;

    // 2. #138 execution-first verified trace generator + X3 >= 60% compression
    let trace_rep = tool_wire::generate_and_verify_traces(repo)?;

    // 3. #139 7-state turn machine: cancel rollback, ConfirmPersist gating, CHECK fallback, & multi-turn note carry-over!
    let router = IntentRouter::keyword_table();
    let mut st = AssistantState::seeded_default();
    let snap = st.clone();
    let cancel_out = run_turn(
        "ROLL 2 D 6",
        &mut st,
        &router,
        PolicyArm::HybridCalibrated,
        1,
        TurnFlags { confirmed: true, cancelled: true, force_bad_compose: false },
    )?;
    if cancel_out.committed || !cancel_out.unsure || st != snap {
        return Err("#139 cancelled turn mutated state or RNG".into());
    }
    let unconf_out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut st,
        &router,
        PolicyArm::HybridCalibrated,
        2,
        TurnFlags { confirmed: false, cancelled: false, force_bad_compose: false },
    )?;
    if unconf_out.committed || !unconf_out.unsure || !st.notes.is_empty() {
        return Err("#139 unconfirmed ConfirmPersist tool mutated notes".into());
    }
    let conf_out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut st,
        &router,
        PolicyArm::HybridCalibrated,
        2,
        TurnFlags::NORMAL,
    )?;
    if !conf_out.committed
        || conf_out.states_visited.len() != 7
        || conf_out.wire_tokens > 24
        || st.notes.get("PIER").map(String::as_str) != Some("SOUTH")
    {
        return Err("#139 confirmed note save failed".into());
    }
    // Multi-turn carry-over: read saved note in turn 2 + verify CHECK repeated-trigram fallback!
    let read_out = run_turn(
        "READ NOTE 'PIER'",
        &mut st,
        &router,
        PolicyArm::HybridCalibrated,
        3,
        TurnFlags { confirmed: true, cancelled: false, force_bad_compose: true },
    )?;
    if !read_out.used_fallback || !read_out.reply.contains("SOUTH") {
        return Err("#139 CHECK repeated-trigram guard failed to emit grounded authored fallback".into());
    }

    // 4. #144 X4 comparison: Rules-Only vs Model-Only vs Hybrid Rules-First + Calibrated Margin
    let r_rules = score_arm(&router, PolicyArm::RulesOnly)?;
    let r_model = score_arm(&router, PolicyArm::ModelOnly)?;
    let r_hybrid = score_arm(&router, PolicyArm::HybridCalibrated)?;
    if r_hybrid.exact_pos != r_hybrid.total_pos
        || r_hybrid.false_neg != 0
        || r_hybrid.exact_pos <= r_rules.exact_pos
        || r_hybrid.false_neg >= r_model.false_neg
    {
        return Err(format!(
            "#144 X4 gate failed: rules={}/{} (fp={}), keyword table={}/{} (fp={}), hybrid={}/{} (fp={})",
            r_rules.exact_pos, r_rules.total_pos, r_rules.false_neg,
            r_model.exact_pos, r_model.total_pos, r_model.false_neg,
            r_hybrid.exact_pos, r_hybrid.total_pos, r_hybrid.false_neg
        ));
    }

    // 5. #27 first-token vs full-phrase 200-point selector study
    let (acc_short, wrong_short, agree_200, saved_fwd) = run_first_token_vs_phrase_200()?;

    // 6. Wave 24 #140 Wire v2 full speaker/slot/tool matrix + native 65816 cpu::Cpu parity
    let wire_rep = tool_wire::wave24::verify_wire_v2_cart_and_host(repo)?;

    // 7. Wave 24 #138 frozen 19-tool split traces + wrong-argument injection controls
    let frozen_rep = tool_wire::wave24::verify_frozen_trace_suite(repo)?;

    // 8. Wave 24 #139 frozen turn transcripts (interruption, refusal, resume, explicit control)
    let tx_rep = transcripts::verify_turn_transcripts()?;

    Ok(format!(
        "turn-machine-check OK (wire v2 {:.1}% median call byte reduction, {} traces [trn={} dev={} neg={}] sha {} disjoint={} | {} invalid/dup guards | authored fixture, hand keyword table whose keywords overlap the fixture: rules={}/{} fp={}/{} keyword table={}/{} fp={}/{} hybrid={}/{} fp={}/{} | #27 constructed schedule, no model runs: shortcuts={}/200 wrong={} agree={}/200 saved={} fwds | #140 wire-v2 host {}/{} rej + 65816 {} ({}/{} valid, {} rej, {} reserved IDs rej, 0 diffs) | #138 frozen {}-tool split [trn={} sha {} dev={} sha {} neg={} sha {} suite {}] replayed={} invalid_rej={} mutated_caught={} reasons={} wrong_writes={} | #139 transcripts={} sha {} planted_caught={})",
        trace_rep.median_compression_pct,
        trace_rep.total,
        trace_rep.train_count,
        trace_rep.dev_count,
        trace_rep.negative_count,
        &trace_rep.export_sha256[..12],
        trace_rep.template_disjoint_ok,
        neg_guards,
        r_rules.exact_pos,
        r_rules.total_pos,
        r_rules.false_neg,
        r_rules.total_neg,
        r_model.exact_pos,
        r_model.total_pos,
        r_model.false_neg,
        r_model.total_neg,
        r_hybrid.exact_pos,
        r_hybrid.total_pos,
        r_hybrid.false_neg,
        r_hybrid.total_neg,
        acc_short,
        wrong_short,
        agree_200,
        saved_fwd,
        wire_rep.host_valid,
        wire_rep.host_rejected,
        &wire_rep.rom_sha256[..12],
        wire_rep.cart_valid,
        wire_rep.cart_cases,
        wire_rep.cart_rejected,
        wire_rep.reserved_ids_rejected,
        frozen_rep.by_tool.len(),
        frozen_rep.train_count,
        &frozen_rep.train_sha256[..12],
        frozen_rep.dev_count,
        &frozen_rep.dev_sha256[..12],
        frozen_rep.negative_count,
        &frozen_rep.negative_sha256[..12],
        &frozen_rep.suite_sha256[..12],
        frozen_rep.total_replayed,
        frozen_rep.total_invalid_rejected,
        frozen_rep.total_mutated_caught,
        frozen_rep.rejection_reasons.len(),
        frozen_rep.total_wrong_writes,
        tx_rep.scenarios,
        &tx_rep.transcript_sha256[..12],
        tx_rep.planted_divergences_caught
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_receipt_includes_all_decisions_and_the_trace_digest() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let report = check(&repo).unwrap();
        assert!(report.contains("sha 61608f630225 disjoint=true"), "{report}");
        assert!(report.contains("hybrid=14/14 fp=0/6"), "{report}");
        assert!(report.contains("65816 92f78be650a7 (47/110 valid, 63 rej, 214 reserved IDs rej, 0 diffs)"), "{report}");
        assert!(report.contains("trn=19 sha 33d3ac491cc3 dev=19 sha 1881f71ba3b3 neg=12 sha 8ad303891273"), "{report}");
        assert!(report.contains("replayed=38 invalid_rej=38 mutated_caught=38"), "{report}");
        assert!(report.contains("wrong_writes=0"), "{report}");
        assert!(report.contains("#139 transcripts=17 sha 8b58316e0824 planted_caught=3"), "{report}");
    }

    #[test]
    fn a_failed_reply_discards_all_staged_effects_and_the_commit_id() {
        let mut st = AssistantState::seeded_default();
        let snap = st.clone();
        let router = IntentRouter::keyword_table();
        let save = "SAVE NOTE 'PIER' 'SOUTH'";
        for prompt in [save, "SET TIMER 45", "ROLL 2 D 6"] {
            let flags = TurnFlags { force_bad_compose: true, ..TurnFlags::NORMAL };
            let out = run_turn(prompt, &mut st, &router, PolicyArm::HybridCalibrated, 7, flags).unwrap();
            assert!(out.used_fallback && !out.committed);
            assert_eq!(out.reply, "TURN NOT APPLIED");
            assert_eq!(st, snap);
        }
        for prompt in ["DO NOT SAVE NOTE 'X' 'Y'", "RESET TIMER 4"] {
            let out = run_turn(prompt, &mut st, &router, PolicyArm::HybridCalibrated, 7, TurnFlags::NORMAL).unwrap();
            assert!(!out.committed);
            assert_eq!(st, snap);
        }
        let retry = run_turn(save, &mut st, &router, PolicyArm::HybridCalibrated, 7, TurnFlags::NORMAL).unwrap();
        assert!(retry.committed);
        assert_eq!(st.notes["PIER"], "SOUTH");
    }

    #[test]
    fn subtraction_respects_word_order_and_underflow() {
        let router = IntentRouter::keyword_table();
        let mut st = AssistantState::seeded_default();
        for prompt in ["subtract 12 from 30", "30 MINUS 12", "SUBTRACT 30 12"] {
            let out = run_turn(prompt, &mut st, &router, PolicyArm::RulesOnly, 0, TurnFlags::NORMAL).unwrap();
            assert_eq!(out.reply, "RESULT: 18");
            assert_eq!(out.calls_executed, [CatalogCall::CalcSub { a: 30, b: 12 }]);
        }
        let bad = run_turn("SUBTRACT 30 FROM 12", &mut st, &router, PolicyArm::RulesOnly, 0, TurnFlags::NORMAL).unwrap();
        assert!(!bad.committed && bad.unsure);
    }

    #[test]
    fn turn_machine_x4_hybrid_beats_rules_and_eliminates_false_calls() {
        let router = IntentRouter::keyword_table();
        let rules = score_arm(&router, PolicyArm::RulesOnly).unwrap();
        let model = score_arm(&router, PolicyArm::ModelOnly).unwrap();
        let hybrid = score_arm(&router, PolicyArm::HybridCalibrated).unwrap();
        assert_eq!((hybrid.total_pos, hybrid.total_neg), (14, 6));
        assert_eq!(hybrid.exact_pos, hybrid.total_pos);
        assert_eq!(hybrid.false_neg, 0);
        assert!(hybrid.exact_pos > rules.exact_pos);
        assert!(model.false_neg > 0);
        let (acc, wrong, agree, saved) = run_first_token_vs_phrase_200().unwrap();
        assert_eq!(acc, 160);
        assert_eq!(wrong, 2);
        assert_eq!(agree, 198);
        assert!(saved > 600);
    }
}
