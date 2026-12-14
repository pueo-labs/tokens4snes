//! Pin the host vocabulary, build sparse integer merge tables, and verify every cart ID.
use crate::{
    audit, convert,
    cpu::{Cpu, RunOptions},
    emu, macbench,
    ref_model::Tokenizer,
    scratch::Scratch,
    sfc,
};
use std::{collections::HashMap, fs, path::Path};

const MARKER: &[u8] = b"TOKENS4SNES-BPE512\0";
const ASCII: usize = 6 + 254;
const UNICODE: usize = ASCII + 256;
const STARTS: usize = UNICODE + 513 * 8;
const PAIRS: usize = STARTS + 513 * 2;
const SIZE: usize = PAIRS + 16384;

fn word(buf: &mut [u8], offset: usize, value: usize) {
    buf[offset..offset + 2].copy_from_slice(&(value as u16).to_le_bytes());
}

fn tables(tok: &Tokenizer) -> Result<Vec<u8>, String> {
    if tok.vocab.len() != 512
        || tok.scores.len() != 512
        || tok.scores.iter().any(|s| !s.is_finite())
    {
        return Err("expected 512 pieces with finite scores".into());
    }
    let mut out = vec![0; SIZE];
    let ids: HashMap<&[u8], usize> = tok
        .vocab
        .iter()
        .enumerate()
        .map(|(i, v)| (v.as_slice(), i))
        .collect();
    word(&mut out, 2, *ids.get(&b" "[..]).unwrap_or(&512));
    for b in 0..128u8 {
        word(
            &mut out,
            ASCII + 2 * usize::from(b),
            ids.get(&[b][..]).copied().unwrap_or(usize::from(b) + 3),
        );
    }
    let mut cursor = UNICODE;
    for (i, p) in tok.vocab.iter().enumerate() {
        if ids[p.as_slice()] != i
            || p.len() < 2
            || !std::str::from_utf8(p).is_ok_and(|s| s.chars().count() == 1)
        {
            continue;
        }
        word(&mut out, cursor, p.len());
        out[cursor + 2..cursor + 2 + p.len()].copy_from_slice(p);
        word(&mut out, cursor + 6, i);
        cursor += 8;
    }
    let mut scores = tok.scores.clone();
    scores.sort_by(|a, b| a.partial_cmp(b).unwrap());
    scores.dedup();
    let mut offset = 0;
    let mut joined = Vec::new();
    for (left, p) in tok.vocab.iter().enumerate() {
        word(&mut out, STARTS + 2 * left, offset);
        for (right, q) in tok.vocab.iter().enumerate() {
            joined.clear();
            joined.extend_from_slice(p);
            joined.extend_from_slice(q);
            let Some(&id) = ids.get(joined.as_slice()) else {
                continue;
            };
            let score = tok.scores[id];
            if score <= -1e10 {
                continue;
            }
            if PAIRS + offset + 6 > SIZE {
                return Err("sparse pair directory exceeds cartridge capacity".into());
            }
            let rank = 1 + scores.partition_point(|s| *s < score);
            for (i, value) in [right, id, rank].into_iter().enumerate() {
                word(&mut out, PAIRS + offset + i * 2, value);
            }
            offset += 6;
        }
    }
    word(&mut out, STARTS + 1024, offset);
    Ok(out)
}

fn template(repo: &Path) -> Result<Vec<u8>, String> {
    let temp = Scratch::new("tok512")?;
    let obj = temp.path().join("tok.o");
    let linked = temp.path().join("tok.sfc");
    let path = |p: &Path| p.to_str().map(String::from).ok_or("non-UTF8 build path");
    macbench::run_tool(
        &audit::find_tool("ca65")?,
        &[
            "--cpu",
            "65816",
            "-o",
            &path(&obj)?,
            &path(&repo.join("src/bench_tok512.s"))?,
        ],
    )?;
    macbench::run_tool(
        &audit::find_tool("ld65")?,
        &[
            "-C",
            &path(&repo.join("cfg/lorom32.cfg"))?,
            "-o",
            &path(&linked)?,
            &path(&obj)?,
        ],
    )?;
    fs::read(linked).map_err(|e| e.to_string())
}

fn image(
    mut rom: Vec<u8>,
    mut data: Vec<u8>,
    text: &str,
    bos: bool,
    eos: bool,
) -> Result<Vec<u8>, String> {
    if text.len() > 252 {
        return Err("prompt exceeds 252 UTF-8 bytes".into());
    }
    word(&mut data, 0, usize::from(bos) + 2 * usize::from(eos));
    word(&mut data, 4, text.len());
    data[6..6 + text.len()].copy_from_slice(text.as_bytes());
    let start = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing tokenizer directory")?
        + MARKER.len();
    rom.get_mut(start..start + SIZE)
        .ok_or("truncated tokenizer ROM")?
        .copy_from_slice(&data);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::inspect(&rom)?;
    Ok(rom)
}

