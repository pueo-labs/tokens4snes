//! Classifier skip during prompt prefill, on the integer reference.
//!
//! A prompt token other than the last skips final RMSNorm and the tied
//! classifier. The last prompt token and every generated token run the full
//! forward. KV bytes and greedy token ids must match the unskipped forward.
//! The skipped work is 32,768 classifier MACs. Host wall time is the integer
//! reference on this machine. It is not a console time.

use std::path::Path;
use std::time::Instant;

use crate::convert::{self, convert_stock};
use crate::fixup::HELD_OUT;
use crate::ref_model::{
    FIX_CLASSIFIER, IntTransformer, MAX_POS, RECEIPT_PROMPTS, Tokenizer, crc16_update_token,
};

/// Tied classifier, vocab by dim. `stories260K` is 512 by 64.
pub const CLASSIFIER_MACS: u64 = (convert::VOCAB as u64) * (convert::DIM as u64);
/// Position 50: 259,328 weight MACs plus 640 * 51 attention MACs.
pub const POS50_MACS: u64 = 259_328 + 640 * 51;
pub const GEN_STEPS: usize = 8;

pub struct PrefillReport {
    pub prompts: usize,
    pub held_tokens: usize,
    pub generated: usize,
    pub skipped_tokens: u64,
    pub full_prefill_ns: u128,
    pub skip_prefill_ns: u128,
    pub held_full_ns: u128,
    pub held_skip_ns: u128,
}

struct Pass {
    prefill_ns: u128,
    kv_prefill: u16,
    kv_done: u16,
    token_crc: u16,
    skipped: u64,
}

pub fn measure(model_path: &Path, tok_path: &Path) -> Result<PrefillReport, String> {
    let temp = crate::scratch::Scratch::new("prefill")?;
    convert_stock(model_path, tok_path, temp.path(), false, false)?;
    check(temp.path(), tok_path)
}

fn check(tables: &Path, tok_path: &Path) -> Result<PrefillReport, String> {
    let tok = Tokenizer::load(tok_path)?;
    let mut model = IntTransformer::load(tables)?;
    let mut prompts = Vec::new();
    for (name, text) in RECEIPT_PROMPTS {
        prompts.push((name.to_string(), tok.encode(text, true, false)));
    }
    let held = tok.encode(HELD_OUT, true, false);
    prompts.push(("heldout".to_string(), held));

    let mut full_ns = 0_u128;
    let mut skip_ns = 0_u128;
    let mut held_full = 0_u128;
    let mut held_skip = 0_u128;
    let mut skipped_tokens = 0_u64;
    let mut held_tokens = 0_usize;
    let mut probe: Option<Vec<usize>> = None;

    for (name, tokens) in &prompts {
        if tokens.is_empty() {
            return Err(format!("{name}: empty prompt"));
        }
        if tokens.len() + GEN_STEPS > MAX_POS {
            return Err(format!(
                "{name}: {} prompt tokens plus {GEN_STEPS} generated passes {MAX_POS}",
                tokens.len()
            ));
        }
        let full = one_pass(&mut model, tokens, false)?;
        let skip = one_pass(&mut model, tokens, true)?;
        if full.skipped != 0 {
            return Err(format!("{name}: full forward skipped {}", full.skipped));
        }
        let expect_skip = (tokens.len() - 1) as u64;
        if skip.skipped != expect_skip {
            return Err(format!(
                "{name}: skip count {} != {expect_skip}",
                skip.skipped
            ));
        }
        if full.kv_prefill != skip.kv_prefill {
            return Err(format!(
                "{name}: prefill KV CRC {:04X} != {:04X}",
                skip.kv_prefill, full.kv_prefill
            ));
        }
        if full.kv_done != skip.kv_done {
            return Err(format!(
                "{name}: KV CRC after generation {:04X} != {:04X}",
                skip.kv_done, full.kv_done
            ));
        }
        if full.token_crc != skip.token_crc {
            return Err(format!(
                "{name}: token CRC {:04X} != {:04X}",
                skip.token_crc, full.token_crc
            ));
        }
        full_ns += full.prefill_ns;
        skip_ns += skip.prefill_ns;
        skipped_tokens += expect_skip;
        if name == "heldout" {
            held_tokens = tokens.len();
            held_full = full.prefill_ns;
            held_skip = skip.prefill_ns;
        } else if probe.is_none() && tokens.len() > 1 {
            probe = Some(tokens.clone());
        }
    }

    let probe = probe.ok_or("no multi-token receipt prompt")?;
    check_classifier_macs(&mut model, &probe)?;

    Ok(PrefillReport {
        prompts: RECEIPT_PROMPTS.len(),
        held_tokens,
        generated: GEN_STEPS,
        skipped_tokens,
        full_prefill_ns: full_ns,
        skip_prefill_ns: skip_ns,
        held_full_ns: held_full,
        held_skip_ns: held_skip,
    })
}

