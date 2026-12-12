//! Host-only tokenizer study: train a 512-piece byte-level BPE in the
//! llama2.c tokenizer format and measure bytes per token on held-out text.
//!
//! The output keeps the tok512 layout: ID 0 `<unk>`, 1 BOS, 2 EOS, IDs
//! 3..=258 the byte-fallback pieces `<0xNN>`, then the learned merges in
//! training order, then the single characters. Merges score -rank, so the
//! score-ordered encoder in `tok.rs` replays the training order. Every
//! document is trained with the encoder's leading space, and a word starts
//! at every space or newline, so a piece holds a space or newline only as
//! its first byte. Nothing here touches the cartridge, which keeps tok512.

use crate::flag;
use crate::tok::Tokenizer;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{Read, Seek, SeekFrom};

const VOCAB: usize = 512;
/// `<unk>`, BOS, EOS and the 256 byte-fallback pieces.
const FIXED: usize = 259;
/// Evenly spaced windows read from a file larger than `--max-bytes`.
const WINDOWS: u64 = 64;
const MARK: &[u8] = b"<|endoftext|>";

/// Every value after each `name`, up to the next `--` flag.
fn values(args: &[String], name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            i += 1;
            while i < args.len() && !args[i].starts_with("--") {
                out.push(args[i].clone());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// A whole file if it fits in `max` bytes, otherwise `WINDOWS` evenly
/// spaced windows of `max / WINDOWS` bytes, each cut to whole documents.
fn sample(path: &str, max: Option<u64>) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let Some(max) = max.filter(|&m| m < len) else {
        let mut raw = Vec::new();
        f.read_to_end(&mut raw).map_err(|e| format!("read {path}: {e}"))?;
        return String::from_utf8(raw).map_err(|_| format!("{path} needs UTF-8"));
    };
    let size = max / WINDOWS;
    let mut out = String::new();
    for w in 0..WINDOWS {
        let start = len / WINDOWS * w;
        f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        (&mut f).take(size).read_to_end(&mut buf).map_err(|e| format!("read {path}: {e}"))?;
        let s = if w == 0 { Some(0) } else { find(&buf, MARK).map(|p| p + MARK.len()) };
        let (Some(s), Some(e)) = (s, rfind(&buf, MARK).map(|p| p + MARK.len())) else { continue };
        if s < e {
            out.push_str(std::str::from_utf8(&buf[s..e]).map_err(|_| format!("{path} needs UTF-8"))?);
        }
    }
    Ok(out)
}

/// Documents and their split bucket, by the corpus rule: text split on
/// `<|endoftext|>` and trimmed, bucket sha256(text)[0..2] mod 100 (0 dev,
/// 1 test), or the family bucket for generated `<|family:K|>` documents.
fn documents(text: &str) -> Vec<(&str, u16)> {
    text.split("<|endoftext|>")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| match t.strip_prefix("<|family:").and_then(|r| r.split_once("|>")) {
            Some((k, rest)) => (rest.trim(), crate::corpus::family_bucket(k)),
            None => {
                let d = Sha256::digest(t.as_bytes());
                (t, u16::from_be_bytes([d[0], d[1]]) % 100)
            }
        })
        .collect()
}

/// Console chat: any line that starts a `User:` or `Bot:` turn.
fn is_chat(doc: &str) -> bool {
    doc.lines().any(|l| l.starts_with("User:") || l.starts_with("Bot:"))
}

/// Call `f` on each word: a new word starts at every space or newline.
fn for_words<'a>(doc: &'a str, mut f: impl FnMut(&'a str)) {
    let mut start = 0;
    for (i, c) in doc.char_indices() {
        if i > start && (c == ' ' || c == '\n') {
            f(&doc[start..i]);
            start = i;
        }
    }
    if start < doc.len() {
        f(&doc[start..]);
    }
}

fn reserved() -> HashSet<Vec<u8>> {
    let mut set: HashSet<Vec<u8>> =
        [b"<unk>".to_vec(), b"\n<s>\n".to_vec(), b"\n</s>\n".to_vec()].into_iter().collect();
    for b in 0..=255u8 {
        set.insert(format!("<0x{b:02X}>").into_bytes());
    }
    set
}

