//! Pinned ByteLevel BPE on an explicitly supported Unicode repertoire.
use super::{TOKENIZER, pinned};
use crate::sfc;
use std::{collections::HashMap, path::Path};

const SPECIAL: [&str; 3] = ["<s>", "</s>", "<|im_start|>"];
const EXTRA: [&str; 8] = [
    "'s 't 're 've 'm 'll 'd 'S 'RE",
    "  \t  a\r\n\t  ",
    "<s></s><|im_start|><s>",
    "a<s>b</s>C<|im_start|>7",
    "caf\u{e9} e\u{301} \u{be} \u{b2} 123",
    "\u{ab}\u{732b}\u{bb} \u{65e5}\u{672c}\u{8a9e}\u{2026}\u{1f642}",
    "\u{a3} \u{20ac} \u{2122} \u{2014} \u{2013} \u{201c}quoted\u{201d}",
    "",
];
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Space,
    Letter,
    Number,
    Other,
}

fn kind(c: char) -> Result<Kind, String> {
    Ok(match c {
        '\u{9}'..='\u{d}' | ' ' | '\u{85}' | '\u{a0}' => Kind::Space,
        'a'..='z'
        | 'A'..='Z'
        | '\u{aa}'
        | '\u{b5}'
        | '\u{ba}'
        | '\u{c0}'..='\u{d6}'
        | '\u{d8}'..='\u{f6}'
        | '\u{f8}'..='\u{ff}'
        | '\u{732b}'
        | '\u{65e5}'
        | '\u{672c}'
        | '\u{8a9e}' => Kind::Letter,
        '0'..='9' | '\u{b2}' | '\u{b3}' | '\u{b9}' | '\u{bc}'..='\u{be}' => Kind::Number,
        '\0'..='\u{ff}'
        | '\u{301}'
        | '\u{2013}'
        | '\u{2014}'
        | '\u{201c}'
        | '\u{201d}'
        | '\u{2026}'
        | '\u{20ac}'
        | '\u{2122}'
        | '\u{1f642}' => Kind::Other,
        _ => {
            return Err(format!(
                "unsupported Qwen2 pretokenizer code point U+{:04X}",
                u32::from(c)
            ));
        }
    })
}

