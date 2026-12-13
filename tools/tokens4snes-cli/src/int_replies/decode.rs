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
) -> Result<Reply, String> {
    candidate.reset_window();
    let mut cached = 0;
    assistant_decode::greedy(
        prompt_ids,
        &tokenizer.vocab,
        tokens,
        positions,
        |prefix| {
            let mut logits = None;
            for &id in &prefix[cached..] {
                logits = Some(candidate.forward(id)?);
            }
            cached = prefix.len();
            logits
                .as_deref()
                .map(next_token)
                .ok_or_else(|| "missing decode input token".into())
        },
        crate::assistant_cases::well_formed_call,
    )
}

pub(super) fn greedy(
    candidate: &mut Candidate,
    tokenizer: &Tokenizer,
    prompt: &str,
    tokens: usize,
    positions: usize,
) -> Result<Reply, String> {
    // The reference BPE repeatedly scans the remaining input. Reject
    // oversized records before encoding, never truncate or omit a case.
    if prompt.len() > 16 * 1024 {
        return Err("assistant prompt exceeds 16 KiB".into());
    }
    greedy_ids(
        candidate,
        tokenizer,
        tokenizer.encode(prompt, true, false),
        tokens,
        positions,
    )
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
        if !model.is_file() || !vocab.is_file() {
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
                rounding: Rounding::Legacy,
                fractions: [11; 3],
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
                        pos += 1;
                    }
                    best.ok_or("missing canonical input token")
                },
                crate::assistant_cases::well_formed_call,
            )
            .unwrap();
            assert_eq!(
                greedy_ids(&mut candidate, &tokenizer, ids, 8, 256).unwrap(),
                expected
            );
        }
    }
}
