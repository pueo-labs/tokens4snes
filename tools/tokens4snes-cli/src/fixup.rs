//! Signed-overflow fix-up rate on the integer reference.
//!
//! The counter is `Acc24`: a 16-bit sum, and a high byte that moves only when
//! that add sets the signed overflow flag. True-product rows are what the
//! textbook form and Design A add. Latch-chain rows are the partial Design B
//! adds, with Q treated as the weight byte and K as the activation on the
//! attention dots. Neither rate chooses the packed-ROM kernel.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::convert::{self, convert_stock};
use crate::ref_model::{
    FIXUP_KINDS, FixupSnapshot, IntTransformer, MAX_POS, RECEIPT_PROMPTS, Tokenizer,
};

pub const RECEIPT_STEPS: usize = 48;

/// Original held-out paragraph. It is not one of the five receipt prompts.
pub const HELD_OUT: &str = "The night clerk kept the radio low and counted the tickets twice. A moth sat on the lamp. The last bus had left, and the street was only wet pavement and a far siren. She wrote the late note, locked the drawer, and waited for the morning shift to knock.";

pub struct FixupReport {
    pub forwards: usize,
    pub held_tokens: usize,
    pub corpus_sha256: String,
    pub snap: FixupSnapshot,
}

pub fn corpus_spec() -> String {
    let mut s = String::new();
    s.push_str("stories260K integer reference\n");
    s.push_str("receipt steps 48 greedy top_k 1\n");
    for (name, text) in RECEIPT_PROMPTS {
        s.push_str(name);
        s.push('\n');
        s.push_str(text);
        s.push('\n');
    }
    s.push_str("heldout teacher-forced\n");
    s.push_str(HELD_OUT);
    s.push('\n');
    s
}

pub fn corpus_sha256() -> String {
    hex(Sha256::digest(corpus_spec().as_bytes()))
}

/// Clocks per MAC, times 1000, from the old allowance of 2 clocks at a 1.8% rate.
/// `2 / 0.018 = 1000/9`, so this is `fixups * 1_000_000 / (macs * 9)`.
pub fn allowance_clocks_x1000(fixups: u64, macs: u64) -> u64 {
    if macs == 0 {
        0
    } else {
        fixups * 1_000_000 / (macs * 9)
    }
}

pub fn measure(model: &Path, tok_path: &Path) -> Result<FixupReport, String> {
    let temp = crate::scratch::Scratch::new("fixup")?;
    convert_stock(model, tok_path, temp.path(), false, false)?;
    walk(temp.path(), tok_path)
}

fn walk(tables: &Path, tok_path: &Path) -> Result<FixupReport, String> {
    let tok = Tokenizer::load(tok_path)?;
    let mut model = IntTransformer::load(tables)?;
    model.start_fixup_count();
    let mut forwards = 0_usize;
    let mut qk_expect = 0_u64;
    for (name, text) in RECEIPT_PROMPTS {
        model.reset_cache();
        let prompt = tok.encode(text, true, false);
        let mut seq = prompt;
        for pos in 0..RECEIPT_STEPS {
            model.set_fixup_place(&format!("receipt {name} pos {pos}"));
            let logits = model.forward(seq[pos], pos);
            forwards += 1;
            qk_expect += 320 * (pos as u64 + 1);
            if pos + 1 >= seq.len() {
                let (next, _) = model.sample_next(&logits, 1, 16, 0xACE1, &[], false);
                seq.push(next);
            }
        }
    }
    model.reset_cache();
    let held = tok.encode(HELD_OUT, true, false);
    let held_tokens = held.len().min(MAX_POS);
    for (pos, &tid) in held.iter().enumerate().take(held_tokens) {
        model.set_fixup_place(&format!("heldout pos {pos}"));
        let _logits = model.forward(tid, pos);
        forwards += 1;
        qk_expect += 320 * (pos as u64 + 1);
    }
    let snap = model
        .fixup_totals()
        .ok_or("fix-up counter was not started")?;
    let weight: u64 = snap.macs[..8].iter().sum();
    let expect_weight = convert::WEIGHT_BYTES as u64 * forwards as u64;
    if weight != expect_weight {
        return Err(format!(
            "weight MACs {weight} != {expect_weight} ({forwards} forwards)"
        ));
    }
    if snap.macs[8] != qk_expect {
        return Err(format!("qk MACs {} != {qk_expect}", snap.macs[8]));
    }
    Ok(FixupReport {
        forwards,
        held_tokens,
        corpus_sha256: corpus_sha256(),
        snap,
    })
}

