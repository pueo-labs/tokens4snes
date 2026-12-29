//! Wave 24 (#139) frozen turn transcripts: compares every emitted turn event,
//! canonical pre/post state digest, mutation flag, and reply against the Rust
//! turn machine across interruption, refusal, CHECK rollback, resume, duplicate
//! commit idempotency, multi-turn carry-over, and explicit controller-selected
//! tool controls.
//!
//! 100% original Apache-2.0 Rust code.

use super::{
    IntentRouter, PolicyArm, TurnEvent, TurnFlags, TurnOutcome, TurnState, run_turn,
    run_turn_explicit,
};
use crate::sfc;
use crate::tool_wire::{AssistantState, CatalogCall, WireTok};

pub(crate) struct TranscriptReport {
    pub scenarios: usize,
    pub transcript_sha256: String,
    pub planted_divergences_caught: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedStep {
    name: &'static str,
    committed: bool,
    mutated: bool,
    used_fallback: bool,
    unsure: bool,
    reply: String,
    pre_state_digest: String,
    post_state_digest: String,
    events: Vec<TurnEvent>,
}

struct StepExpectation<'a> {
    committed: bool,
    mutated: bool,
    used_fallback: bool,
    unsure: bool,
    reply: &'a str,
    required_event: TurnEvent,
}

fn check_step(
    name: &'static str,
    out: &TurnOutcome,
    exp: &StepExpectation<'_>,
) -> Result<RecordedStep, String> {
    if out.committed != exp.committed
        || out.mutated != exp.mutated
        || out.used_fallback != exp.used_fallback
        || out.unsure != exp.unsure
        || out.reply != exp.reply
    {
        return Err(format!(
            "transcript {name}: outcome mismatch (got committed={} mutated={} fallback={} unsure={} reply={:?})",
            out.committed, out.mutated, out.used_fallback, out.unsure, out.reply
        ));
    }
    if !out.events.contains(&exp.required_event) {
        return Err(format!(
            "transcript {name}: missing required event {:?}",
            exp.required_event
        ));
    }
    if !exp.mutated && out.pre_state_digest != out.post_state_digest {
        return Err(format!(
            "transcript {name}: unexpected state digest change on non-mutating turn"
        ));
    }
    if exp.mutated && out.pre_state_digest == out.post_state_digest {
        return Err(format!(
            "transcript {name}: expected state digest change on mutating turn"
        ));
    }
    let last_ok = if out.committed {
        matches!(out.events.last(), Some(TurnEvent::Committed { state_digest }) if *state_digest == out.post_state_digest)
    } else {
        matches!(out.events.last(), Some(TurnEvent::RolledBack { state_digest }) if *state_digest == out.post_state_digest)
    };
    if !last_ok {
        return Err(format!(
            "transcript {name}: terminal event did not match commit/rollback digest"
        ));
    }
    Ok(RecordedStep {
        name,
        committed: out.committed,
        mutated: out.mutated,
        used_fallback: out.used_fallback,
        unsure: out.unsure,
        reply: out.reply.clone(),
        pre_state_digest: out.pre_state_digest.clone(),
        post_state_digest: out.post_state_digest.clone(),
        events: out.events.clone(),
    })
}

