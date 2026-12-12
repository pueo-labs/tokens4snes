//! Assistant data: turn chat and tool-use traces (OpenAI-style `messages`
//! JSONL, as the Nemotron SFT sets ship) into short console conversations.
//!
//! Each kept conversation is plain ASCII in this shape, and fits the token
//! window with BOS and EOS:
//!
//! ```text
//! User: what is 12 times 7?
//! Call: calc(expr=12*7)
//! Result: 84
//! Bot: 12 times 7 is 84.
//! ```
//!
//! Reasoning traces are dropped: the console has no room for them. A
//! multi-turn conversation keeps its longest opening that fits and ends on a
//! Bot turn. Nothing is filtered by topic or age; only by form and length.

use crate::corpus::tokenizer;
use crate::flag;
use crate::tok::Tokenizer;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::BufRead;

/// Why a conversation was not kept. Ordered for the report.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Reject {
    Json,
    NoTurns,
    Code,
    Table,
    Link,
    NonAscii,
    TooLong,
    NotEnglish,
}

pub fn export(args: &[String]) -> Result<String, String> {
    let out = flag(args, "--out").ok_or("missing --out file")?;
    let max_tokens: usize = flag(args, "--max-tokens")
        .and_then(|v| v.parse().ok())
        .unwrap_or(256);
    let per_source: usize = flag(args, "--per-source")
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let sources: Vec<&String> = args
        .iter()
        .skip_while(|a| *a != "--sources")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .collect();
    if sources.is_empty() {
        return Err("--sources <file.jsonl>... is required".into());
    }
    let tok = tokenizer(args)?;
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let mut text = String::new();
    let mut report = String::new();
    for src in sources {
        // Parquet rows (a `messages` column) are read as JSON lines too.
        let mut lines: Box<dyn Iterator<Item = std::io::Result<String>>> = if src.ends_with(".parquet") {
            use parquet::file::reader::{FileReader, SerializedFileReader};
            let bytes = std::fs::read(src).map_err(|e| format!("read {src}: {e}"))?;
            let reader = SerializedFileReader::new(bytes::Bytes::from(bytes)).map_err(|e| e.to_string())?;
            let rows: Vec<std::io::Result<String>> = reader
                .get_row_iter(None)
                .map_err(|e| e.to_string())?
                .map(|r| r.map(|r| r.to_json_value().to_string()).map_err(std::io::Error::other))
                .collect();
            Box::new(rows.into_iter())
        } else {
            let file = std::fs::File::open(src).map_err(|e| format!("open {src}: {e}"))?;
            Box::new(std::io::BufReader::with_capacity(1 << 22, file).lines())
        };
        let (mut read, mut kept, mut tokens) = (0usize, 0usize, 0usize);
        let mut rejects: BTreeMap<Reject, usize> = BTreeMap::new();
        'outer: loop {
            let mut batch = Vec::with_capacity(8192);
            for line in lines.by_ref().take(8192) {
                batch.push(line.map_err(|e| format!("read {src}: {e}"))?);
            }
            if batch.is_empty() {
                break;
            }
            read += batch.len();
            let chunk = batch.len().div_ceil(threads).max(1);
            let done: Vec<Vec<Result<(String, usize), Reject>>> = std::thread::scope(|s| {
                let hs: Vec<_> = batch
                    .chunks(chunk)
                    .map(|part| {
                        let tok = &tok;
                        s.spawn(move || part.iter().map(|l| convert(l, tok, max_tokens)).collect())
                    })
                    .collect();
                hs.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for r in done.into_iter().flatten() {
                match r {
                    Ok((doc, n)) => {
                        text.push_str(&doc);
                        text.push_str("\n<|endoftext|>\n");
                        kept += 1;
                        tokens += n;
                        if kept >= per_source {
                            break 'outer;
                        }
                    }
                    Err(why) => *rejects.entry(why).or_default() += 1,
                }
            }
        }
        write!(report, "{src}: read {read}, kept {kept}, {tokens} tokens;").unwrap();
        for (why, n) in &rejects {
            write!(report, " {why:?} {n}").unwrap();
        }
        report.push('\n');
    }
    crate::write_new(&out, text.as_bytes())?;
    Ok(report)
}

/// Pretraining text: `text-export --out FILE [--max-bytes N] [--min-bytes 200]
/// [--licenses a,b] --sources a.parquet b.parquet ...`. Reads each row's `text`
/// and `license` columns. Documents are kept whole (the trainer cuts them into
/// windows); paragraphs that cannot be shown are dropped one by one, and code
/// blocks with them. The report counts rows, kept bytes and licenses.
pub fn text_export(args: &[String]) -> Result<String, String> {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::RowAccessor;
    use std::io::Write;
    let out = flag(args, "--out").ok_or("missing --out file")?;
    let max_bytes: usize = flag(args, "--max-bytes").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let min_bytes: usize = flag(args, "--min-bytes").and_then(|v| v.parse().ok()).unwrap_or(200);
    let allow: Option<Vec<String>> = flag(args, "--licenses").map(|l| l.split(',').map(String::from).collect());
    let sources: Vec<&String> =
        args.iter().skip_while(|a| *a != "--sources").skip(1).take_while(|a| !a.starts_with("--")).collect();
    if sources.is_empty() {
        return Err("--sources <file.parquet>... is required".into());
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&out)
        .map_err(|e| format!("create {out}: {e} (outputs are never overwritten)"))?;
    let mut w = std::io::BufWriter::with_capacity(1 << 22, file);
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let mut written = 0usize;
    let mut report = String::new();
    let mut licenses: BTreeMap<String, usize> = BTreeMap::new();
    'files: for src in sources {
        let bytes = std::fs::read(src).map_err(|e| format!("read {src}: {e}"))?;
        let reader = SerializedFileReader::new(bytes::Bytes::from(bytes)).map_err(|e| e.to_string())?;
        let schema = reader.metadata().file_metadata().schema_descr();
        let col = |name: &str| schema.columns().iter().position(|c| c.name() == name);
        let ti = col("text").ok_or(format!("{src}: no text column"))?;
        let li = col("license");
        let mut rows = Vec::new();
        for row in reader.get_row_iter(None).map_err(|e| e.to_string())? {
            let row = row.map_err(|e| e.to_string())?;
            let lic = li.and_then(|i| row.get_string(i).ok().cloned()).unwrap_or_else(|| "unknown".into());
            rows.push((row.get_string(ti).map_err(|e| e.to_string())?.clone(), lic));
        }
        let (read, mut kept, mut skipped_license, mut short) = (rows.len(), 0usize, 0usize, 0usize);
        let chunk = rows.len().div_ceil(threads).max(1);
        let cleaned: Vec<Vec<String>> = std::thread::scope(|s| {
            let hs: Vec<_> = rows
                .chunks(chunk)
                .map(|part| s.spawn(move || part.iter().map(|(t, _)| prose(t)).collect()))
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (doc, (_, lic)) in cleaned.into_iter().flatten().zip(&rows) {
            if allow.as_ref().is_some_and(|a| !a.iter().any(|x| x == lic)) {
                skipped_license += 1;
                continue;
            }
            if doc.len() < min_bytes {
                short += 1;
                continue;
            }
            w.write_all(doc.as_bytes()).and_then(|_| w.write_all(b"\n<|endoftext|>\n")).map_err(|e| e.to_string())?;
            written += doc.len();
            kept += 1;
            *licenses.entry(lic.clone()).or_default() += 1;
            if written >= max_bytes {
                writeln!(report, "{src}: read {read}, kept {kept}, short {short}, license-skipped {skipped_license} (byte budget reached)").unwrap();
                break 'files;
            }
        }
        writeln!(report, "{src}: read {read}, kept {kept}, short {short}, license-skipped {skipped_license}").unwrap();
    }
    w.flush().map_err(|e| e.to_string())?;
    write!(report, "{written} bytes kept; licenses:").unwrap();
    for (l, n) in &licenses {
        write!(report, " {l} {n}").unwrap();
    }
    Ok(report)
}

/// Long text to console prose: Markdown flattened as in `plain`, code blocks,
/// tables, links and paragraphs with unfoldable characters dropped.
pub fn prose(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for para in s.split("\n\n") {
        let fences = para.matches("```").count();
        if in_code || fences > 0 {
            in_code ^= fences % 2 == 1;
            continue;
        }
        if let Ok(p) = plain(para)
            && !p.is_empty()
        {
            out.push(p);
        }
    }
    out.join("\n\n")
}

/// One JSONL line to one console conversation and its token count.
pub fn convert(line: &str, tok: &Tokenizer, max_tokens: usize) -> Result<(String, usize), Reject> {
    let v: Value = serde_json::from_str(line).map_err(|_| Reject::Json)?;
    let msgs = v
        .get("messages")
        .and_then(Value::as_array)
        .ok_or(Reject::Json)?;
    // Turns up to the first one that cannot be shown; the reason is kept
    // for the report when no opening survives.
    let mut turns: Vec<String> = Vec::new();
    let mut stop = None;
    'msgs: for m in msgs {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("");
        let content = m.get("content").and_then(Value::as_str).unwrap_or("");
        let mut next = Vec::new();
        let step = (|| -> Result<(), Reject> {
            match role {
                "system" => {
                    let c = plain(content)?;
                    if !c.is_empty() && c.len() <= 160 {
                        next.push(format!("System: {c}"));
                    }
                }
                "user" => {
                    let c = plain(content)?;
                    if c.is_empty() {
                        return Err(Reject::NoTurns);
                    }
                    next.push(format!("User: {c}"));
                }
                "assistant" => {
                    // A preamble written beside a call reads before the call.
                    let c = plain(content)?;
                    if !c.is_empty() {
                        next.push(format!("Bot: {c}"));
                    }
                    for c in m
                        .get("tool_calls")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        next.push(format!("Call: {}", call(c)?));
                    }
                }
                "tool" => next.push(format!("Result: {}", result(content)?)),
                _ => {}
            }
            Ok(())
        })();
        if let Err(why) = step {
            stop = Some(why);
            break 'msgs;
        }
        turns.extend(next);
    }
    // Longest opening that fits and ends on an answer: a Bot turn not
    // followed by a call, with every call before it answered by a result.
    let mut best = None;
    let mut doc = String::new();
    let mut open_calls = 0usize;
    let mut too_long = false;
    for (i, t) in turns.iter().enumerate() {
        if !doc.is_empty() {
            doc.push('\n');
        }
        doc.push_str(t);
        if t.starts_with("Call: ") {
            open_calls += 1;
        } else if t.starts_with("Result: ") {
            open_calls = open_calls.saturating_sub(1);
        }
        let answer =
            t.starts_with("Bot: ") && !turns.get(i + 1).is_some_and(|n| n.starts_with("Call: "));
        if answer && open_calls == 0 && doc.contains("User: ") {
            let n = tok.encode(&doc, true, true).len();
            if n > max_tokens {
                too_long = true;
                break;
            }
            best = Some((doc.clone(), n));
        }
    }
    match (best, stop) {
        (Some(b), _) if !english(&b.0) => Err(Reject::NotEnglish),
        (Some(b), _) => Ok(b),
        (None, _) if too_long => Err(Reject::TooLong),
        (None, Some(why)) => Err(why),
        (None, None) => Err(Reject::NoTurns),
    }
}