/// Train a 512-piece tokenizer on `docs`. Characters are kept, most
/// frequent first, until they cover `coverage` of all characters; the rest
/// use byte fallback. Merges fill the remaining slots, highest pair count
/// first, ties to the smallest pair of piece numbers. Returns the file and
/// a short report.
pub fn build(docs: &[&str], coverage: f64) -> Result<(Vec<u8>, String), String> {
    // Word counts; the flag marks a document's first word, which gets the
    // encoder's leading space.
    let mut counts: HashMap<(bool, &str), u64> = HashMap::new();
    for d in docs {
        let mut first = true;
        for_words(d, |w| {
            *counts.entry((first, w)).or_insert(0) += 1;
            first = false;
        });
    }
    let mut chars: HashMap<char, u64> = HashMap::new();
    for (&(first, w), &c) in &counts {
        if first {
            *chars.entry(' ').or_insert(0) += c;
        }
        for ch in w.chars() {
            *chars.entry(ch).or_insert(0) += c;
        }
    }
    let total: u64 = chars.values().sum();
    let mut ranked: Vec<(char, u64)> = chars.into_iter().collect();
    ranked.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
    let mut kept: Vec<char> = Vec::new();
    let mut covered = 0u64;
    for &(ch, c) in &ranked {
        if (covered as f64) >= coverage * total as f64 || kept.len() + 1 >= VOCAB - FIXED {
            break;
        }
        kept.push(ch);
        covered += c;
    }
    if !kept.contains(&' ') {
        kept.pop();
        kept.push(' ');
    }
    let mut pieces: Vec<Vec<u8>> = kept.iter().map(|c| c.to_string().into_bytes()).collect();
    let mut index: HashMap<Vec<u8>, u32> =
        pieces.iter().enumerate().map(|(i, p)| (p.clone(), i as u32)).collect();
    let char_id: HashMap<char, u32> = kept.iter().enumerate().map(|(i, &c)| (c, i as u32)).collect();

    // Segments between byte-fallback characters; merges never cross one.
    let mut segs: HashMap<Vec<u32>, u64> = HashMap::new();
    for (&(first, w), &c) in &counts {
        let mut cur: Vec<u32> = if first { vec![char_id[&' ']] } else { Vec::new() };
        for ch in w.chars() {
            match char_id.get(&ch) {
                Some(&id) => cur.push(id),
                None => {
                    if cur.len() > 1 {
                        *segs.entry(std::mem::take(&mut cur)).or_insert(0) += c;
                    }
                    cur.clear();
                }
            }
        }
        if cur.len() > 1 {
            *segs.entry(cur).or_insert(0) += c;
        }
    }
    let mut words: Vec<(Vec<u32>, u64)> = segs.into_iter().collect();
    words.sort();

    let mut pair_count: HashMap<(u32, u32), u64> = HashMap::new();
    let mut seen: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (wi, (w, c)) in words.iter().enumerate() {
        for p in w.windows(2) {
            *pair_count.entry((p[0], p[1])).or_insert(0) += c;
            seen.entry((p[0], p[1])).or_default().push(wi as u32);
        }
    }
    let reserved = reserved();
    let mut banned: HashSet<(u32, u32)> = HashSet::new();
    let mut merges: Vec<u32> = Vec::new();
    while FIXED + kept.len() + merges.len() < VOCAB {
        let best = pair_count
            .iter()
            .filter(|(p, c)| **c > 0 && !banned.contains(p))
            .max_by(|x, y| x.1.cmp(y.1).then(y.0.cmp(x.0)))
            .map(|(&p, _)| p);
        let Some((a, b)) = best else {
            return Err(format!("ran out of pairs after {} merges; give more text", merges.len()));
        };
        let mut product = pieces[a as usize].clone();
        product.extend_from_slice(&pieces[b as usize]);
        if reserved.contains(&product) {
            banned.insert((a, b));
            continue;
        }
        let id = match index.get(&product) {
            Some(&id) => id,
            None => {
                let id = pieces.len() as u32;
                index.insert(product.clone(), id);
                pieces.push(product);
                merges.push(id);
                id
            }
        };
        let mut list = seen.remove(&(a, b)).unwrap_or_default();
        list.sort_unstable();
        list.dedup();
        for wi in list {
            let (w, c) = &mut words[wi as usize];
            if !w.windows(2).any(|p| p == [a, b]) {
                continue;
            }
            for p in w.windows(2) {
                *pair_count.get_mut(&(p[0], p[1])).unwrap() -= *c;
            }
            let mut merged = Vec::with_capacity(w.len());
            let mut i = 0;
            while i < w.len() {
                if i + 1 < w.len() && w[i] == a && w[i + 1] == b {
                    merged.push(id);
                    i += 2;
                } else {
                    merged.push(w[i]);
                    i += 1;
                }
            }
            for p in merged.windows(2) {
                *pair_count.entry((p[0], p[1])).or_insert(0) += *c;
                if p[0] == id || p[1] == id {
                    seen.entry((p[0], p[1])).or_default().push(wi);
                }
            }
            *w = merged;
        }
    }

    // File: specials, byte fallback, merges by rank, then characters.
    let mut table: Vec<(f32, Vec<u8>)> = vec![
        (0.0, b"<unk>".to_vec()),
        (0.0, b"\n<s>\n".to_vec()),
        (0.0, b"\n</s>\n".to_vec()),
    ];
    for b in 0..=255u8 {
        table.push((0.0, format!("<0x{b:02X}>").into_bytes()));
    }
    for (rank, &m) in merges.iter().enumerate() {
        table.push((-(rank as f32), pieces[m as usize].clone()));
    }
    for (k, ch) in kept.iter().enumerate() {
        table.push((-((merges.len() + k) as f32), ch.to_string().into_bytes()));
    }
    debug_assert_eq!(table.len(), VOCAB);
    let max_len = table.iter().map(|(_, p)| p.len()).max().unwrap_or(0) as i32;
    let mut raw = max_len.to_le_bytes().to_vec();
    for (score, p) in &table {
        raw.extend_from_slice(&score.to_le_bytes());
        raw.extend_from_slice(&(p.len() as i32).to_le_bytes());
        raw.extend_from_slice(p);
    }
    let ascii = kept.iter().filter(|c| c.is_ascii()).count();
    let mut report = format!(
        "{} characters ({} ASCII) cover {:.5} of {} characters; {} merges; max piece {} bytes\nfirst merges:",
        kept.len(),
        ascii,
        covered as f64 / total.max(1) as f64,
        total,
        merges.len(),
        max_len
    );
    for &m in merges.iter().take(24) {
        write!(report, " {:?}", String::from_utf8_lossy(&pieces[m as usize])).unwrap();
    }
    report.push('\n');
    Ok((raw, report))
}

