//! Assemble the synthetic BPE bench and check it against `bpe_encode`.
//!
//! The ROM holds a 12-piece vocabulary and eight short strings. It does not
//! hold `tok512.bin` and it does not choose a cartridge bank. Scores in the
//! directory are non-negative finite f32 values. The core compares those bits
//! from the high byte, which matches `f32` ordering for that set.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::bpe_encode;
use crate::sfc;

const MARKER: &[u8] = b"TOKENS4SNES-TOKBENCH\0";

/// Hand-traced ids for the directory in `src/bench_tok.s`.
const EXPECTED: [&[usize]; 8] = [
    &[1],
    &[1, 2],
    &[10],
    &[3, 7],
    &[3, 7, 6],
    &[1, 3, 5, 2],
    &[3, 8],
    &[3, 11],
];

pub fn check(repo: &Path) -> Result<String, String> {
    let rom = link_bench(repo)?;
    sfc::inspect(&rom)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let n = check_results(&rom, &cpu.wram)?;
    Ok(format!(
        "tok-check: {n} kernel results match the integer reference on the 65816 core (synthetic BPE)"
    ))
}

pub(crate) fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    link_bench(repo)
}

/// Word count at `$0400` once this WRAM matches `bpe_encode`.
pub(crate) fn prove(rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    check_results(rom, wram)
}

fn link_bench(repo: &Path) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let temp = crate::scratch::Scratch::new("tokbench")?;
    let scratch = temp.path();
    let src = repo.join("src/bench_tok.s");
    let obj = scratch.join("bench_tok.o");
    let linked = scratch.join("bench.sfc");
    let src_s = src.to_str().ok_or("source path is not UTF-8")?;
    let obj_s = obj.to_str().ok_or("object path is not UTF-8")?;
    let cfg_s = repo
        .join("cfg/lorom32.cfg")
        .to_str()
        .ok_or("cfg path is not UTF-8")?
        .to_string();
    let inc = repo.join("src");
    let inc_s = inc.to_str().ok_or("src path is not UTF-8")?;
    run_tool(&ca65, &["--cpu", "65816", "-I", inc_s, "-o", obj_s, src_s])?;
    let link_s = linked.to_str().ok_or("link path is not UTF-8")?;
    run_tool(&ld65, &["-C", &cfg_s, "-o", link_s, obj_s])?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked bench ROM is missing the TOKENS4SNES-TOKBENCH marker".to_string());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

fn run_tool(bin: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    Err(format!("{} failed:\n{stdout}{err}", bin.display()))
}

fn check_results(rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    if wram[0x0011] != 0 {
        return Err("tokenizer bench set the fault flag".to_string());
    }
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("tok marker missing")?;
    let mut rest = &rom[at + MARKER.len()..];
    let (vocab, scores) = read_vocab(&mut rest)?;
    if scores.len() != 12 {
        return Err(format!("synthetic vocab has {} pieces", scores.len()));
    }
    if scores[9].to_bits() != 0x3DCC_CCCD || scores[10].to_bits() != 0x4020_0000 {
        return Err("synthetic score bits drifted".to_string());
    }
    if scores[7].to_bits() != scores[8].to_bits() {
        return Err("ab and bc scores must match so the earlier pair wins".to_string());
    }
    if vocab[9] != b" a" || vocab[10] != b" a" || vocab[11] != [0xC3, 0xA9] {
        return Err("synthetic pieces drifted".to_string());
    }
    let n_cases = usize::from(take(&mut rest)?);
    if n_cases != EXPECTED.len() {
        return Err(format!("tok directory has {n_cases} cases"));
    }
    let mut expect = Vec::new();
    for (case_i, wanted) in EXPECTED.iter().enumerate() {
        let flags = take(&mut rest)?;
        let text_len = usize::from(take(&mut rest)?);
        if text_len > 16 {
            return Err(format!("tok case {case_i} text is longer than 16"));
        }
        let mut raw = vec![0_u8; text_len];
        for byte in &mut raw {
            *byte = take(&mut rest)?;
        }
        let text = String::from_utf8(raw).map_err(|_| format!("tok case {case_i} is not UTF-8"))?;
        let ids = bpe_encode(&vocab, &scores, &text, flags & 1 != 0, flags & 2 != 0);
        if ids != *wanted {
            return Err(format!(
                "tok case {case_i} reference {ids:?} is not the traced {wanted:?}"
            ));
        }
        if ids.len() > 16 {
            return Err(format!("tok case {case_i} produced more than 16 tokens"));
        }
        expect.push(ids.len() as u16);
        for id in ids {
            let id = u16::try_from(id).map_err(|_| format!("tok id {id} does not fit in u16"))?;
            expect.push(id);
        }
    }
    let mut off = 0x0400_usize;
    for (i, &want) in expect.iter().enumerate() {
        let lo = *wram.get(off).ok_or("tok result is outside WRAM")?;
        let hi = *wram.get(off + 1).ok_or("tok result is outside WRAM")?;
        let got = u16::from_le_bytes([lo, hi]);
        if got != want {
            return Err(format!(
                "tok result {i}: core ${got:04X}, reference ${want:04X}"
            ));
        }
        off += 2;
    }
    let cursor = usize::from(wram[0x0018]);
    if cursor != expect.len() * 2 {
        return Err(format!(
            "tok cursor {cursor} does not match {} result bytes",
            expect.len() * 2
        ));
    }
    Ok(expect.len())
}