pub fn format_report(report: &FixupReport) -> String {
    let snap = &report.snap;
    let true_all: u64 = snap.true_fixups.iter().sum();
    let latch_all: u64 = snap.latch_fixups.iter().sum();
    let macs_all: u64 = snap.macs.iter().sum();
    let true_w: u64 = snap.true_fixups[..8].iter().sum();
    let latch_w: u64 = snap.latch_fixups[..8].iter().sum();
    let macs_w: u64 = snap.macs[..8].iter().sum();
    let mut lines = Vec::new();
    lines.push(format!(
        "fixup-check: true-product BVS {true_all}/{macs_all} ({}) latch-chain BVS {latch_all}/{macs_all} ({})",
        pct(true_all, macs_all),
        pct(latch_all, macs_all)
    ));
    lines.push(format!(
        "weight matrices, qk excluded: true-product {}/{} ({}) latch-chain {}/{} ({})",
        true_w,
        macs_w,
        pct(true_w, macs_w),
        latch_w,
        macs_w,
        pct(latch_w, macs_w)
    ));
    lines.push(format!(
        "corpus sha256 {} forwards {} held-out tokens {}",
        report.corpus_sha256, report.forwards, report.held_tokens
    ));
    lines.push(
        "rates are host Acc24 counts on the integer reference, not a console and not an emulator clock"
            .to_string(),
    );
    let mut flags = Vec::new();
    for (i, name) in FIXUP_KINDS.iter().enumerate() {
        let macs = snap.macs[i];
        let tf = snap.true_fixups[i];
        let lf = snap.latch_fixups[i];
        if macs > 0 && tf * 10 > macs {
            flags.push(format!("{name} true-product"));
        }
        if macs > 0 && lf * 10 > macs {
            flags.push(format!("{name} latch-chain"));
        }
        lines.push(format!(
            "{name} true {}/{} ({}) latch {}/{} ({}) worst-true-count {} worst-true-rate {} worst-latch-count {} worst-latch-rate {}",
            tf,
            macs,
            pct(tf, macs),
            lf,
            macs,
            pct(lf, macs),
            worst(&snap.worst_true_count[i]),
            worst(&snap.worst_true_rate[i]),
            worst(&snap.worst_latch_count[i]),
            worst(&snap.worst_latch_rate[i])
        ));
    }
    let latch_w_allow = allowance_clocks_x1000(latch_w, macs_w);
    let true_w_allow = allowance_clocks_x1000(true_w, macs_w);
    lines.push(format!(
        "allowance at the measured weight-matrix rate, from 2 clocks at 1.8%: true-product {} clocks/MAC, latch-chain {} clocks/MAC",
        clocks(true_w_allow),
        clocks(latch_w_allow)
    ));
    if flags.is_empty() {
        lines.push("no matrix kind exceeds 10%".to_string());
    } else {
        lines.push(format!("FLAG these kinds exceed 10%: {}", flags.join(", ")));
    }
    lines.join("\n")
}

fn pct(fixups: u64, macs: u64) -> String {
    if macs == 0 {
        return "0.000%".to_string();
    }
    let scaled = fixups * 100_000 / macs;
    format!("{}.{:03}%", scaled / 1000, scaled % 1000)
}

fn clocks(x1000: u64) -> String {
    format!("{}.{:03}", x1000 / 1000, x1000 % 1000)
}

fn worst(row: &crate::ref_model::WorstRow) -> String {
    if row.n_in == 0 {
        return "none".to_string();
    }
    format!(
        "{}/{} ({}) {}",
        row.fixups,
        row.n_in,
        pct(u64::from(row.fixups), u64::from(row.n_in)),
        row.label
    )
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowance_at_one_point_eight_percent_is_two_clocks() {
        assert_eq!(allowance_clocks_x1000(18, 1000), 2000);
        assert_eq!(corpus_sha256().len(), 64);
    }

    #[test]
    fn stories260k_fixup_rate_is_counted_on_the_integer_reference() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let report = measure(&model, &tok).unwrap();
        let text = format_report(&report);
        assert!(text.starts_with("fixup-check:"));
        assert!(text.contains("no matrix kind exceeds 10%"));
        assert_eq!(report.forwards, 372);
        assert_eq!(report.held_tokens, 132);
        assert_eq!(
            report.corpus_sha256,
            "bfbc53f9172b400962fad9df520940fff1102cc11776799b628c3dfe1c2d0516"
        );
        let snap = &report.snap;
        let macs = [
            7_618_560_u64,
            3_809_280,
            3_809_280,
            7_618_560,
            20_474_880,
            20_474_880,
            20_474_880,
            12_189_696,
            4_690_560,
        ];
        let true_fx = [
            73_356_u64, 58_568, 4_876, 37_117, 144_597, 139_051, 6_146, 82_128, 0,
        ];
        let latch_fx = [
            73_135_u64, 58_483, 4_887, 37_163, 144_720, 139_162, 6_053, 87_572, 0,
        ];
        assert_eq!(snap.macs, macs);
        assert_eq!(snap.true_fixups, true_fx);
        assert_eq!(snap.latch_fixups, latch_fx);
        assert_eq!(snap.worst_latch_count[4].fixups, 18);
        assert_eq!(snap.worst_latch_count[4].n_in, 64);
        assert_eq!(allowance_clocks_x1000(551_175, 96_470_016), 634);
    }
}