/// `tok-train --input FILE... --vocab 512 --out new.bin [--max-bytes N]
/// [--coverage 0.9999]`. Trains on the train bucket only: dev and test
/// documents (buckets 0 and 1) are never seen.
pub fn train(args: &[String]) -> Result<String, String> {
    let inputs = values(args, "--input");
    if inputs.is_empty() {
        return Err("missing --input".into());
    }
    let vocab: usize = flag(args, "--vocab").map_or(Ok(VOCAB), |v| v.parse().map_err(|_| "bad --vocab"))?;
    if vocab != VOCAB {
        return Err("--vocab must be 512: the host and cartridge loaders read exactly 512 pieces".into());
    }
    let out = flag(args, "--out").ok_or("missing --out")?;
    let max: Option<u64> = flag(args, "--max-bytes").map(|v| v.parse().map_err(|_| "bad --max-bytes")).transpose()?;
    let coverage: f64 = flag(args, "--coverage").map_or(Ok(0.9999), |v| v.parse().map_err(|_| "bad --coverage"))?;
    let texts: Vec<String> = inputs.iter().map(|p| sample(p, max)).collect::<Result<_, _>>()?;
    let mut docs = Vec::new();
    let (mut held, mut bytes) = (0usize, 0usize);
    let mut summary = String::new();
    for (path, text) in inputs.iter().zip(&texts) {
        let all = documents(text);
        let before = docs.len();
        for (d, bucket) in all {
            if bucket <= 1 {
                held += 1;
            } else {
                bytes += d.len();
                docs.push(d);
            }
        }
        writeln!(summary, "{path}: {} training documents", docs.len() - before).unwrap();
    }
    let (raw, report) = build(&docs, coverage)?;
    Tokenizer::from_bytes(&raw)?;
    crate::write_new(&out, &raw)?;
    Ok(format!(
        "{summary}{} training documents, {bytes} bytes; {held} dev and test documents left out\n{report}wrote {out}, SHA-256 {}",
        docs.len(),
        crate::ckpt::sha256_hex(&raw)
    ))
}