pub(crate) fn live_image(repo: &Path, tok: &Tokenizer, wide: bool, chat_limit: Option<&str>) -> Result<Vec<u8>, String> {
    let defs = if let Some(limit) = chat_limit {
        &["TERMINAL_INPUT", "WIDE_DRAFT", "CHAT_V1",limit][..]
    } else if wide { &["TERMINAL_INPUT", "WIDE_DRAFT"][..] } else { &["TERMINAL_INPUT"][..] };
    let rom = crate::rombuild::diagnostic(repo, "bench_tok512.s", defs, MARKER)?;
    image(rom, tables(tok)?, "", true, false)
}

fn verify(w: &[u8], ids: &[usize]) -> Result<(), String> {
    let get = |i| -> Result<usize, String> {
        let bytes = w.get(i..i + 2).ok_or("missing tokenizer WRAM")?;
        Ok(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
    };
    if get(0x10)? != 1 || get(0x12)? != 0 || get(0x20)? != 2 * ids.len() {
        return Err("tokenizer status or count disagrees with reference".into());
    }
    for (i, &expected) in ids.iter().enumerate() {
        let got = get(0x400 + 2 * i)?;
        if got != expected {
            return Err(format!("tokenizer id {i}: cart {got}, host {expected}"));
        }
    }
    Ok(())
}

fn run(rom: &[u8], ids: &[usize]) -> Result<(), String> {
    let cpu = Cpu::run(
        rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    verify(&cpu.wram, ids)
}

pub fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let text = crate::flag_value(args, "--text").ok_or("tokenize requires --text")?;
    let path =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let raw = sfc::read_capped(&path, convert::TOK_READ_CAP)?;
    if sfc::sha256_hex(&raw) != sfc::EXPECTED_TOK_SHA256 {
        return Err("tokenizer digest disagrees with pin".into());
    }
    let tok = Tokenizer::from_bytes(&raw)?;
    let bos = !args.iter().any(|arg| arg == "--no-bos");
    let eos = args.iter().any(|arg| arg == "--eos");
    let rom = image(template(repo)?, tables(&tok)?, &text, bos, eos)?;
    let ids = tok.encode(&text, bos, eos);
    run(&rom, &ids)?;
    let mut cores = vec!["65816"];
    if args.iter().any(|arg| arg == "--emu") {
        for &(name, path) in emu::CORES {
            if !Path::new(path).is_file() {
                continue;
            }
            let got = emu::run_core(Path::new(path), &rom, 0x10, 1, 600, name == "snes9x")?;
            if got.wram.is_empty() {
                continue;
            }
            verify(&got.wram, &ids)?;
            cores.push(name);
        }
        if cores.len() == 1 {
            return Err("no emulator returned tokenizer WRAM".into());
        }
    }
    Ok(format!(
        "{} matched {} reference IDs: {ids:?}",
        cores.join(", "),
        ids.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_full_width_ids() {
        let mut vocab: Vec<_> = (0..512).map(|i| format!("<{i}>").into_bytes()).collect();
        for (i, s) in [
            (270, " "),
            (410, "a"),
            (411, "b"),
            (412, "c"),
            (490, "ab"),
            (491, "bc"),
            (510, "é"),
            (511, "ab"),
        ] {
            vocab[i] = s.as_bytes().to_vec();
        }
        let tok = Tokenizer {
            vocab,
            scores: vec![-3.; 512],
        };
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let base = template(&repo).unwrap();
        let data = tables(&tok).unwrap();
        for (s, b, e) in [
            ("", true, true),
            ("", false, false),
            ("abcé\u{1f989}", true, true),
            (" a", false, true),
            ("b", false, false),
        ] {
            let rom = image(base.clone(), data.clone(), s, b, e).unwrap();
            let ids = tok.encode(s, b, e);
            if s == "abcé\u{1f989}" {
                assert_eq!(ids, vec![1, 270, 511, 412, 510, 243, 162, 169, 140, 2]);
            }
            run(&rom, &ids).unwrap();
        }
        let mut oversized = image(base.clone(), data.clone(), "", true, true).unwrap();
        let start = oversized
            .windows(MARKER.len())
            .position(|w| w == MARKER)
            .unwrap()
            + MARKER.len();
        word(&mut oversized, start + 4, 253);
        sfc::fix_lorom_checksum(&mut oversized).unwrap();
        let cpu = Cpu::run(
            &oversized,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        assert_eq!(&cpu.wram[0x10..0x14], &[1, 0, 1, 0]);
        assert_eq!(&cpu.wram[0x20..0x22], &[0, 0]);
        assert!(image(base, data, &"a".repeat(253), true, true).is_err());
    }
}