fn digest_transcript(steps: &[RecordedStep]) -> String {
    let mut buf = b"t4s-turn-transcripts-v1\0".to_vec();
    for s in steps {
        buf.extend_from_slice(&(s.name.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.name.as_bytes());
        buf.extend([
            u8::from(s.committed),
            u8::from(s.mutated),
            u8::from(s.used_fallback),
            u8::from(s.unsure),
        ]);
        buf.extend_from_slice(&(s.reply.len() as u32).to_le_bytes());
        buf.extend_from_slice(s.reply.as_bytes());
        buf.extend_from_slice(s.pre_state_digest.as_bytes());
        buf.extend_from_slice(s.post_state_digest.as_bytes());
        buf.extend_from_slice(&(s.events.len() as u32).to_le_bytes());
        for ev in &s.events {
            let line = format!("{ev:?}");
            buf.extend_from_slice(&(line.len() as u32).to_le_bytes());
            buf.extend_from_slice(line.as_bytes());
        }
    }
    sfc::sha256_hex(&buf)
}

fn run_frozen_session() -> Result<Vec<RecordedStep>, String> {
    let router = IntentRouter::keyword_table();
    let mut state = AssistantState::seeded_default();
    let mut steps = Vec::new();

    // 1. Pure tool happy path (RulesOnly control)
    let out = run_turn(
        "MULTIPLY 7 BY 8",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        1,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "pure_mul_rules",
        &out,
        &StepExpectation {
            committed: true,
            mutated: false,
            used_fallback: false,
            unsure: false,
            reply: "RESULT: 56",
            required_event: TurnEvent::Executed {
                tool: WireTok::CalcMul,
                wire_len: 10,
            },
        },
    )?);

    // 2. Read-only card lookup
    let out = run_turn(
        "DEFINE 'LANTERN'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        2,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "read_define_rules",
        &out,
        &StepExpectation {
            committed: true,
            mutated: false,
            used_fallback: false,
            unsure: false,
            reply: "RESULT: BRASS HARBOR LAMP LIT AT DUSK",
            required_event: TurnEvent::Executed {
                tool: WireTok::Define,
                wire_len: 9,
            },
        },
    )?);

    // 3. Session tool (RNG mutation): verify exact dice reply against CatalogCall reference
    let mut ref_dice_st = state.clone();
    let expected_dice_val = CatalogCall::Dice { count: 2, sides: 6 }.execute(&mut ref_dice_st, true)?;
    let expected_dice_reply = format!("RESULT: {expected_dice_val}");
    let out = run_turn(
        "ROLL 2 D 6",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        3,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "session_dice_commit",
        &out,
        &StepExpectation {
            committed: true,
            mutated: true,
            used_fallback: false,
            unsure: false,
            reply: &expected_dice_reply,
            required_event: TurnEvent::Executed {
                tool: WireTok::Dice,
                wire_len: 10,
            },
        },
    )?);

    // 4. Session tool (Timer mutation)
    let out = run_turn(
        "SET TIMER 45",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        4,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "session_timer_commit",
        &out,
        &StepExpectation {
            committed: true,
            mutated: true,
            used_fallback: false,
            unsure: false,
            reply: "RESULT: TIMER 45S",
            required_event: TurnEvent::Executed {
                tool: WireTok::TimerSet,
                wire_len: 9,
            },
        },
    )?);

    // 5. Interruption (B cancel) during stateful RNG turn -> rolled back, zero RNG mutation
    let out = run_turn(
        "ROLL 2 D 6",
        &mut state,
        &router,
        PolicyArm::HybridCalibrated,
        5,
        TurnFlags {
            cancelled: true,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "interrupt_cancel_dice",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: true,
            unsure: true,
            reply: "TURN CANCELLED",
            required_event: TurnEvent::Cancelled,
        },
    )?);

    // 6. Interruption (B cancel) during ConfirmPersist turn -> seq 10 unconsumed
    let out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut state,
        &router,
        PolicyArm::HybridCalibrated,
        10,
        TurnFlags {
            cancelled: true,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "interrupt_cancel_persist",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: true,
            unsure: true,
            reply: "TURN CANCELLED",
            required_event: TurnEvent::Cancelled,
        },
    )?);

    // 7. Refusal: unconfirmed ConfirmPersist -> seq 10 remains unconsumed
    let out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        10,
        TurnFlags {
            confirmed: false,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "refuse_unconfirmed_persist",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "CONFIRMATION REQUIRED TO SAVE",
            required_event: TurnEvent::Refused {
                reason: "unconfirmed_persist",
            },
        },
    )?);

    // 8. Refusal: out-of-catalog / no tool needed
    let out = run_turn(
        "CHECK WEATHER FORECAST",
        &mut state,
        &router,
        PolicyArm::HybridCalibrated,
        11,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "refuse_no_tool",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: false,
            reply: "NO TOOL NEEDED",
            required_event: TurnEvent::Refused { reason: "no_tool" },
        },
    )?);

    // 9. Refusal: ambiguous tie -> END_UNSURE
    let out = run_turn(
        "PRODUCT TOTAL 4 5",
        &mut state,
        &router,
        PolicyArm::HybridCalibrated,
        12,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "refuse_ambiguous_uncertain",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "PLEASE CLARIFY YOUR REQUEST",
            required_event: TurnEvent::Refused {
                reason: "uncertain",
            },
        },
    )?);

    // 10. Refusal: tool domain error (underflow and missing card)
    let out = run_turn(
        "SUBTRACT 30 FROM 12",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        13,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "refuse_underflow_error",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "CANNOT COMPLETE THAT TOOL CALL",
            required_event: TurnEvent::Refused {
                reason: "tool_error",
            },
        },
    )?);

    // 11. CHECK guard failure rollback on ConfirmPersist -> seq 10 remains unconsumed
    let out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        10,
        TurnFlags {
            force_bad_compose: true,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "check_fail_rollback_persist",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: true,
            unsure: false,
            reply: "TURN NOT APPLIED",
            required_event: TurnEvent::CheckFailed,
        },
    )?);

    // 12. Resume after cancel/refusal/rollback: confirmed SAVE NOTE with seq 10 commits once
    let out = run_turn(
        "SAVE NOTE 'PIER' 'SOUTH'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        10,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "resume_persist_commit",
        &out,
        &StepExpectation {
            committed: true,
            mutated: true,
            used_fallback: false,
            unsure: false,
            reply: "RESULT: SAVED PIER",
            required_event: TurnEvent::State(TurnState::Commit),
        },
    )?);

    // 13. Duplicate-sequence resume idempotency: replaying seq 10 MUST NOT commit twice
    let out = run_turn(
        "SAVE NOTE 'PIER' 'NORTH'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        10,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "resume_duplicate_seq_rejected",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "CANNOT COMPLETE THAT TOOL CALL",
            required_event: TurnEvent::Refused {
                reason: "tool_error",
            },
        },
    )?);
    if state.notes.get("PIER").map(String::as_str) != Some("SOUTH") {
        return Err("duplicate commit sequence overwrote existing PIER note".into());
    }

    // 14. Multi-turn carry-over read (with CHECK fallback still grounded)
    let out = run_turn(
        "READ NOTE 'PIER'",
        &mut state,
        &router,
        PolicyArm::RulesOnly,
        14,
        TurnFlags {
            force_bad_compose: true,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "carryover_read_grounded_fallback",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: true,
            unsure: false,
            reply: "ANSWER: SOUTH",
            required_event: TurnEvent::CheckFailed,
        },
    )?);

    // 15. Explicit controller-selected tool control (#139): unconfirmed refused, confirmed
    // commits, and duplicate sequence is rejected without second mutation.
    let explicit_list = CatalogCall::ListAdd {
        item: "ROPE".into(),
        seq: 20,
    };
    let out = run_turn_explicit(
        "PACK 'ROPE'",
        &mut state,
        &router,
        explicit_list.clone(),
        20,
        TurnFlags {
            confirmed: false,
            ..TurnFlags::NORMAL
        },
    )?;
    steps.push(check_step(
        "explicit_tool_unconfirmed_refused",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "CONFIRMATION REQUIRED TO SAVE",
            required_event: TurnEvent::Refused {
                reason: "unconfirmed_persist",
            },
        },
    )?);

    let out = run_turn_explicit(
        "PACK 'ROPE'",
        &mut state,
        &router,
        explicit_list.clone(),
        20,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "explicit_tool_confirmed_commit",
        &out,
        &StepExpectation {
            committed: true,
            mutated: true,
            used_fallback: false,
            unsure: false,
            reply: "RESULT: ADDED ROPE",
            required_event: TurnEvent::Executed {
                tool: WireTok::ListAdd,
                wire_len: 9,
            },
        },
    )?);

    let out = run_turn_explicit(
        "PACK 'ROPE'",
        &mut state,
        &router,
        explicit_list,
        20,
        TurnFlags::NORMAL,
    )?;
    steps.push(check_step(
        "explicit_tool_duplicate_seq_rejected",
        &out,
        &StepExpectation {
            committed: false,
            mutated: false,
            used_fallback: false,
            unsure: true,
            reply: "CANNOT COMPLETE THAT TOOL CALL",
            required_event: TurnEvent::Refused {
                reason: "tool_error",
            },
        },
    )?);
    if state.list.as_slice() != ["ROPE"] {
        return Err("explicit tool duplicate commit appended ROPE twice".into());
    }

    Ok(steps)
}