/// How the 512 slots are spent: specials, byte fallback, single
/// characters, and multi-character pieces.
fn slots(tok: &Tokenizer) -> String {
    let (mut single, mut single_ascii, mut multi, mut lead) = (0, 0, 0, 0);
    for p in &tok.vocab[FIXED..] {
        match std::str::from_utf8(p).map(|s| s.chars().count()) {
            Ok(1) => {
                single += 1;
                single_ascii += usize::from(p.len() == 1);
            }
            _ => {
                multi += 1;
                lead += usize::from(p[0] == b' ' || p[0] == b'\n');
            }
        }
    }
    format!(
        "slots: 3 special, 256 byte fallback, {single} single characters ({single_ascii} ASCII), {multi} multi-character pieces ({lead} start with a space or newline)"
    )
}

#[derive(Default, Clone, Copy)]
struct Tally {
    docs: usize,
    bytes: usize,
    tokens: usize,
    fallback: usize,
}

impl Tally {
    fn add(&mut self, bytes: usize, ids: &[u16]) {
        self.docs += 1;
        self.bytes += bytes;
        self.tokens += ids.len();
        self.fallback += ids.iter().filter(|&&t| (3..=258).contains(&t)).count();
    }
}

/// `tok-eval --tokenizer A.bin [B.bin...] --input FILE... [--max-bytes N]`.
/// Bytes per token on the test bucket only, split into console chat and
/// prose, plus `reply`: each `Bot:` turn encoded alone, the text the
/// console generates. Tokens exclude BOS and EOS; bytes are the text's
/// UTF-8 bytes. Every text must decode back to itself.
pub fn eval(args: &[String]) -> Result<String, String> {
    let paths = values(args, "--tokenizer");
    let inputs = values(args, "--input");
    if paths.is_empty() || inputs.is_empty() {
        return Err("usage: tok-eval --tokenizer A.bin [B.bin...] --input FILE... [--max-bytes N]".into());
    }
    let max: Option<u64> = flag(args, "--max-bytes").map(|v| v.parse().map_err(|_| "bad --max-bytes")).transpose()?;
    let mut toks = Vec::new();
    let mut out = String::new();
    for p in &paths {
        let raw = std::fs::read(p).map_err(|e| format!("read {p}: {e}"))?;
        let tok = Tokenizer::from_bytes(&raw)?;
        writeln!(out, "{p}: SHA-256 {}; {}", crate::ckpt::sha256_hex(&raw), slots(&tok)).unwrap();
        toks.push(tok);
    }
    writeln!(out, "input\tclass\tdocs\tbytes\ttokenizer\ttokens\tbytes/token\tfallback tokens").unwrap();
    for input in &inputs {
        let text = sample(input, max)?;
        let held: Vec<&str> = documents(&text).into_iter().filter(|&(_, b)| b == 1).map(|(d, _)| d).collect();
        let results: Vec<Result<[Tally; 4], String>> = std::thread::scope(|s| {
            let handles: Vec<_> = toks
                .iter()
                .map(|tok| {
                    let held = &held;
                    s.spawn(move || {
                        let mut t = [Tally::default(); 4];
                        let encode = |text: &str| {
                            let ids = tok.encode(text, false, false);
                            let back = tok.decode(&ids);
                            if back.first() != Some(&b' ') || &back[1..] != text.as_bytes() {
                                return Err("a held-out document does not decode back to itself".to_string());
                            }
                            Ok(ids)
                        };
                        for d in held {
                            let ids = encode(d)?;
                            let chat = is_chat(d);
                            t[usize::from(chat)].add(d.len(), &ids);
                            t[2].add(d.len(), &ids);
                            // The text the console generates: each `Bot:` turn after its label.
                            for reply in d.lines().filter_map(|l| l.strip_prefix("Bot:")).map(str::trim) {
                                if !reply.is_empty() {
                                    t[3].add(reply.len(), &encode(reply)?);
                                }
                            }
                        }
                        Ok(t)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (ti, r) in results.into_iter().enumerate() {
            let t = r?;
            for (class, x) in ["prose", "chat", "all", "reply"].iter().zip(t) {
                if x.docs == 0 {
                    continue;
                }
                writeln!(
                    out,
                    "{input}\t{class}\t{}\t{}\t{}\t{}\t{:.4}\t{}",
                    x.docs,
                    x.bytes,
                    paths[ti],
                    x.tokens,
                    x.bytes as f64 / x.tokens.max(1) as f64,
                    x.fallback
                )
                .unwrap();
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic English-like text with chat turns.
    fn corpus() -> String {
        let syl = ["the", "ro", "bot", "an", "sa", "id", "ing", "ed", "lo", "ve", "ma", "ri", "on", "ca", "st", "er"];
        let mut x: u32 = 12345;
        let mut next = |n: u32| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (x >> 16) % n
        };
        let mut out = String::new();
        for doc in 0..400 {
            if doc % 3 == 0 {
                out.push_str("User: ");
            }
            for _ in 0..60 {
                for _ in 0..1 + next(3) {
                    out.push_str(syl[next(syl.len() as u32) as usize]);
                }
                out.push(if next(9) == 0 { '\n' } else { ' ' });
                if next(13) == 0 {
                    out.push_str(". ");
                }
            }
            if doc % 3 == 0 {
                out.push_str("\nBot: Yes, of course.");
            }
            out.push_str("<|endoftext|>");
        }
        out
    }

    fn trained() -> Vec<u8> {
        let text = corpus();
        let docs: Vec<&str> = documents(&text).into_iter().map(|(d, _)| d).collect();
        build(&docs, 1.0).unwrap().0
    }

    #[test]
    fn vocabulary_is_exactly_512_in_the_tok512_layout() {
        let raw = trained();
        let tok = Tokenizer::from_bytes(&raw).unwrap();
        // from_bytes reads 512 pieces; the file must end right there.
        let mut pos = 4;
        let mut n = 0;
        while pos < raw.len() {
            let len = i32::from_le_bytes(raw[pos + 4..pos + 8].try_into().unwrap()) as usize;
            pos += 8 + len;
            n += 1;
        }
        assert_eq!((n, pos), (512, raw.len()));
        assert_eq!(tok.vocab.len(), 512);
        assert_eq!(tok.vocab[0], b"<unk>");
        assert_eq!(tok.vocab[1], b"\n<s>\n");
        assert_eq!(tok.vocab[2], b"\n</s>\n");
        assert_eq!(tok.vocab[3], b"<0x00>");
        assert_eq!(tok.vocab[258], b"<0xFF>");
        let distinct: HashSet<&Vec<u8>> = tok.vocab.iter().collect();
        assert_eq!(distinct.len(), 512);
    }

    #[test]
    fn training_is_deterministic() {
        assert_eq!(trained(), trained());
    }

    #[test]
    fn ascii_round_trips_with_byte_fallback() {
        let tok = Tokenizer::from_bytes(&trained()).unwrap();
        let mut text: String = (0x20u8..0x7f).map(char::from).collect();
        text.push_str("\nUser: the robot sang\tloved it.\nBot: Yes, of course.");
        let ids = tok.encode(&text, true, true);
        assert_eq!((ids[0], *ids.last().unwrap()), (1, 2));
        let back = tok.decode(&ids[1..ids.len() - 1]);
        assert_eq!(back, format!(" {text}").into_bytes());
        // Characters absent from training ('{', tab) use byte fallback.
        assert!(tok.encode("{", false, false).contains(&(u16::from(b'{') + 3)));
    }

    #[test]
    fn merges_shorten_the_training_text() {
        let tok = Tokenizer::from_bytes(&trained()).unwrap();
        let text = corpus();
        let (mut bytes, mut tokens) = (0, 0);
        for (d, _) in documents(&text) {
            bytes += d.len();
            tokens += tok.encode(d, false, false).len();
        }
        assert!(bytes > 3 * tokens, "{bytes} bytes in {tokens} tokens");
    }
}