fn one_pass(model: &mut IntTransformer, tokens: &[usize], skip: bool) -> Result<Pass, String> {
    model.reset_cache();
    let started = Instant::now();
    let mut logits = prefill(model, tokens, skip)?;
    let prefill_ns = started.elapsed().as_nanos();
    let kv_prefill = model.kv_crc16();
    let skipped = model.logits_skipped;
    let mut token_crc = 0xFFFF_u16;
    for pos in (tokens.len()..).take(GEN_STEPS) {
        let (next, _) = model.sample_next(&logits, 1, 16, 0xACE1, &[], false);
        token_crc = crc16_update_token(token_crc, next as u16);
        logits = model.forward(next, pos);
    }
    Ok(Pass {
        prefill_ns,
        kv_prefill,
        kv_done: model.kv_crc16(),
        token_crc,
        skipped,
    })
}

fn prefill(model: &mut IntTransformer, tokens: &[usize], skip: bool) -> Result<Vec<i16>, String> {
    let last = tokens.len() - 1;
    let mut logits = Vec::new();
    for (pos, &tid) in tokens.iter().enumerate() {
        if skip && pos < last {
            let empty = model.forward_skip_logits(tid, pos);
            if !empty.is_empty() {
                return Err("skipped forward returned logits".to_string());
            }
        } else {
            logits = model.forward(tid, pos);
            if logits.len() != convert::VOCAB {
                return Err(format!(
                    "logits length {} != {}",
                    logits.len(),
                    convert::VOCAB
                ));
            }
        }
    }
    if logits.len() != convert::VOCAB {
        return Err("prefill produced no logits".to_string());
    }
    Ok(logits)
}

fn check_classifier_macs(model: &mut IntTransformer, tokens: &[usize]) -> Result<(), String> {
    let rows = tokens.len() as u64;
    model.reset_cache();
    model.start_fixup_count();
    prefill(model, tokens, false)?;
    let full = classifier_macs(model)?;
    if full != CLASSIFIER_MACS * rows {
        return Err(format!(
            "full prefill classifier MACs {full} != {}",
            CLASSIFIER_MACS * rows
        ));
    }
    model.reset_cache();
    model.start_fixup_count();
    prefill(model, tokens, true)?;
    let skipped = classifier_macs(model)?;
    if skipped != CLASSIFIER_MACS {
        return Err(format!(
            "skipped prefill classifier MACs {skipped} != {CLASSIFIER_MACS}"
        ));
    }
    let expect = rows - 1;
    if model.logits_skipped != expect {
        return Err(format!(
            "probe skip count {} != {expect}",
            model.logits_skipped
        ));
    }
    Ok(())
}

fn classifier_macs(model: &IntTransformer) -> Result<u64, String> {
    let snap = model
        .fixup_totals()
        .ok_or("fix-up counter was not started")?;
    Ok(snap.macs[FIX_CLASSIFIER])
}

pub fn format_report(report: &PrefillReport) -> String {
    let share = CLASSIFIER_MACS * 1000 / POS50_MACS;
    format!(
        "prefill-check: KV CRC and greedy token ids match with the classifier skip on and off\n\
         prompts {} held-out tokens {} generated {} per run\n\
         skipped prompt tokens {}. Each skip drops final RMSNorm and {CLASSIFIER_MACS} classifier MACs\n\
         classifier share of a position-50 token: {}.{}% of {POS50_MACS} MACs\n\
         Tokens4NES reports about 7.5% of steady-state cycles, a different base\n\
         host prefill wall time, integer reference, not a console time: full {} ms, skip {} ms\n\
         held-out prefill wall time, same host reference: full {} ms, skip {} ms\n\
         final RMSNorm is skipped with the classifier and is not part of the {CLASSIFIER_MACS} MACs",
        report.prompts,
        report.held_tokens,
        report.generated,
        report.skipped_tokens,
        share / 10,
        share % 10,
        ms(report.full_prefill_ns),
        ms(report.skip_prefill_ns),
        ms(report.held_full_ns),
        ms(report.held_skip_ns),
    )
}

fn ms(ns: u128) -> String {
    let whole = ns / 1_000_000;
    let frac = (ns % 1_000_000) / 1_000;
    format!("{whole}.{frac:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifier_mac_share_is_eleven_point_two_percent() {
        assert_eq!(CLASSIFIER_MACS, 32_768);
        assert_eq!(POS50_MACS, 291_968);
        assert_eq!(CLASSIFIER_MACS * 1000 / POS50_MACS, 112);
    }

    #[test]
    fn stories260k_prefill_skip_matches_the_full_forward() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let report = measure(&model, &tok).unwrap();
        let text = format_report(&report);
        assert!(text.contains("prefill-check:"));
        assert!(text.contains("not a console time"));
        assert!(text.contains("11.2% of 291968 MACs"));
        assert!(text.contains("7.5% of steady-state cycles"));
        assert_eq!(report.prompts, 5);
        assert_eq!(report.held_tokens, 132);
        assert_eq!(report.generated, GEN_STEPS);
        assert_eq!(report.skipped_tokens, 148);
    }
}