/// Compare two runs of the frozen turn transcript suite event-for-event and digest-for-digest,
/// and prove that planted divergences in events, state digests, or mutation flags fail closed (#139).
pub(crate) fn verify_turn_transcripts() -> Result<TranscriptReport, String> {
    let run_a = run_frozen_session()?;
    let run_b = run_frozen_session()?;
    if run_a != run_b {
        return Err("frozen turn transcript session was not deterministic across repeats".into());
    }
    let sha_a = digest_transcript(&run_a);
    let sha_b = digest_transcript(&run_b);
    if sha_a != sha_b {
        return Err("frozen turn transcript digest differed across repeats".into());
    }

    // Planted divergence negative controls: mutating an event, a post-state digest, or a
    // mutation flag MUST change the transcript digest and fail equality comparison!
    let mut planted_caught = 0usize;

    let mut bad_event = run_a.clone();
    bad_event[0].events.push(TurnEvent::Cancelled);
    if bad_event == run_a || digest_transcript(&bad_event) == sha_a {
        return Err("planted event divergence was not caught".into());
    }
    planted_caught += 1;

    let mut bad_digest = run_a.clone();
    bad_digest[2].post_state_digest = "0".repeat(64);
    if bad_digest == run_a || digest_transcript(&bad_digest) == sha_a {
        return Err("planted state-digest divergence was not caught".into());
    }
    planted_caught += 1;

    let mut bad_mut = run_a.clone();
    bad_mut[4].mutated = true;
    if bad_mut == run_a || digest_transcript(&bad_mut) == sha_a {
        return Err("planted mutation-flag divergence was not caught".into());
    }
    planted_caught += 1;

    Ok(TranscriptReport {
        scenarios: run_a.len(),
        transcript_sha256: sha_a,
        planted_divergences_caught: planted_caught,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_turn_transcripts_are_repeatable_and_catch_planted_divergences() {
        let rep = verify_turn_transcripts().unwrap();
        assert_eq!(rep.scenarios, 17);
        assert_eq!(rep.planted_divergences_caught, 3);
        assert_eq!(rep.transcript_sha256.len(), 64);
        let rep2 = verify_turn_transcripts().unwrap();
        assert_eq!(rep.transcript_sha256, rep2.transcript_sha256);
    }
}