/// `name(key=value, ...)` from an OpenAI-style tool call.
fn call(c: &Value) -> Result<String, Reject> {
    let f = c.get("function").ok_or(Reject::Json)?;
    let name = f.get("name").and_then(Value::as_str).ok_or(Reject::Json)?;
    let args = match f.get("arguments") {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    let mut parts = Vec::new();
    if let Value::Object(map) = &args {
        for (k, v) in map {
            let v = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            parts.push(format!("{k}={v}"));
        }
    }
    ascii(&format!("{name}({})", parts.join(", ")))
}

/// A tool result: JSON compacted, other text flattened to one line.
fn result(content: &str) -> Result<String, Reject> {
    let s = match serde_json::from_str::<Value>(content) {
        Ok(v @ (Value::Object(_) | Value::Array(_))) => v.to_string(),
        _ => content.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    ascii(&s)
}

/// Markdown to plain console text. Code and tables are refused outright:
/// a 32-column screen cannot show them and the vocabulary wastes tokens.
pub fn plain(s: &str) -> Result<String, Reject> {
    if s.contains("```") {
        return Err(Reject::Code);
    }
    if s.contains("http://") || s.contains("https://") || s.contains("www.") {
        return Err(Reject::Link);
    }
    let mut lines = Vec::new();
    for raw in s.lines() {
        let l = raw.trim();
        if l.starts_with('|') {
            return Err(Reject::Table);
        }
        if l.chars().all(|c| matches!(c, '-' | '*' | '_' | '=' | ' ')) {
            if !l.is_empty() {
                continue; // a rule line
            }
            if lines.last().is_some_and(String::is_empty) {
                continue;
            }
            lines.push(String::new());
            continue;
        }
        let l = l.trim_start_matches('#').trim_start();
        let l = match l.strip_prefix("* ").or_else(|| l.strip_prefix("+ ")) {
            Some(rest) => format!("- {rest}"),
            None => l.to_string(),
        };
        lines.push(unstar(&l.replace("**", "").replace("__", "").replace('`', "")));
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    ascii(&lines.join("\n"))
}

/// Rough English test for folded text: at least 12% of words (beyond the
/// first ten) are common English function words. Short texts pass.
pub fn english(s: &str) -> bool {
    const COMMON: [&str; 38] = [
        "the", "an", "and", "or", "but", "of", "to", "in", "on", "at", "for", "with", "is", "are", "was",
        "were", "be", "it", "this", "that", "you", "we", "they", "he", "she", "your", "my", "not", "can",
        "do", "have", "has", "will", "what", "how", "if", "as", "from",
    ];
    let words: Vec<String> = s
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty() && !matches!(*w, "User" | "Bot" | "Call" | "Result" | "System"))
        .map(str::to_ascii_lowercase)
        .collect();
    if words.len() < 10 {
        return true;
    }
    let hits = words.iter().filter(|w| COMMON.contains(&w.as_str())).count();
    hits * 100 >= words.len() * 12
}

/// Drop single `*` emphasis marks that hug a word (`*Title*`), keeping a
/// spaced `*` as in `3 * 4`.
fn unstar(l: &str) -> String {
    let c: Vec<char> = l.chars().collect();
    let mut out = String::with_capacity(l.len());
    for (i, &ch) in c.iter().enumerate() {
        if ch == '*' {
            let before = i.checked_sub(1).map(|j| c[j]);
            let after = c.get(i + 1).copied();
            let opens = before.is_none_or(char::is_whitespace) && after.is_some_and(|a| !a.is_whitespace());
            let closes = after.is_none_or(|a| a.is_whitespace() || a.is_ascii_punctuation())
                && before.is_some_and(|b| !b.is_whitespace());
            if opens || closes {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

/// Fold common typography to ASCII; refuse anything else outside it.
pub fn ascii(s: &str) -> Result<String, Reject> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{2018}' | '\u{2019}' | '\u{2032}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{2033}' => out.push('"'),
            '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{2010}' | '\u{2011}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            '\u{00A0}' | '\u{2009}' | '\u{202F}' => out.push(' '),
            '\u{00D7}' => out.push('x'),
            '\u{00B0}' => {}
            '\u{2192}' => out.push_str("->"),
            '\u{2190}' => out.push_str("<-"),
            '\u{2264}' => out.push_str("<="),
            '\u{2265}' => out.push_str(">="),
            '\u{2248}' => out.push('~'),
            '\u{2022}' | '\u{00B7}' => out.push('-'),
            // Emoji and their joiners are decoration: drop them.
            '\u{1F000}'..='\u{1FAFF}'
            | '\u{2600}'..='\u{27BF}'
            | '\u{FE0F}'
            | '\u{200D}'
            | '\u{200B}' => {}
            c if fold(c).is_some() => out.push(fold(c).unwrap()),
            '\t' => out.push(' '),
            c if c == '\n' || (' '..='~').contains(&c) => out.push(c),
            _ => return Err(Reject::NonAscii),
        }
    }
    Ok(out.trim().to_string())
}

/// Latin-1 and Latin Extended-A letters without their accents.
fn fold(c: char) -> Option<char> {
    const FROM: &str = "\u{C0}\u{C1}\u{C2}\u{C3}\u{C4}\u{C5}\u{C7}\u{C8}\u{C9}\u{CA}\u{CB}\u{CC}\u{CD}\u{CE}\u{CF}\u{D1}\u{D2}\u{D3}\u{D4}\u{D5}\u{D6}\u{D8}\u{D9}\u{DA}\u{DB}\u{DC}\u{DD}\u{E0}\u{E1}\u{E2}\u{E3}\u{E4}\u{E5}\u{E7}\u{E8}\u{E9}\u{EA}\u{EB}\u{EC}\u{ED}\u{EE}\u{EF}\u{F1}\u{F2}\u{F3}\u{F4}\u{F5}\u{F6}\u{F8}\u{F9}\u{FA}\u{FB}\u{FC}\u{FD}\u{FF}";
    const TO: &str = "AAAAAACEEEEIIIINOOOOOOUUUUYaaaaaaceeeeiiiinoooooouuuuyy";
    FROM.chars()
        .position(|f| f == c)
        .and_then(|i| TO.chars().nth(i))
}

/// Behaviour probes: `probe --probes test/assist/probes.tsv --models a.bin b.bin
/// [--tokens 120] [--backend cpu] [--show]`. Greedy float decode on each held-out
/// prompt, stopped where the console runtime would stop: at EOS, when the model
/// starts the user's next turn, or after a complete `Call:` line (the runtime
/// runs the tool there). A reply has good form when it opens with `Bot:` or
/// `Call:` and stops by EOS or a call; it hits when any expected string appears.
pub fn probe(args: &[String]) -> Result<String, String> {
    use crate::ckpt::Checkpoint;
    let path = flag(args, "--probes").unwrap_or("test/assist/probes.tsv".into());
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))?;
    let probes: Vec<(String, String, Vec<String>)> = raw
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut f = l.split('\t');
            let kind = f.next().unwrap_or("").to_string();
            let prompt = f.next().unwrap_or("").replace("\\n", "\n");
            let expect = f
                .next()
                .unwrap_or("")
                .split('|')
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect();
            (kind, prompt, expect)
        })
        .collect();
    let models: Vec<&String> = args
        .iter()
        .skip_while(|a| *a != "--models")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .collect();
    if models.is_empty() {
        return Err("--models <checkpoint>... is required".into());
    }
    let max: usize = flag(args, "--tokens")
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let show = args.iter().any(|a| a == "--show");
    let dev = crate::device(&flag(args, "--backend").unwrap_or("cpu".into()))?;
    let tok = tokenizer(args)?;
    let mut out = String::new();
    for m in models {
        let ckpt = Checkpoint::parse(std::fs::read(m).map_err(|e| format!("read {m}: {e}"))?)?;
        let flat = crate::model::upload(&ckpt.families(), &dev);
        let p = crate::model::Params::view(&flat, ckpt.shape);
        let mut tally: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        for (kind, prompt, expect) in &probes {
            let (reply, stopped) = greedy(&p, &tok, &dev, prompt, max);
            let form = (reply.starts_with("Bot:") || reply.starts_with("Call:")) && stopped;
            let low = reply.to_lowercase();
            let hit = expect.is_empty() || expect.iter().any(|e| low.contains(e.as_str()));
            let t = tally.entry(kind.clone()).or_default();
            t.0 += 1;
            t.1 += form as usize;
            t.2 += (form && hit) as usize;
            if show {
                writeln!(out, "[{kind}] form {form} hit {hit}\n{prompt}>>> {reply}\n").unwrap();
            }
        }
        let (n, f, h) = tally
            .values()
            .fold((0, 0, 0), |a, t| (a.0 + t.0, a.1 + t.1, a.2 + t.2));
        write!(out, "{m}: form {f}/{n}, pass {h}/{n};").unwrap();
        for (k, t) in &tally {
            write!(out, " {k} {}/{}", t.2, t.0).unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}

/// Held-out benchmark: `heldout --conversations export.txt --models a.bin ...
/// [--limit 600] [--backend cuda] [--tokens 120]`. Uses only the corpus test
/// bucket (sha256(text)[0..2] mod 100 == 1, the rule `corpus` splits by), so
/// no case was trained on. Each conversation gives up to two cases, cut at
/// the model's last decision: `tool` (the reference called a tool; did the
/// model call the same one?) and `answer` or `chat` (the reference answered,
/// after a tool result or directly; token F1 against that answer).
pub fn heldout(args: &[String]) -> Result<String, String> {
    use crate::ckpt::Checkpoint;
    use sha2::{Digest, Sha256};
    let path = flag(args, "--conversations").ok_or("missing --conversations export file")?;
    let limit: usize = flag(args, "--limit").and_then(|v| v.parse().ok()).unwrap_or(600);
    let max: usize = flag(args, "--tokens").and_then(|v| v.parse().ok()).unwrap_or(120);
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))?;
    let mut cases: Vec<(&'static str, String, String)> = Vec::new();
    for doc in raw.split("<|endoftext|>").map(str::trim).filter(|d| !d.is_empty()) {
        let d: [u8; 32] = Sha256::digest(doc.as_bytes()).into();
        if u16::from_be_bytes([d[0], d[1]]) % 100 != 1 {
            continue;
        }
        let turns = split_turns(doc);
        let Some(u) = turns.iter().rposition(|t| t.starts_with("User: ")) else { continue };
        let upto = |i: usize| turns[..i].join("\n") + "\n";
        if let Some(c) = (u + 1..turns.len()).find(|&i| turns[i].starts_with("Call: ")) {
            let name = turns[c]["Call: ".len()..].split('(').next().unwrap_or("").to_string();
            cases.push(("tool", upto(c), name));
        }
        let last = turns.len() - 1;
        if last > u && turns[last].starts_with("Bot: ") {
            let kind = if turns[u..last].iter().any(|t| t.starts_with("Result: ")) { "answer" } else { "chat" };
            cases.push((kind, upto(last), turns[last]["Bot: ".len()..].to_string()));
        }
        if cases.len() >= limit {
            break;
        }
    }
    let models: Vec<&String> =
        args.iter().skip_while(|a| *a != "--models").skip(1).take_while(|a| !a.starts_with("--")).collect();
    if models.is_empty() {
        return Err("--models <checkpoint>... is required".into());
    }
    let dev = crate::device(&flag(args, "--backend").unwrap_or("cpu".into()))?;
    let tok = tokenizer(args)?;
    let mut out = format!("{} held-out cases from {path}\n", cases.len());
    for m in models {
        let ckpt = Checkpoint::parse(std::fs::read(m).map_err(|e| format!("read {m}: {e}"))?)?;
        let flat = crate::model::upload(&ckpt.families(), &dev);
        let p = crate::model::Params::view(&flat, ckpt.shape);
        // kind -> (cases, good form, tool called, right tool, F1 sum)
        let mut t: BTreeMap<&str, (usize, usize, usize, usize, f64)> = BTreeMap::new();
        for (kind, prompt, want) in &cases {
            let (reply, stopped) = greedy(&p, &tok, &dev, prompt, max);
            let e = t.entry(kind).or_default();
            e.0 += 1;
            e.1 += ((reply.starts_with("Bot:") || reply.starts_with("Call:")) && stopped) as usize;
            if *kind == "tool" {
                e.2 += reply.contains("Call: ") as usize;
                e.3 += reply.contains(&format!("Call: {want}(")) as usize;
            } else {
                let said = reply.rsplit("Bot: ").next().unwrap_or("");
                e.4 += f1(said, want);
            }
        }
        write!(out, "{m}:").unwrap();
        for (k, e) in &t {
            let n = e.0.max(1) as f64;
            if *k == "tool" {
                write!(out, " tool n={} form {:.3} called {:.3} right {:.3};", e.0, e.1 as f64 / n, e.2 as f64 / n, e.3 as f64 / n).unwrap();
            } else {
                write!(out, " {k} n={} form {:.3} F1 {:.3};", e.0, e.1 as f64 / n, e.4 / n).unwrap();
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// A conversation's turns; a line that opens no speaker continues its turn.
fn split_turns(doc: &str) -> Vec<String> {
    let mut turns: Vec<String> = Vec::new();
    for line in doc.lines() {
        let opens = ["User: ", "Bot: ", "Call: ", "Result: ", "System: "].iter().any(|p| line.starts_with(p));
        match turns.last_mut() {
            Some(last) if !opens => {
                last.push('\n');
                last.push_str(line);
            }
            _ => turns.push(line.to_string()),
        }
    }
    turns
}

/// Bag-of-words F1 over lowercase alphanumeric words.
fn f1(said: &str, want: &str) -> f64 {
    let words = |s: &str| -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for w in s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
            *m.entry(w.to_ascii_lowercase()).or_default() += 1;
        }
        m
    };
    let (a, b) = (words(said), words(want));
    let common: usize = a.iter().map(|(w, n)| (*n).min(*b.get(w).unwrap_or(&0))).sum();
    if common == 0 {
        return 0.0;
    }
    let (p, r) = (common as f64 / a.values().sum::<usize>() as f64, common as f64 / b.values().sum::<usize>() as f64);
    2.0 * p * r / (p + r)
}

/// Greedy decode of one reply; true when it stopped as the runtime would.
fn greedy(
    p: &crate::model::Params,
    tok: &Tokenizer,
    dev: &burn::tensor::Device,
    prompt: &str,
    max: usize,
) -> (String, bool) {
    use burn::tensor::{Int, Tensor, TensorData};
    let mut ids: Vec<u16> = tok.encode(prompt, true, false);
    let start = ids.len();
    let mut text = Vec::new();
    let context = p.shape.context;
    while ids.len() < start + max && ids.len() < context {
        let t = ids.len();
        // Pad to a multiple of 64 so the backend sees a handful of shapes, not
        // one per length (each new shape costs cached kernels and buffers).
        // Attention is causal, so padding after t cannot change logits at t-1.
        let w = t.next_multiple_of(64).min(context);
        let mut padded: Vec<i64> = ids.iter().map(|&i| i as i64).collect();
        padded.resize(w, 0);
        let x = Tensor::<2, Int>::from_data(TensorData::new(padded, [1, w]), dev);
        let logits = crate::model::forward(p, x, &crate::model::Rope::new(w, &p.shape, dev));
        let last: Vec<f32> = logits.slice(t - 1..t).into_data().iter::<f32>().collect();
        let next = last
            .iter()
            .enumerate()
            .fold((0, f32::MIN), |a, (i, &v)| if v > a.1 { (i, v) } else { a })
            .0;
        if next == 1 || next == 2 {
            return (String::from_utf8_lossy(&text).trim().to_string(), true);
        }
        ids.push(next as u16);
        text.extend_from_slice(&piece_bytes(tok, next as u16));
        let s = String::from_utf8_lossy(&text);
        if let Some(i) = s.find("\nUser:") {
            return (s[..i].trim().to_string(), false);
        }
        if s.lines()
            .any(|l| l.starts_with("Call: ") && l.ends_with(')'))
            && s.ends_with('\n')
        {
            return (s.trim().to_string(), true);
        }
    }
    (String::from_utf8_lossy(&text).trim().to_string(), false)
}

/// The bytes one token adds to the text, with byte-fallback pieces decoded.
fn piece_bytes(tok: &Tokenizer, id: u16) -> Vec<u8> {
    let piece = &tok.vocab[id as usize];
    if piece.len() == 6
        && piece.starts_with(b"<0x")
        && piece.ends_with(b">")
        && let Some(b) = std::str::from_utf8(&piece[3..5])
            .ok()
            .and_then(|h| u8::from_str_radix(h, 16).ok())
    {
        return vec![b];
    }
    piece.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_flattens_and_code_is_refused() {
        assert_eq!(
            plain("## Title\n\n**Bold** and `x`\n* one\n---\n* two").unwrap(),
            "Title\n\nBold and x\n- one\n- two"
        );
        assert_eq!(plain("see ```rust\nfn x(){}```"), Err(Reject::Code));
        assert_eq!(plain("| a | b |"), Err(Reject::Table));
        assert_eq!(plain("go to https://x.y"), Err(Reject::Link));
        assert_eq!(
            ascii("\u{201C}hi\u{201D} \u{2014} ok\u{2026}").unwrap(),
            "\"hi\" - ok..."
        );
        assert_eq!(
            ascii("caf\u{00E9} \u{1F600}ok 20\u{00B0}C").unwrap(),
            "cafe ok 20C"
        );
        assert_eq!(ascii("\u{4E2D}"), Err(Reject::NonAscii));
        assert_eq!(
            ascii("a \u{2192} b \u{2264} c \u{2022} d").unwrap(),
            "a -> b <= c - d"
        );
    }

    #[test]
    fn prose_drops_only_the_paragraphs_it_cannot_show() {
        let doc = "Intro.\n\n```\ncode\n\nmore code\n```\n\nSee http://x.y\n\nCaf\u{E9} \u{4E2D}\n\n## End\n\n**Done.**";
        assert_eq!(prose(doc), "Intro.\n\nEnd\n\nDone.");
        assert!(english("The cat sat on the mat and it was happy to see you there today."));
        assert!(!english("Certo che no! Il mio ruolo e aiutarti a imparare e a capire, non a fare i compiti al posto tuo."));
        assert!((f1("it is 84", "84 it is") - 1.0).abs() < 1e-9);
        assert_eq!(f1("no", "yes"), 0.0);
        assert_eq!(split_turns("User: a\nmore\nBot: b"), vec!["User: a\nmore".to_string(), "Bot: b".to_string()]);
        assert_eq!(plain("*Neath Skies* and 3 * 4 and *x*.").unwrap(), "Neath Skies and 3 * 4 and x.");
    }

    #[test]
    fn tool_calls_become_call_and_result_lines() {
        let c: Value = serde_json::from_str(
            r#"{"id":"1","type":"function","function":{"name":"calc","arguments":"{\"expr\": \"12*7\"}"}}"#,
        )
        .unwrap();
        assert_eq!(call(&c).unwrap(), "calc(expr=12*7)");
        assert_eq!(result("{ \"value\" : 84 }").unwrap(), "{\"value\":84}");
        assert_eq!(result("line one\n  line two").unwrap(), "line one line two");
    }

    /// Whole conversions with the pinned tokenizer; returns early when the
    /// gitignored `models/tok512.bin` is absent, as in CI.
    #[test]
    fn conversations_end_on_answers_and_keep_their_opening() {
        let Ok(raw) = std::fs::read("../../models/tok512.bin") else {
            return;
        };
        let tok = Tokenizer::from_bytes(&raw).unwrap();
        let trace = r#"{"messages":[{"role":"system","content":""},{"role":"user","content":"What is 12 times 7?"},{"role":"assistant","reasoning_content":"think","content":"Let me check.","tool_calls":[{"id":"a","type":"function","function":{"name":"multiply","arguments":"{\"a\": 12, \"b\": 7}"}}]},{"role":"tool","content":"{\"value\": 84}","tool_call_id":"a"},{"role":"assistant","content":"It is **84**."},{"role":"user","content":"Merci \u4e2d"},{"role":"assistant","content":"De rien."}]}"#;
        let (doc, n) = convert(trace, &tok, 256).unwrap();
        assert_eq!(
            doc,
            "User: What is 12 times 7?\nBot: Let me check.\nCall: multiply(a=12, b=7)\nResult: {\"value\":84}\nBot: It is 84."
        );
        assert_eq!(n, tok.encode(&doc, true, true).len());
        assert_eq!(convert(trace, &tok, 8), Err(Reject::TooLong));
        // A call with no result yet is not an answer.
        let open = r#"{"messages":[{"role":"user","content":"Time?"},{"role":"assistant","content":"Checking.","tool_calls":[{"id":"a","type":"function","function":{"name":"clock","arguments":"{}"}}]}]}"#;
        assert_eq!(convert(open, &tok, 256), Err(Reject::NoTurns));
    }
}
