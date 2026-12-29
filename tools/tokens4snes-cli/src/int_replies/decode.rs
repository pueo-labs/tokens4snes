//! Greedy decoding through the candidate's incremental integer cache.

use crate::assistant_decode::{self, Reply};
use crate::ref_model::{Tokenizer, candidate::Candidate};

fn next_token(logits: &[i16]) -> usize {
    // The stock runtime picks the lowest token ID on equal logits.
    logits.iter().enumerate().skip(1).fold(
        0,
        |best, (id, &score)| {
            if score > logits[best] { id } else { best }
        },
    )
}

fn greedy_ids(
    candidate: &mut Candidate,
    tokenizer: &Tokenizer,
    prompt_ids: Vec<usize>,
    tokens: usize,
    positions: usize,
    mut capture: impl FnMut(Vec<i16>),
) -> Result<Reply, String> {
    candidate.reset_window();
    let mut cached = 0;
    assistant_decode::greedy(
        prompt_ids,
        &tokenizer.vocab,
        tokens,
        positions,
        |prefix| {
            let (&last, prefill) = prefix[cached..]
                .split_last()
                .ok_or("missing decode input token")?;
            for &id in prefill {
                capture(candidate.forward(id)?);
            }
            let logits = candidate.forward(last)?;
            let token = next_token(&logits);
            capture(logits);
            cached = prefix.len();
            Ok(token)
        },
        crate::assistant_cases::well_formed_call,
    )
}

fn encode_prompt(tokenizer: &Tokenizer, prompt: &str) -> Result<Vec<usize>, String> {
    // The reference BPE repeatedly scans the remaining input. Reject
    // oversized records before encoding, never truncate or omit a case.
    if prompt.len() > 16 * 1024 {
        return Err("assistant prompt exceeds 16 KiB".into());
    }
    Ok(tokenizer.encode(prompt, true, false))
}

pub(super) fn greedy(
    candidate: &mut Candidate,
    tokenizer: &Tokenizer,
    prompt: &str,
    tokens: usize,
    positions: usize,
) -> Result<Reply, String> {
    greedy_ids(
        candidate,
        tokenizer,
        encode_prompt(tokenizer, prompt)?,
        tokens,
        positions,
        |_| {},
    )
}

/// Retain every candidate forward vector in input-position order. The last
/// vector produces the final decision, including EOS when it stops decoding.
/// If no decision fits, the shared decoder performs no forward calls.
pub(super) fn greedy_trace(
    candidate: &mut Candidate,
    tokenizer: &Tokenizer,
    prompt: &str,
    tokens: usize,
    positions: usize,
) -> Result<(Reply, Vec<Vec<i16>>), String> {
    let mut trace = Vec::new();
    let ids = encode_prompt(tokenizer, prompt)?;
    if ids.len() > 16 {
        return Err("probe-cart requires at most 16 prompt IDs including BOS".into());
    }
    let reply = greedy_ids(candidate, tokenizer, ids, tokens, positions, |logits| {
        trace.push(logits);
    })?;
    Ok((reply, trace))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ref_model::{
        FloatTransformer, IntTransformer,
        candidate::{Format, Rounding},
    };

    #[test]
    fn integer_argmax_keeps_lowest_id_on_ties() {
        assert_eq!(next_token(&[-3, -1, -1, -2]), 1);
        assert_eq!(next_token(&[i16::MIN; 512]), 0);
    }

    #[test]
    fn stock_integer_decode_matches_canonical_cache_when_present() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let model = repo.join("models/stories260K.bin");
        let vocab = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &vocab]) {
            return;
        }
        let tokenizer = Tokenizer::load(&vocab).unwrap();
        assistant_decode::check_prompt_ids(|prompt| tokenizer.encode(prompt, true, false));
        let tmp = crate::scratch::Scratch::new("integer-decode-parity").unwrap();
        crate::convert::convert_stock(&model, &vocab, tmp.path(), false, false).unwrap();
        let mut canonical = IntTransformer::load(tmp.path()).unwrap();
        let float =
            FloatTransformer::load_trainer_candidate(&model, crate::sfc::EXPECTED_MODEL_SHA256)
                .unwrap();
        let mut candidate = Candidate::build(
            &float,
            Format {
                rounding: Rounding::Single,
                fractions: [11; 3],
                residual_guard: false,
            },
        )
        .unwrap();
        let prompt = "User: What happened next?\nBot:";
        let short = tokenizer.encode(prompt, true, false);
        let mut full = vec![1];
        full.extend(
            [403, 407, 261, 278, 277, 511, 0]
                .into_iter()
                .cycle()
                .take(254),
        );
        for ids in [short, full, vec![1]] {
            canonical.reset_cache();
            let mut pos = 0;
            let mut expected_trace = Vec::new();
            let expected = assistant_decode::greedy(
                ids.clone(),
                &tokenizer.vocab,
                8,
                256,
                |prefix| {
                    let mut best = None;
                    while pos < prefix.len() {
                        let logits = canonical.forward(prefix[pos], pos);
                        best = logits
                            .iter()
                            .enumerate()
                            .max_by_key(|&(id, logit)| (*logit, std::cmp::Reverse(id)))
                            .map(|(id, _)| id);
                        expected_trace.push(logits);
                        pos += 1;
                    }
                    best.ok_or("missing canonical input token")
                },
                crate::assistant_cases::well_formed_call,
            )
            .unwrap();
            let mut trace = Vec::new();
            let reply = greedy_ids(&mut candidate, &tokenizer, ids, 8, 256, |logits| {
                trace.push(logits)
            })
            .unwrap();
            assert_eq!(reply, expected);
            assert_eq!(trace, expected_trace);
            assert!(trace.iter().all(|row| row.len() == 512));
            assert_eq!(
                trace.len(),
                reply.prompt_ids.len() + reply.token_ids.len() - 1
            );
        }
        let prompt = "User: Hi there!\n";
        let (reply, trace) = greedy_trace(&mut candidate, &tokenizer, prompt, 8, 256).unwrap();
        assert_eq!(
            reply,
            greedy(&mut candidate, &tokenizer, prompt, 8, 256).unwrap()
        );
        assert_eq!(
            trace.len(),
            reply.prompt_ids.len() + reply.token_ids.len() - 1
        );
        let (reply, trace) = greedy_trace(&mut candidate, &tokenizer, prompt, 0, 256).unwrap();
        assert!(reply.token_ids.is_empty() && trace.is_empty());
        let large = "User: Hi there!\n".repeat(8);
        assert!(
            greedy_trace(&mut candidate, &tokenizer, &large, 4, 256)
                .unwrap_err()
                .contains("16 prompt IDs")
        );
    }
}