fn read_vocab(rest: &mut &[u8]) -> Result<(Vec<Vec<u8>>, Vec<f32>), String> {
    let n = usize::from(take(rest)?);
    if n == 0 || n > 16 {
        return Err(format!("tok vocabulary {n} is outside 1..=16"));
    }
    let mut vocab = Vec::with_capacity(n);
    let mut scores = Vec::with_capacity(n);
    for i in 0..n {
        let bits = take32(rest)?;
        let score = f32::from_bits(bits);
        if !score.is_finite() || score.is_sign_negative() {
            return Err(format!(
                "tok score {i} is not a non-negative finite f32 (${bits:08X})"
            ));
        }
        let len = usize::from(take(rest)?);
        if len > 8 {
            return Err(format!("tok piece {i} is longer than 8"));
        }
        let mut piece = vec![0_u8; len];
        for byte in &mut piece {
            *byte = take(rest)?;
        }
        vocab.push(piece);
        scores.push(score);
    }
    Ok((vocab, scores))
}

fn take(rest: &mut &[u8]) -> Result<u8, String> {
    if rest.is_empty() {
        return Err("tok directory truncated".to_string());
    }
    let b = rest[0];
    *rest = &rest[1..];
    Ok(b)
}

fn take32(rest: &mut &[u8]) -> Result<u32, String> {
    let b0 = take(rest)?;
    let b1 = take(rest)?;
    let b2 = take(rest)?;
    let b3 = take(rest)?;
    Ok(u32::from_le_bytes([b0, b1, b2, b3]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ref_model::{RECEIPT_PROMPTS, Tokenizer};
    use crate::rombuild::repo_root_from_manifest;

    fn synthetic() -> (Vec<Vec<u8>>, Vec<f32>) {
        let pieces: [&[u8]; 12] = [
            b"<unk>",
            b"<s>",
            b"</s>",
            b" ",
            b"a",
            b"b",
            b"c",
            b"ab",
            b"bc",
            b" a",
            b" a",
            &[0xC3, 0xA9],
        ];
        let scores = [0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 3.0, 3.0, 0.1, 2.5, 2.0];
        (
            pieces.into_iter().map(|p| p.to_vec()).collect(),
            scores.to_vec(),
        )
    }

    #[test]
    fn synthetic_encode_matches_the_traced_ids() {
        let (vocab, scores) = synthetic();
        assert_eq!(vocab.iter().filter(|p| p.as_slice() == b" a").count(), 2);
        assert_eq!(vocab.iter().rposition(|p| p.as_slice() == b" a"), Some(10));
        assert_eq!(0.1_f32.to_bits(), 0x3DCC_CCCD);
        let cases = [
            (true, false, ""),
            (true, true, ""),
            (false, false, "a"),
            (false, false, "ab"),
            (false, false, "abc"),
            (true, true, "b"),
            (false, false, "\u{5}"),
            (false, false, "\u{e9}"),
        ];
        for (i, ((bos, eos, text), want)) in cases.iter().zip(EXPECTED).enumerate() {
            let ids = bpe_encode(&vocab, &scores, text, *bos, *eos);
            assert_eq!(ids, want, "case {i}");
        }
        let tok = Tokenizer {
            vocab: vocab.clone(),
            scores: scores.clone(),
        };
        assert_eq!(
            tok.encode("abc", false, false),
            bpe_encode(&vocab, &scores, "abc", false, false)
        );
    }

    #[test]
    fn real_tokenizer_loads_when_present() {
        let path = repo_root_from_manifest().join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&path]) {
            return;
        }
        let tok = Tokenizer::load(&path).unwrap();
        assert_eq!(tok.encode("", true, false), vec![1]);
        assert_eq!(tok.encode("", true, true), vec![1, 2]);
        for (_name, text) in RECEIPT_PROMPTS {
            let ids = tok.encode(text, true, false);
            assert_eq!(ids, bpe_encode(&tok.vocab, &tok.scores, text, true, false));
            assert_eq!(ids.first().copied(), Some(1));
            if !text.is_empty() {
                assert!(ids.len() > 1, "{text}");
            }
        }
    }

    #[test]
    fn tok_bench_matches_the_integer_reference() {
        let repo = repo_root_from_manifest();
        let msg = check(&repo).unwrap();
        assert!(msg.contains("tok-check:"), "{msg}");
        assert!(msg.contains("synthetic BPE"), "{msg}");
    }
}