fn json_symbol(line: &str) -> Result<String, String> {
    let inner = line
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or("bad pinned BPE string")?;
    let mut chars = inner.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(v @ ('"' | '\\')) => out.push(v),
                _ => return Err("unexpected pinned BPE escape".into()),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

pub(super) struct Tokenizer {
    byte_ids: [u16; 256],
    merges: HashMap<(u16, u16), u16>,
    bytes: Vec<Vec<u8>>,
}
impl Tokenizer {
    pub(super) fn load(dir: &Path) -> Result<Self, String> {
        let data = pinned(dir, "tokenizer.json", TOKENIZER, 512 * 1024)?;
        let text = std::str::from_utf8(&data).map_err(|_| "invalid tokenizer JSON")?;
        let (_, body) = text
            .split_once("    \"vocab\": {\n")
            .ok_or("missing pinned vocab")?;
        let (vocab, tail) = body
            .split_once("    },\n    \"merges\": [\n")
            .ok_or("missing pinned merges")?;
        let mut symbols = HashMap::new();
        for (id, line) in vocab.lines().enumerate() {
            let (word, n) = line
                .trim()
                .trim_end_matches(',')
                .rsplit_once(": ")
                .ok_or("bad pinned vocab entry")?;
            if n.parse::<usize>() != Ok(id)
                || symbols.insert(json_symbol(word)?, id as u16).is_some()
            {
                return Err("unexpected pinned vocab index".into());
            }
        }
        if symbols.len() != 1000 {
            return Err("incomplete pinned vocab".into());
        }
        let mut bytes = vec![Vec::new(); 1000];
        let mut byte_ids = [0; 256];
        let mut next = 256u32;
        for b in 0..=255u8 {
            let glyph = if matches!(b,33..=126|161..=172|174..=255) {
                char::from(b)
            } else {
                let c = char::from_u32(next).unwrap();
                next += 1;
                c
            };
            let id = *symbols
                .get(&glyph.to_string())
                .ok_or("missing byte alphabet entry")?;
            byte_ids[usize::from(b)] = id;
            bytes[usize::from(id)].push(b);
        }
        let mut merges = HashMap::new();
        let rows: Vec<_> = tail
            .lines()
            .map(str::trim)
            .filter(|s| s.starts_with('"'))
            .collect();
        let (pairs, remainder) = rows.as_chunks::<2>();
        if pairs.len() != 744 || !remainder.is_empty() {
            return Err("incomplete pinned merges".into());
        }
        for (rank, &[a, b]) in pairs.iter().enumerate() {
            let a = json_symbol(a.trim_end_matches(','))?;
            let b = json_symbol(b)?;
            let id = (rank + 256) as u16;
            let left = symbols
                .get(&a)
                .copied()
                .ok_or("missing left merge symbol")?;
            let right = symbols
                .get(&b)
                .copied()
                .ok_or("missing right merge symbol")?;
            if left >= id
                || right >= id
                || symbols.get(&(a + &b)) != Some(&id)
                || merges.insert((left, right), id).is_some()
            {
                return Err("invalid pinned BPE merge rank".into());
            }
            bytes[usize::from(id)] = [
                bytes[usize::from(left)].as_slice(),
                bytes[usize::from(right)].as_slice(),
            ]
            .concat();
        }
        Ok(Self {
            byte_ids,
            merges,
            bytes,
        })
    }

    fn piece(&self, s: &str, out: &mut Vec<u16>) {
        let mut ids: Vec<_> = s.bytes().map(|b| self.byte_ids[usize::from(b)]).collect();
        while let Some((result, at)) = ids
            .windows(2)
            .enumerate()
            .filter_map(|(i, p)| self.merges.get(&(p[0], p[1])).map(|&id| (id, i)))
            .min()
        {
            ids[at] = result;
            ids.remove(at + 1);
        }
        out.extend(ids);
    }

    fn plain(&self, text: &str, out: &mut Vec<u16>) -> Result<(), String> {
        let chars = text
            .char_indices()
            .map(|(at, c)| Ok((at, c, kind(c)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let mut i = 0;
        while i < chars.len() {
            let start = chars[i].0;
            let tail = &text[start..];
            if let Some(s) = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"]
                .iter()
                .find(|s| tail.starts_with(**s))
            {
                self.piece(&tail[..s.len()], out);
                i += s.len();
                continue;
            }
            let from = i;
            if chars[i].1 == ' ' && chars.get(i + 1).is_some_and(|c| c.2 != Kind::Space) {
                i += 1;
            }
            let class = chars[i].2;
            i += 1;
            while i < chars.len() && chars[i].2 == class {
                i += 1;
            }
            if class == Kind::Space && i < chars.len() && i - from > 1 {
                i -= 1;
            }
            let end = chars.get(i).map_or(text.len(), |c| c.0);
            self.piece(&text[start..end], out);
        }
        Ok(())
    }

    pub(super) fn encode(&self, mut text: &str) -> Result<Vec<u16>, String> {
        if text.len() > 8192 {
            return Err("Qwen2 study input exceeds 8192 bytes".into());
        }
        let mut ids = Vec::new();
        while let Some((at, id)) = SPECIAL
            .iter()
            .enumerate()
            .filter_map(|(i, s)| text.find(s).map(|at| (at, i)))
            .min()
        {
            self.plain(&text[..at], &mut ids)?;
            ids.push(1000 + id as u16);
            text = &text[at + SPECIAL[id].len()..];
        }
        self.plain(text, &mut ids)?;
        Ok(ids)
    }

    fn decode(&self, ids: &[u16], skip_special: bool) -> Result<String, String> {
        let mut bytes = Vec::new();
        for &id in ids {
            if let Some(raw) = self.bytes.get(usize::from(id)) {
                bytes.extend(raw);
            } else if let Some(s) = SPECIAL.get(usize::from(id) - 1000) {
                if !skip_special {
                    bytes.extend(s.as_bytes());
                }
            } else {
                return Err(format!("Qwen2 ID {id} has no tokenizer entry"));
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn digest(tok: &Tokenizer, records: &[&str]) -> Result<(usize, String), String> {
    let mut encoded = Vec::new();
    let mut total = 0;
    for row in records {
        let ids = tok.encode(row)?;
        if tok.decode(&ids, false)? != *row {
            return Err("Qwen2 UTF-8 round trip differs".into());
        }
        total += ids.len();
        encoded.extend((ids.len() as u32).to_le_bytes());
        for id in ids {
            encoded.extend(id.to_le_bytes());
        }
    }
    Ok((total, sfc::sha256_hex(&encoded)))
}

pub(crate) fn study(dir: &Path, args: &[String]) -> Result<String, String> {
    use std::fmt::Write;
    let sweep = args.iter().any(|a| a == "--sweep");
    let packed_kv = sweep || args.iter().any(|a| a == "--packed-kv");
    let weight_only = packed_kv || args.iter().any(|a| a == "--weight-only");
    if weight_only && crate::flag_path(args, "--corpus").is_none() {
        return Err("weight and KV studies require --corpus".into());
    }
    let tok = Tokenizer::load(dir)?;
    if let Some(file) = crate::flag_path(args, "--long-context") {
        if crate::flag_path(args, "--corpus").is_some() || weight_only {
            return Err("choose one Qwen corpus study per invocation".into());
        }
        return super::forward::window::study(dir, &tok, &file);
    }
    let generated: Vec<_> = (0..=255u8)
        .map(|b| {
            let c = char::from(b);
            format!("a{c}2 {c}!{c}  {c}z")
        })
        .collect();
    let rows: Vec<_> = generated.iter().map(String::as_str).chain(EXTRA).collect();
    let (n, hash) = digest(&tok, &rows)?;
    if n != 3345 || hash != "0b33eeacfee90f66e05627434118e9fa45f14430f608caf606ab499bb240d1d7" {
        return Err(format!(
            "Qwen2 directed upstream IDs differ: {n} tokens, {hash}"
        ));
    }
    if tok.encode("<s></s><|im_start|>")? != [1000, 1001, 1002]
        || !tok.decode(&[1002, 1000, 1001], true)?.is_empty()
        || tok.decode(&[187, 187], false)? != "\u{fffd}\u{fffd}"
        || tok.decode(&[1003], false).is_ok()
    {
        return Err("Qwen2 special or unassigned ID semantics differ".into());
    }
    let mut report = format!(
        "Pinned ByteLevel BPE: all 264 directed UTF-8 fixtures match upstream, {n} IDs, SHA-256 {hash}."
    );
    if let Some(text) = crate::flag_value(args, "--text") {
        let ids = tok.encode(&text)?;
        writeln!(report).unwrap();
        write!(
            report,
            "Text {text:?}: IDs {ids:?}, decoded {:?}.",
            tok.decode(&ids, false)?
        )
        .unwrap();
    }
    if let Some(file) = crate::flag_path(args, "--corpus") {
        let raw = sfc::read_capped(&file, 20_000_000)?;
        let records = crate::corpus_eval::stories(&raw)?;
        let (n, hash) = digest(&tok, &records)?;
        if n != 45172 || hash != "9de7c7bbe8ec52f8b27fbb568963773c53e234b2e7158a1e5d227a2d3d3422f7"
        {
            return Err(format!(
                "Qwen2 held-out upstream IDs differ: {n} tokens, {hash}"
            ));
        }
        write!(report,"\nAll 300 published excerpts round-trip and match upstream IDs: {n} tokens, {} UTF-8 bytes, SHA-256 {hash}.",records.iter().map(|s|s.len()).sum::<usize>()).unwrap();
        let eval = super::forward::corpus_quality(dir, &tok, &records, weight_only, packed_kv, sweep)?;
        write!(report, "\n{eval}").unwrap();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_letter_numeric_and_space_properties_in_the_approved_repertoire() {
        for c in ['\u{aa}', '\u{b5}', '\u{65e5}'] {
            assert!(kind(c).unwrap() == Kind::Letter);
        }
        for c in ['\u{b9}', '\u{bc}', '3'] {
            assert!(kind(c).unwrap() == Kind::Number);
        }
        for c in ['\u{b}', '\u{85}', '\u{a0}'] {
            assert!(kind(c).unwrap() == Kind::Space);
        }
        assert!(kind('\u{301}').unwrap() == Kind::Other);
        assert!(kind('\u{d55c}').is_err());
    }
}
