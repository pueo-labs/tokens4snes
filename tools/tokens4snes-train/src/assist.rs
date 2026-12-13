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
//! Bot turn. Nothing is filtered by topic or age; only by form, length and
//! language (a rough English test), and a conversation that opens with a
//! held-out probe prompt is never exported.
//!
//! Each exported conversation carries a `<|family:K|>` line keyed by its
//! first User turn, so `corpus` puts every conversation that opens with the
//! same question in the same split.

use crate::corpus::tokenizer;
use crate::flag;
use crate::tok::Tokenizer;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::io::BufRead;

pub(crate) mod heldout_compare;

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
    /// A System prompt over 160 characters: the answers would obey
    /// instructions the model never sees.
    SystemTooLong,
    /// Calls and results that cannot be put in the order the runtime
    /// produces: one call, then its result.
    ToolOrder,
    /// Text that contains a corpus marker such as `<|endoftext|>`, or a
    /// line inside a turn that reads as the start of another turn.
    Marker,
    /// The first User turn is a held-out probe prompt.
    Probe,
}

/// Probe rows: kind, prompt (with real newlines) and the expected strings
/// in lowercase.
pub type Probes = Vec<(String, String, Vec<String>)>;

pub fn read_probes(path: &str) -> Result<Probes, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    Ok(raw
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut f = l.split('\t');
            let kind = f.next().unwrap_or("").to_string();
            let prompt = f.next().unwrap_or("").replace("\\n", "\n");
            let expect = f.next().unwrap_or("").split('|').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
            (kind, prompt, expect)
        })
        .collect())
}

/// The normalized first User turn of every probe: `--probes FILE` (default
/// `test/assist/probes.tsv`). Exports refuse conversations that open with
/// one, so a probe prompt is never trained on.
fn probe_turns(args: &[String]) -> Result<HashSet<String>, String> {
    let path = flag(args, "--probes").unwrap_or("test/assist/probes.tsv".into());
    let turns: HashSet<String> =
        read_probes(&path)?.iter().map(|p| first_user(&p.1)).filter(|t| !t.is_empty()).collect();
    if turns.is_empty() {
        return Err(format!("{path}: no probe prompts; exports need the held-out probes to exclude"));
    }
    Ok(turns)
}

/// Lowercase letters and digits, every other run folded to one space.
pub fn norm_turn(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim_end().to_string()
}

/// A conversation's first User turn, normalized; empty when it has none.
pub fn first_user(doc: &str) -> String {
    split_turns(doc).iter().find_map(|t| t.strip_prefix("User: ")).map(norm_turn).unwrap_or_default()
}

/// The split family of a conversation: its first User turn, so the same
/// opening question never sits in both the train and the test split.
pub fn family_key(doc: &str) -> String {
    let turn = first_user(doc);
    let key = if turn.is_empty() { doc } else { &turn };
    format!("q{}", &crate::ckpt::sha256_hex(key.as_bytes())[..16])
}

/// A corpus marker inside a document would split it or move its bucket.
fn has_marker(s: &str) -> bool {
    s.contains("<|endoftext|>") || s.contains("<|family:")
}

/// True when a line opens a turn: it starts with a speaker label.
fn opens_turn(line: &str) -> bool {
    ["User: ", "Bot: ", "Call: ", "Result: ", "System: "].iter().any(|p| line.starts_with(p))
}

/// True when text that will sit inside one turn has a later line that
/// reads as a new turn (a pasted transcript, say). Such text would add
/// turns nobody spoke, so it is refused as a marker.
fn fakes_a_turn(text: &str) -> bool {
    text.lines().skip(1).any(opens_turn)
}

struct ExportDoc<'a> {
    text: &'a str,
    bucket: u16,
    digest: [u8; 32],
    family: Option<&'a str>,
}

/// Documents of an export file with their split bucket and text digest: the
/// rule `corpus` applies (family bucket when the document has a
/// `<|family:K|>` line, else sha256(text)[0..2] mod 100).
fn export_docs(raw: &str) -> Vec<ExportDoc<'_>> {
    use sha2::{Digest, Sha256};
    raw.split("<|endoftext|>")
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|t| {
            let (key, doc) = match t.strip_prefix("<|family:").and_then(|r| r.split_once("|>")) {
                Some((k, rest)) => (Some(k), rest.trim()),
                None => (None, t),
            };
            let digest: [u8; 32] = Sha256::digest(doc.as_bytes()).into();
            let bucket = match key {
                Some(k) => crate::corpus::family_bucket(k),
                None => u16::from_be_bytes([digest[0], digest[1]]) % 100,
            };
            ExportDoc { text: doc, bucket, digest, family: key }
        })
        .collect()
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
    let probes = probe_turns(args)?;
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    // Conversations refused only for length, as rewrite candidates for `assist-teach`.
    let too_long = flag(args, "--too-long");
    // Outputs are never overwritten: say so before the work, not after it.
    for path in std::iter::once(&out).chain(&too_long) {
        if std::path::Path::new(path).exists() {
            return Err(format!("{path} exists (outputs are never overwritten)"));
        }
    }
    let mut candidates = String::new();
    let mut text = String::new();
    let mut report = String::new();
    for src in sources {
        let tag = std::path::Path::new(src).file_stem().map_or("source".into(), |s| s.to_string_lossy().to_string());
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
            type Converted = (Result<(String, usize), Reject>, Option<(String, String)>);
            let want = too_long.is_some();
            let done: Vec<Vec<Converted>> = std::thread::scope(|s| {
                let hs: Vec<_> = batch
                    .chunks(chunk)
                    .map(|part| {
                        let (tok, probes) = (&tok, &probes);
                        s.spawn(move || {
                            part.iter()
                                .map(|l| {
                                    let r = convert(l, tok, max_tokens).and_then(|(doc, n)| {
                                        if probes.contains(&first_user(&doc)) { Err(Reject::Probe) } else { Ok((doc, n)) }
                                    });
                                    let c = (want && r == Err(Reject::TooLong))
                                        .then(|| candidate(l))
                                        .flatten()
                                        .filter(|(user, _)| !probes.contains(&norm_turn(user)));
                                    (r, c)
                                })
                                .collect()
                        })
                    })
                    .collect();
                hs.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for (r, c) in done.into_iter().flatten() {
                if let Some((user, answer)) = c {
                    writeln!(candidates, "{tag}\t{}\t{}", crate::teach::escape(&user), crate::teach::escape(&answer)).unwrap();
                }
                match r {
                    Ok((doc, n)) => {
                        write!(text, "<|family:{}|>\n{doc}\n<|endoftext|>\n", family_key(&doc)).unwrap();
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
    if let Some(path) = too_long {
        writeln!(report, "{} rewrite candidates in {path}", candidates.lines().count()).unwrap();
        crate::write_new(&path, candidates.as_bytes())?;
    }
    Ok(report)
}

/// The first exchange of a conversation as a rewrite candidate: a short
/// English question (at most 600 characters) and a direct answer (no tool
/// call) that shows as plain text but is too long for the console.
pub fn candidate(line: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let msgs = v.get("messages")?.as_array()?;
    let u = msgs.iter().position(|m| m.get("role").and_then(Value::as_str) == Some("user"))?;
    let user = plain(msgs[u].get("content")?.as_str()?).ok()?;
    let next = msgs.get(u + 1)?;
    if next.get("role").and_then(Value::as_str) != Some("assistant")
        || next.get("tool_calls").and_then(Value::as_array).is_some_and(|c| !c.is_empty())
    {
        return None;
    }
    let answer = plain(next.get("content")?.as_str()?).ok()?;
    let fits = !user.is_empty() && user.len() <= 600 && !answer.is_empty() && answer.len() <= 6000;
    let clean = !has_marker(&user) && !has_marker(&answer) && !fakes_a_turn(&user);
    (fits && clean && english(&user) && english(&answer)).then_some((user, answer))
}

const TEACH_PROMPT: &str = "You are writing training data for a tiny assistant that runs on a 1990s game console. \
Its replies must be short plain text.\n\n\
Rewrite the ASSISTANT ANSWER below so that it still answers the USER, in at most three short sentences \
and under 350 characters. Keep the most important facts, names and numbers exactly as they are. \
Do not add any fact that is not in the answer. Plain ASCII only: no Markdown, lists, headings or emoji. \
Reply with the rewritten answer and nothing else.\n\nUSER: {user}\n\nASSISTANT ANSWER: {answer}";

/// The teacher prompt for one candidate. Each text is placed once, so a
/// question that contains `{answer}` (or an answer with `{user}`) stays as
/// written.
fn teach_prompt(user: &str, answer: &str) -> String {
    let (head, rest) = TEACH_PROMPT.split_once("{user}").expect("prompt has {user}");
    let (mid, tail) = rest.split_once("{answer}").expect("prompt has {answer}");
    [head, user, mid, answer, tail].concat()
}

/// True for an HTTP client error from the teacher server: the request
/// itself was refused (for example a prompt past the context), so sending
/// it again cannot help. Timeouts (408) and rate limits (429) are not final.
fn refused_request(e: &str) -> bool {
    let Some(code) = e.strip_prefix("HTTP/1.1 ").or_else(|| e.strip_prefix("HTTP/1.0 ")) else { return false };
    code.starts_with('4') && !code.starts_with("408") && !code.starts_with("429")
}

/// Grounded rewrites by the local teacher: `assist-teach --candidates c.tsv
/// --out DIR --count N [--start 0] [--parallel 16] [--server 127.0.0.1:1234]
/// [--temperature 0.3] --teacher NAME --teacher-revision REV --teacher-license
/// L --runtime R --quant Q --role train`. Each candidate's reference answer is
/// compressed to console length; only rewrites that pass the same checks as
/// `assist-export` and fit `--max-doc-tokens` (256) are kept. The teacher's
/// provenance is required and recorded in the manifest, as `teach` does. A
/// candidate the server refuses outright (HTTP 4xx) is recorded in
/// `rejects.tsv`; other server errors end the run so a resume tries again.
/// Resumable, like `teach`. `assist-teach --export FILE --runs DIR...` writes
/// the kept conversations with their split family, minus probe prompts.
pub fn teach(args: &[String]) -> Result<String, String> {
    use crate::teach::{Server, done_indices, escape, unescape};
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    if let Some(out) = flag(args, "--export") {
        let runs: Vec<&String> =
            args.iter().skip_while(|a| *a != "--runs").skip(1).take_while(|a| !a.starts_with("--")).collect();
        if runs.is_empty() {
            return Err("--export needs --runs <dir>...".into());
        }
        let probes = probe_turns(args)?;
        let mut text = String::new();
        let (mut n, mut held) = (0, 0);
        for r in runs {
            let raw = std::fs::read_to_string(std::path::Path::new(r).join("gen.tsv")).map_err(|e| format!("{r}: {e}"))?;
            for line in raw.lines() {
                if let Some(doc) = line.splitn(3, '\t').nth(2) {
                    let doc = unescape(doc);
                    if probes.contains(&first_user(&doc)) || has_marker(&doc) {
                        held += 1;
                        continue;
                    }
                    write!(text, "<|family:{}|>\n{doc}\n<|endoftext|>\n", family_key(&doc)).unwrap();
                    n += 1;
                }
            }
        }
        crate::write_new(&out, text.as_bytes())?;
        return Ok(format!("{n} conversations to {out}; {held} held back (probe prompt or marker)"));
    }
    let out = std::path::PathBuf::from(flag(args, "--out").ok_or("--out <dir> is required")?);
    let host = flag(args, "--server").unwrap_or("127.0.0.1:1234".into());
    let ip = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(&host);
    if !matches!(ip, "127.0.0.1" | "localhost" | "[::1]") {
        return Err("the teacher server must be on loopback; no remote services".into());
    }
    let cand_path = flag(args, "--candidates").ok_or("--candidates <file.tsv> is required")?;
    let raw = std::fs::read_to_string(&cand_path).map_err(|e| format!("read {cand_path}: {e}"))?;
    let cands: Vec<(String, String)> = raw
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t').skip(1);
            Some((unescape(f.next()?), unescape(f.next()?)))
        })
        .collect();
    let num = |name: &str, d: u64| flag(args, name).map_or(Ok(d), |v| v.parse().map_err(|_| format!("bad {name}")));
    let start = num("--start", 0)?;
    let count = num("--count", cands.len() as u64)?;
    let parallel = num("--parallel", 16)? as usize;
    let max_doc = num("--max-doc-tokens", 256)? as usize;
    let srv = Arc::new(Server {
        host,
        model: flag(args, "--model").unwrap_or("default".into()),
        temperature: flag(args, "--temperature").unwrap_or("0.3".into()).parse().map_err(|_| "bad --temperature")?,
        top_p: flag(args, "--top-p").unwrap_or("0.95".into()).parse().map_err(|_| "bad --top-p")?,
        max_tokens: num("--max-tokens", 300)? as u32,
    });
    let probes = Arc::new(probe_turns(args)?);
    let man = teach_manifest(args, &raw, &srv, max_doc)?;
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let man_path = out.join("manifest.tsv");
    match std::fs::read_to_string(&man_path) {
        Ok(old) if old != man => return Err(format!("{} differs from this run's settings; use a new --out", man_path.display())),
        Ok(_) => {}
        Err(_) => std::fs::write(&man_path, &man).map_err(|e| e.to_string())?,
    }
    let (gen_path, rej_path) = (out.join("gen.tsv"), out.join("rejects.tsv"));
    let mut skip = done_indices(&gen_path);
    skip.extend(done_indices(&rej_path));
    let end = (start + count).min(cands.len() as u64);
    let todo: Arc<Vec<u64>> = Arc::new((start..end).filter(|i| !skip.contains(i)).collect());
    let total = todo.len();
    let open = |p: &std::path::Path| {
        std::fs::OpenOptions::new().create(true).append(true).open(p).map_err(|e| e.to_string())
    };
    let keep = Arc::new(Mutex::new(open(&gen_path)?));
    let rej = Arc::new(Mutex::new(open(&rej_path)?));
    let next = Arc::new(AtomicU64::new(0));
    let stats = Arc::new(Mutex::new((0u64, 0u64)));
    let tok = Arc::new(tokenizer(args)?);
    let cands = Arc::new(cands);
    let t0 = std::time::Instant::now();
    let mut handles = Vec::new();
    for _ in 0..parallel.max(1) {
        let (todo, next, keep, rej, stats, srv, tok, cands, probes) = (
            todo.clone(),
            next.clone(),
            keep.clone(),
            rej.clone(),
            stats.clone(),
            srv.clone(),
            tok.clone(),
            cands.clone(),
            probes.clone(),
        );
        handles.push(std::thread::spawn(move || -> Result<(), String> {
            loop {
                let k = next.fetch_add(1, Ordering::SeqCst) as usize;
                let Some(&index) = todo.get(k) else { return Ok(()) };
                let (user, answer) = &cands[index as usize];
                let prompt = teach_prompt(user, answer);
                let mut attempt = 0;
                // A held-out probe prompt is never sent to the teacher.
                let result = if probes.contains(&norm_turn(user)) {
                    Err("Probe".to_string())
                } else {
                    loop {
                        match srv.complete(&prompt, index) {
                            Err(e) if e != "length" && !refused_request(&e) && attempt < 5 => {
                                attempt += 1;
                                eprintln!("index {index}: {e}; retry {attempt}");
                                std::thread::sleep(std::time::Duration::from_secs(5 * attempt));
                            }
                            other => break other,
                        }
                    }
                };
                let checked = match result {
                    Ok((raw, _)) => rewrite_ok(user, &raw, &tok, max_doc).map_err(|why| (why, raw)),
                    Err(e) if e == "length" || e == "Probe" => Err((e, String::new())),
                    // The server refused this request itself: record it, so a
                    // resume does not send it again.
                    Err(e) if refused_request(&e) => {
                        let code = e.split_whitespace().nth(1).unwrap_or("4xx").to_string();
                        Err((format!("server-{code}"), e))
                    }
                    Err(e) => return Err(format!("index {index}: {e}")),
                };
                let (row, sink, ok) = match checked {
                    Ok(doc) => {
                        let digest = crate::ckpt::sha256_hex(doc.as_bytes());
                        (format!("{index}\t{digest}\t{}\n", escape(&doc)), &keep, true)
                    }
                    Err((why, raw)) => (format!("{index}\t{why}\t{}\n", escape(&raw)), &rej, false),
                };
                sink.lock().unwrap().write_all(row.as_bytes()).map_err(|e| e.to_string())?;
                let mut s = stats.lock().unwrap();
                if ok { s.0 += 1 } else { s.1 += 1 }
                let n = s.0 + s.1;
                if n % 200 == 0 || n as usize == total {
                    eprintln!("{n}/{total} kept {} rejected {} | {:.2}/s", s.0, s.1, n as f64 / t0.elapsed().as_secs_f64());
                }
            }
        }));
    }
    for h in handles {
        h.join().map_err(|_| "worker panicked")??;
    }
    let s = stats.lock().unwrap();
    Ok(format!("{}: kept {} rejected {} in {:.0}s", out.display(), s.0, s.1, t0.elapsed().as_secs_f64()))
}

/// The settings and teacher provenance of an `assist-teach` run. A resume
/// must match it exactly, so rewrites by two teachers never share a run.
fn teach_manifest(args: &[String], candidates: &str, srv: &crate::teach::Server, max_doc: usize) -> Result<String, String> {
    let get = |name: &str| flag(args, name).ok_or(format!("missing {name} (teacher provenance is required)"));
    Ok(format!(
        "candidates\t{}\nprompt_sha256\t{}\ntemperature\t{}\ntop_p\t{}\nmax_tokens\t{}\nmax_doc_tokens\t{max_doc}\n\
         teacher\t{}\nteacher_revision\t{}\nteacher_license\t{}\nruntime\t{}\nquantization\t{}\nmodel_id\t{}\n\
         thinking\toff\nrole\t{}\n",
        crate::ckpt::sha256_hex(candidates.as_bytes()),
        crate::ckpt::sha256_hex(TEACH_PROMPT.as_bytes()),
        srv.temperature,
        srv.top_p,
        srv.max_tokens,
        get("--teacher")?,
        get("--teacher-revision")?,
        get("--teacher-license")?,
        get("--runtime")?,
        get("--quant")?,
        srv.model,
        get("--role")?,
    ))
}

/// One pair of straight quotes around the whole text is dropped; quotes
/// inside the text, such as a quoted word at its end, are part of it.
fn unquote(s: &str) -> &str {
    let s = s.trim();
    match s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(inner) if !inner.contains('"') => inner.trim(),
        _ => s,
    }
}

/// A teacher rewrite as one console exchange, or why it was refused.
pub fn rewrite_ok(user: &str, raw: &str, tok: &Tokenizer, max_doc: usize) -> Result<String, String> {
    let a = unquote(raw);
    let a = a.strip_prefix("ASSISTANT ANSWER:").or_else(|| a.strip_prefix("Bot:")).unwrap_or(a).trim();
    if has_marker(a) {
        return Err("Marker".into());
    }
    let a = plain(a).map_err(|r| format!("{r:?}"))?;
    if a.lines().any(opens_turn) {
        return Err("Marker".into());
    }
    if a.is_empty() || a.len() > 420 {
        return Err("length".into());
    }
    if !english(&a) {
        return Err("NotEnglish".into());
    }
    let doc = format!("User: {user}\nBot: {a}");
    if tok.encode(&doc, true, true).len() > max_doc {
        return Err("TooLong".into());
    }
    Ok(doc)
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
            && !has_marker(&p)
        {
            out.push(p);
        }
    }
    out.join("\n\n")
}

/// One JSONL line to one console conversation and its token count.
///
/// Turns before the first User turn are dropped (a greeting the model
/// volunteers is not a reply to anything). Calls are written in the order
/// the runtime produces: one `Call:` line, then its `Result:`. Parallel
/// calls are put in that order by `tool_call_id`; a trace that cannot be
/// (missing or repeated ids, a result with no call, a call while another
/// waits) is refused. So is a System prompt over 160 characters.
pub fn convert(line: &str, tok: &Tokenizer, max_tokens: usize) -> Result<(String, usize), Reject> {
    let v: Value = serde_json::from_str(line).map_err(|_| Reject::Json)?;
    let msgs = v
        .get("messages")
        .and_then(Value::as_array)
        .ok_or(Reject::Json)?;
    let role_of = |m: &Value| m.get("role").and_then(Value::as_str).unwrap_or("").to_string();
    // Turns up to the first one that cannot be shown; the reason is kept
    // for the report when no opening survives.
    let mut turns: Vec<String> = Vec::new();
    let mut stop = None;
    let mut seen_user = false;
    // Calls written and still waiting for their result.
    let mut open = 0usize;
    let mut i = 0;
    while i < msgs.len() {
        let m = &msgs[i];
        i += 1;
        let role = role_of(m);
        let content = m.get("content").and_then(Value::as_str).unwrap_or("");
        let mut next = Vec::new();
        let step = (|| -> Result<(), Reject> {
            match role.as_str() {
                "system" => {
                    let c = plain(content)?;
                    if c.len() > 160 {
                        return Err(Reject::SystemTooLong);
                    }
                    if !c.is_empty() {
                        next.push(format!("System: {c}"));
                    }
                }
                "user" => {
                    let c = plain(content)?;
                    if c.is_empty() {
                        return Err(Reject::NoTurns);
                    }
                    next.push(format!("User: {c}"));
                    seen_user = true;
                }
                "assistant" | "tool" if !seen_user => {}
                "assistant" => {
                    // A preamble written beside a call reads before the call.
                    let c = plain(content)?;
                    if !c.is_empty() {
                        next.push(format!("Bot: {c}"));
                    }
                    let calls: Vec<&Value> =
                        m.get("tool_calls").and_then(Value::as_array).into_iter().flatten().collect();
                    if !calls.is_empty() && open > 0 {
                        return Err(Reject::ToolOrder);
                    }
                    if let [one] = calls[..] {
                        next.push(format!("Call: {}", call(one)?));
                        open += 1;
                    } else if !calls.is_empty() {
                        // Parallel calls: the next messages are their results in
                        // any order. Write each call with its own result.
                        let results = msgs.get(i..i + calls.len()).ok_or(Reject::ToolOrder)?;
                        let id_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(String::from);
                        let mut used = HashSet::new();
                        for c in &calls {
                            let id = id_of(c, "id").ok_or(Reject::ToolOrder)?;
                            let r = results
                                .iter()
                                .find(|r| role_of(r) == "tool" && id_of(r, "tool_call_id").as_deref() == Some(&id))
                                .ok_or(Reject::ToolOrder)?;
                            if !used.insert(id) {
                                return Err(Reject::ToolOrder);
                            }
                            next.push(format!("Call: {}", call(c)?));
                            next.push(format!("Result: {}", result(r.get("content").and_then(Value::as_str).unwrap_or(""))?));
                        }
                        i += calls.len();
                    }
                }
                "tool" => {
                    if open == 0 {
                        return Err(Reject::ToolOrder);
                    }
                    open -= 1;
                    next.push(format!("Result: {}", result(content)?));
                }
                _ => {}
            }
            Ok(())
        })();
        match step {
            Err(why @ (Reject::SystemTooLong | Reject::ToolOrder)) => return Err(why),
            Err(why) => {
                stop = Some(why);
                break;
            }
            // Text whose later lines read as turns stops the conversation here.
            Ok(()) if next.iter().any(|t| fakes_a_turn(t)) => {
                stop = Some(Reject::Marker);
                break;
            }
            Ok(()) => turns.extend(next),
        }
    }
    // Longest opening that fits and ends on an answer: a Bot turn not
    // followed by a call, with every call before it answered by a result.
    let mut best = None;
    let mut doc = String::new();
    let mut open_calls = 0usize;
    let mut asked = false;
    let mut too_long = false;
    for (i, t) in turns.iter().enumerate() {
        if !doc.is_empty() {
            doc.push('\n');
        }
        doc.push_str(t);
        asked |= t.starts_with("User: ");
        if t.starts_with("Call: ") {
            open_calls += 1;
        } else if t.starts_with("Result: ") {
            open_calls = open_calls.saturating_sub(1);
        }
        let answer =
            t.starts_with("Bot: ") && !turns.get(i + 1).is_some_and(|n| n.starts_with("Call: "));
        if answer && open_calls == 0 && asked {
            let n = tok.encode(&doc, true, true).len();
            if n > max_tokens {
                too_long = true;
                break;
            }
            best = Some((doc.clone(), n));
        }
    }
    match (best, stop) {
        (Some(b), _) if has_marker(&b.0) => Err(Reject::Marker),
        (Some(b), _) if !english(&spoken(&b.0)) => Err(Reject::NotEnglish),
        (Some(b), _) => Ok(b),
        (None, _) if too_long => Err(Reject::TooLong),
        (None, Some(why)) => Err(why),
        (None, None) => Err(Reject::NoTurns),
    }
}

/// What the people in a conversation said: the text of its User and Bot
/// turns. Calls, results and System lines are data, not language.
fn spoken(doc: &str) -> String {
    let said: Vec<String> = split_turns(doc)
        .iter()
        .filter_map(|t| t.strip_prefix("User: ").or_else(|| t.strip_prefix("Bot: ")).map(String::from))
        .collect();
    said.join("\n")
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
    // One line, like a result: a newline inside a value would open a fake turn.
    let line = format!("{name}({})", parts.join(", "));
    ascii(&line.split_whitespace().collect::<Vec<_>>().join(" "))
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
/// Emphasis marks are dropped only as a balanced pair around text, so
/// `2**3`, `5*.5`, `____` and `__init__` keep every character.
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
        // A heading is `#` marks and then a space; `#1 pick` is text.
        let l = match l.trim_start_matches('#') {
            rest if rest.len() < l.len() && (rest.is_empty() || rest.starts_with(' ')) => rest.trim_start(),
            _ => l,
        };
        let l = match l.strip_prefix("* ").or_else(|| l.strip_prefix("+ ")) {
            Some(rest) => format!("- {rest}"),
            None => l.to_string(),
        };
        lines.push(unmark(&unmark(&unmark(&l.replace('`', ""), "**"), "__"), "*"));
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    ascii(&lines.join("\n"))
}

/// Rough English test for folded text. Under 25 words a text passes unless
/// it is plainly another language; from 25 words on, at least 12% of the
/// words must be common English function words. A text is plainly another
/// language when it has three or more function words of Italian, Spanish,
/// French, German, Portuguese or Dutch and more of them than English ones.
pub fn english(s: &str) -> bool {
    const COMMON: [&str; 43] = [
        "the", "a", "an", "and", "or", "but", "of", "to", "in", "on", "at", "for", "with", "is", "are",
        "was", "were", "be", "it", "this", "that", "i", "me", "you", "we", "they", "he", "she", "his",
        "her", "your", "my", "not", "can", "do", "have", "has", "will", "what", "how", "if", "as", "from",
    ];
    // Function words of those languages that are not English words or
    // common in English names (so no `per`, `pour`, `los`, `las`, `el`, `les`).
    const FOREIGN: [&str; 42] = [
        "il", "che", "di", "della", "gli", "sono", "mio", "tuo", "al", "piu", "que", "una", "uno", "por",
        "para", "como", "muy", "esta", "pero", "une", "avec", "dans", "sur", "vous", "nous", "je", "und",
        "der", "das", "ist", "nicht", "ich", "wir", "ein", "eine", "auf", "een", "het", "niet", "voce",
        "nao", "uma",
    ];
    let words: Vec<String> = s
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    let (hits, foreign) = (count(&COMMON), count(&FOREIGN));
    if foreign >= 3 && foreign > hits {
        return false;
    }
    words.len() < 25 || hits * 100 >= words.len() * 12
}

/// Drop the emphasis mark `mark` (`**`, `__` or `*`) where it comes as a
/// balanced pair around text on one line: `**Bold**`, `*Title*.`. The
/// opening mark follows the line start, a space or opening punctuation and
/// hugs the text; the closing mark hugs the text and is not followed by a
/// letter or digit. Anything else is content and stays: `2**3 = 8`, `5*.5`,
/// `3 * 4`, `(a+b)**2`, a blank of `____`. A lone lowercase name between
/// `__` marks (`__init__`) is a code name, not bold text, and stays too.
fn unmark(l: &str, mark: &str) -> String {
    let c: Vec<char> = l.chars().collect();
    let m: Vec<char> = mark.chars().collect();
    let n = m.len();
    let at = |i: usize| c.get(i..i + n) == Some(&m[..]);
    let opens = |i: usize| {
        let before = i.checked_sub(1).map(|j| c[j]);
        before.is_none_or(|b| !b.is_alphanumeric() && b != ')' && b != m[0])
            && c.get(i + n).is_some_and(|a| !a.is_whitespace())
    };
    let closes = |j: usize| !c[j - 1].is_whitespace() && c.get(j + n).is_none_or(|a| !a.is_alphanumeric() && *a != m[0]);
    let mut drop = vec![false; c.len()];
    let mut i = 0;
    while i < c.len() {
        if at(i) && opens(i) {
            // The text between the marks is at least one character.
            let close = (i + n + 1..c.len()).find(|&j| at(j) && closes(j));
            if let Some(j) = close {
                let inner = &c[i + n..j];
                let code_name =
                    mark == "__" && inner.iter().all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || *x == '_');
                if !code_name {
                    drop[i..i + n].fill(true);
                    drop[j..j + n].fill(true);
                    i = j + n;
                    continue;
                }
            }
        }
        i += 1;
    }
    c.iter().zip(&drop).filter(|(_, d)| !**d).map(|(ch, _)| *ch).collect()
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
/// [--tokens 120] [--positions 256] [--backend cpu] [--show]`. Greedy float
/// decode on each held-out prompt, stopped where the console runtime would
/// stop: at EOS, when the model starts the user's next turn, at the end of a
/// `Call:` line (the runtime runs the tool there), or when the prompt and
/// reply fill `--positions` (the cartridge cache, 256). A reply has good form
/// when it opens with `Bot:` or `Call:`, stops by EOS or a call, and every
/// `Call:` line is a well-formed `name(...)`. It hits when an expected string
/// appears as a word (see `says`).
pub fn probe(args: &[String]) -> Result<String, String> {
    use crate::ckpt::Checkpoint;
    let path = flag(args, "--probes").unwrap_or("test/assist/probes.tsv".into());
    let probes = read_probes(&path)?;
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
    let positions = positions(args)?;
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
            let (reply, stopped) = greedy(&p, &tok, &dev, prompt, max, positions);
            let form = good_form(&reply, stopped);
            let hit = expect.is_empty() || expect.iter().any(|e| says(&reply, e));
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

/// `--positions N`: how many positions the prompt and reply may fill
/// together. The default is the cartridge's 256-position cache.
fn positions(args: &[String]) -> Result<usize, String> {
    flag(args, "--positions").map_or(Ok(256), |v| v.parse().map_err(|_| "invalid --positions".to_string()))
}

/// True when `reply` (any case) says the lowercase `expected` string as a
/// word: it starts at a word start, and a string of three characters or
/// fewer, or a number, must also end at a word end. So `hi` is not in
/// "this", `no` is not in "know" or "not", `red` is not in "considered",
/// while `breath` still counts in "breathing" and `plant` in "plants".
fn says(reply: &str, expected: &str) -> bool {
    let low = reply.to_lowercase();
    let (Some(first), Some(last)) = (expected.chars().next(), expected.chars().next_back()) else { return false };
    // A number is bounded by digits only ("465km" says 465, "4445" does
    // not say 444); a word by letters and digits.
    let joins = |c: char, edge: char| if edge.is_ascii_digit() { c.is_ascii_digit() } else { c.is_alphanumeric() };
    low.match_indices(expected).any(|(i, m)| {
        let starts = !low[..i].chars().next_back().is_some_and(|c| joins(c, first));
        let ends = !low[i + m.len()..].chars().next().is_some_and(|c| joins(c, last));
        starts && (ends || (expected.chars().count() > 3 && !last.is_ascii_digit()))
    })
}

/// A `Call:` line the runtime could run: `Call: name(...)`.
fn well_formed_call(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("Call: ") else { return false };
    let Some((name, args)) = rest.split_once('(') else { return false };
    let first = name.chars().next();
    first.is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && args.ends_with(')')
}

/// Good form: the reply opens as the model's own turn, stopped where the
/// runtime stops, and holds no malformed call.
fn good_form(reply: &str, stopped: bool) -> bool {
    (reply.starts_with("Bot:") || reply.starts_with("Call:"))
        && stopped
        && reply.lines().filter(|l| l.starts_with("Call:")).all(well_formed_call)
}

/// Held-out benchmark: `heldout --conversations export.txt --models a.bin ...
/// [--limit 600] [--backend cuda] [--tokens 120] [--positions 256]`. Uses only
/// documents in the test bucket by the rule `corpus` splits by: the family
/// bucket of the `<|family:K|>` line `assist-export` writes (the first User
/// turn), or sha256(text)[0..2] mod 100 == 1 for a file without families.
/// Family tags keep the same opening question in a single split. Supply
/// the eligible export after applying corpus exclusions and document caps.
/// Unique test documents are taken in digest order and `--offset` and
/// `--limit` select an exact window. Each conversation gives up to two cases, cut at
/// the model's last decision: `tool` (lexical call and reference tool name
/// prefixes, separate from good form) and `answer` or `chat` (the reference answered,
/// after a tool result or directly; word-overlap F1 against that answer).
/// `--tsv` reports raw sums and input digests for combining batches.
/// `--case-tsv` writes one versioned row per case, for `heldout-compare`.
pub fn heldout(args: &[String]) -> Result<String, String> {
    use crate::ckpt::Checkpoint;
    use heldout_compare::Kind;
    heldout_compare::validate_flags(
        args,
        &["--conversations", "--limit", "--offset", "--tokens", "--positions", "--backend", "--tokenizer"],
        &["--tsv", "--case-tsv"],
        Some("--models"),
    )?;
    let path = flag(args, "--conversations").ok_or("missing --conversations export file")?;
    let case_arg = |name: &str, default| match args.iter().position(|arg| arg == name) {
        Some(i) => args.get(i + 1).and_then(|value| value.parse::<usize>().ok())
            .ok_or_else(|| format!("{name} needs a nonnegative case count")),
        None => Ok(default),
    };
    let limit = case_arg("--limit", 600)?;
    let offset = case_arg("--offset", 0)?;
    if limit == 0 {
        return Err("--limit needs a positive case count".into());
    }
    let tsv = args.iter().any(|a| a == "--tsv");
    let case_tsv = args.iter().any(|a| a == "--case-tsv");
    if case_tsv && tsv {
        return Err("choose either --case-tsv or --tsv".into());
    }
    let max = case_arg("--tokens", 120)?;
    let positions = case_arg("--positions", 256)?;
    if max == 0 || positions == 0 {
        return Err("heldout requires positive token and position budgets".into());
    }
    let models: Vec<&String> =
        args.iter().skip_while(|a| *a != "--models").skip(1).take_while(|a| !a.starts_with("--")).collect();
    if models.is_empty() {
        return Err("--models <checkpoint>... is required".into());
    }
    if case_tsv && models.len() != 1 {
        return Err("--case-tsv needs exactly one checkpoint per invocation".into());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))?;
    let (cases, total) = heldout_cases(&raw, offset, limit);
    if cases.is_empty() {
        return Err(format!("no held-out cases at offset {offset} in {path}"));
    }
    let backend = flag(args, "--backend").unwrap_or_else(|| "cpu".into());
    let dev = crate::device(&backend)?;
    let tok = tokenizer(args)?;
    let conversations_sha = (tsv || case_tsv).then(|| crate::ckpt::sha256_hex(raw.as_bytes()));
    let mut out = String::new();
    if case_tsv {
        writeln!(out, "{}", heldout_compare::HEADER).unwrap();
    } else if tsv {
        out.push_str("model\tmodel_sha256\tconversations_sha256\tbackend\ttokens\tpositions\toffset\tkind\tcases\tgood_form\ttool_called\tright_tool\tf1_sum\n");
    } else {
        write!(out, "{} held-out cases from {path}, offset {offset}:", cases.len()).unwrap();
        for kind in ["tool", "answer", "chat"] {
            match cases.iter().filter(|c| c.kind.name() == kind).count() {
                0 => write!(out, " {kind} 0 (no {kind} cases: this run says nothing about them);").unwrap(),
                n => write!(out, " {kind} {n};").unwrap(),
            }
        }
        out.push_str(" Tool called/right scores match lexical prefixes.\n");
    }
    for m in models {
        let bytes = std::fs::read(m).map_err(|e| format!("read {m}: {e}"))?;
        let model_sha = (tsv || case_tsv).then(|| crate::ckpt::sha256_hex(&bytes));
        let ckpt = Checkpoint::parse(bytes)?;
        let flat = crate::model::upload(&ckpt.families(), &dev);
        let p = crate::model::Params::view(&flat, ckpt.shape);
        // kind -> (cases, good form, tool called, right tool, F1 sum)
        let mut t: BTreeMap<&str, (usize, usize, usize, usize, f64)> = BTreeMap::new();
        for case in &cases {
            let (reply, stopped) = greedy(
                &p, &tok, &dev, &case.prompt, max.min(ckpt.shape.context), positions,
            );
            let form = usize::from(good_form(&reply, stopped));
            let tool_scores = (case.kind == Kind::Tool).then(|| {
                // These historical counters match strings. Good form is a
                // separate metric; a malformed call can match the name.
                let prefix = format!("Call: {}(", case.want);
                let called = reply.lines().any(|l| l.starts_with("Call: "));
                let right = reply.lines().any(|l| l.starts_with(&prefix));
                (usize::from(called), usize::from(right))
            });
            let word_f1 = (case.kind != Kind::Tool).then(|| {
                f1(reply.rsplit("Bot: ").next().unwrap_or(""), &case.want)
            });
            if case_tsv {
                let (called, right) = tool_scores.map_or_else(
                    || ("-".to_string(), "-".to_string()),
                    |(called, right)| (called.to_string(), right.to_string()),
                );
                let f1 = word_f1.map_or_else(|| "-".to_string(), |value| value.to_string());
                let effective_positions = positions.min(ckpt.shape.context);
                writeln!(
                    out, "{}\t{}\t{}\t{}\t{backend}\t{max}\t{positions}\t{effective_positions}\t{total}\t{}\t{}\t{}\t{}\t{form}\t{called}\t{right}\t{f1}",
                    heldout_compare::VERSION, model_sha.as_deref().unwrap(),
                    conversations_sha.as_deref().unwrap(), crate::tok::EXPECTED_SHA256,
                    case.index, case.kind.name(), case.case_sha, case.family_sha,
                ).unwrap();
                continue;
            }
            let e = t.entry(case.kind.name()).or_default();
            e.0 += 1;
            e.1 += form;
            if let Some((called, right)) = tool_scores {
                e.2 += called;
                e.3 += right;
            } else {
                e.4 += word_f1.unwrap();
            }
        }
        if case_tsv {
            continue;
        }
        if !tsv {
            write!(out, "{m}:").unwrap();
        }
        for (k, e) in &t {
            let n = e.0 as f64;
            if let (Some(model_sha), Some(conversations_sha)) = (&model_sha, &conversations_sha) {
                writeln!(out, "{m}\t{model_sha}\t{conversations_sha}\t{backend}\t{max}\t{positions}\t{offset}\t{k}\t{}\t{}\t{}\t{}\t{}", e.0, e.1, e.2, e.3, e.4).unwrap();
            } else if *k == "tool" {
                write!(out, " tool n={} form {:.3} called {:.3} right {:.3};", e.0, e.1 as f64 / n, e.2 as f64 / n, e.3 as f64 / n).unwrap();
            } else {
                write!(out, " {k} n={} form {:.3} F1 {:.3};", e.0, e.1 as f64 / n, e.4 / n).unwrap();
            }
        }
        if !tsv {
            out.push('\n');
        }
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
struct HeldoutCase {
    index: usize,
    kind: heldout_compare::Kind,
    case_sha: String,
    family_sha: String,
    prompt: String,
    want: String,
}

/// Each unique test document gives up to two cases in digest order. Only
/// materialize the requested window but count the entire case population.
fn heldout_cases(raw: &str, offset: usize, limit: usize) -> (Vec<HeldoutCase>, usize) {
    use crate::ckpt::sha256_hex;
    use heldout_compare::Kind;
    let mut seen = HashSet::new();
    let mut docs: Vec<_> = export_docs(raw).into_iter()
        .filter(|doc| seen.insert(doc.digest) && doc.bucket == 1).collect();
    docs.sort_by_key(|doc| doc.digest);
    let mut cases = Vec::new();
    let mut total = 0;
    for doc in docs {
        let turns = split_turns(doc.text);
        let Some(u) = turns.iter().rposition(|t| t.starts_with("User: ")) else { continue };
        let mut push = |kind: Kind, turn: usize, want: &str| {
            let index = total;
            total += 1;
            if index < offset || index - offset >= limit {
                return;
            }
            let fallback;
            let family = match doc.family {
                Some(key) => key,
                None => {
                    fallback = family_key(doc.text);
                    &fallback
                }
            };
            let mut case_key = doc.digest.to_vec();
            case_key.extend_from_slice(kind.name().as_bytes());
            cases.push(HeldoutCase {
                index, kind, case_sha: sha256_hex(&case_key), family_sha: sha256_hex(family.as_bytes()),
                prompt: turns[..turn].join("\n") + "\n", want: want.to_string(),
            });
        };
        if let Some(c) = (u + 1..turns.len()).find(|&i| turns[i].starts_with("Call: ")) {
            let name = turns[c]["Call: ".len()..].split('(').next().unwrap_or("");
            push(Kind::Tool, c, name);
        }
        let last = turns.len() - 1;
        if last > u && turns[last].starts_with("Bot: ") {
            let kind = if turns[u..last].iter().any(|t| t.starts_with("Result: ")) { Kind::Answer } else { Kind::Chat };
            push(kind, last, &turns[last]["Bot: ".len()..]);
        }
    }
    (cases, total)
}

/// A conversation's turns; a line that opens no speaker continues its turn.
fn split_turns(doc: &str) -> Vec<String> {
    let mut turns: Vec<String> = Vec::new();
    for line in doc.lines() {
        let opens = opens_turn(line);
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

pub(crate) use crate::corpus::reply_mask;
use crate::corpus::decoded_target_offsets;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TurnTarget {
    Masked,
    Prompt,
    Reply,
}

/// Explicit prompt-weight arms mask runtime results, even for a token that
/// crosses a result boundary. Unlabelled lines continue the preceding turn.
pub(crate) fn turn_targets(ids: &[u16], vocab: &[Vec<u8>]) -> Vec<TurnTarget> {
    use TurnTarget::{Masked, Prompt, Reply};
    let (text, at) = decoded_target_offsets(ids, vocab);
    let is_result = |line: &[u8]| {
        line.strip_prefix(b"Result:")
            .is_some_and(|rest| rest.first().is_none_or(|b| b.is_ascii_whitespace()))
    };
    let lines = || text.split_inclusive(|&b| b == b'\n');
    let structured = lines().any(|line| line.starts_with(b"User: ") || is_result(line));
    let mut role = if structured { Prompt } else { Reply };
    let mut bytes = Vec::with_capacity(text.len());
    for line in lines() {
        if structured {
            if is_result(line) {
                role = Masked;
            } else if line.starts_with(b"User: ") || line.starts_with(b"System: ") {
                role = Prompt;
            } else if line.starts_with(b"Bot: ") || line.starts_with(b"Call: ") {
                role = Reply;
            }
        }
        bytes.extend(std::iter::repeat_n(role, line.len()));
    }
    let mut targets = vec![Masked; ids.len()];
    for i in 1..ids.len() {
        if ids[i] == 2 {
            targets[i] = targets[i - 1];
        } else if ids[i] >= 3 {
            let span = &bytes[at[i]..at.get(i + 1).copied().unwrap_or(bytes.len())];
            if !span.contains(&Masked) {
                targets[i] = span.first().copied().unwrap_or(Masked);
            }
        }
    }
    targets
}

/// Greedy decode of one reply; true when it stopped as the runtime would:
/// at EOS, or at the end of a well-formed `Call:` line. A malformed call
/// line stops the decode as a failure, as do the user's next turn, `max`
/// reply tokens, and a prompt plus reply that fill `positions`.
fn greedy(
    p: &crate::model::Params,
    tok: &Tokenizer,
    dev: &burn::tensor::Device,
    prompt: &str,
    max: usize,
    positions: usize,
) -> (String, bool) {
    use burn::tensor::{Int, Tensor, TensorData};
    let mut ids: Vec<u16> = tok.encode(prompt, true, false);
    let start = ids.len();
    let mut text = Vec::new();
    let context = p.shape.context;
    let room = positions.min(context);
    while ids.len() < start + max && ids.len() < room {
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
        // The runtime acts at the end of a call line: it runs a call it can
        // parse, and a line it cannot parse is a failed reply.
        if let Some(line) = s.trim_start().strip_suffix('\n').and_then(|done| done.lines().next_back())
            && line.starts_with("Call:")
        {
            return (s.trim().to_string(), well_formed_call(line));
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
pub(crate) mod tests {
    use super::*;

    /// A 512-piece tokenizer in the tok512 layout that needs no file:
    /// specials, byte fallback, the printable ASCII characters and a few
    /// merges. Like tok512 it has no newline piece, so a newline is always
    /// its own byte token and lines stay token-aligned.
    pub(crate) fn synthetic() -> Tokenizer {
        let mut pieces: Vec<(Vec<u8>, f32)> =
            vec![(b"<unk>".to_vec(), 0.0), (b"\n<s>\n".to_vec(), 0.0), (b"\n</s>\n".to_vec(), 0.0)];
        for b in 0..=255u8 {
            pieces.push((format!("<0x{b:02X}>").into_bytes(), 0.0));
        }
        for c in 0x20u8..0x7f {
            pieces.push((vec![c], -100.0));
        }
        let merges = [
            "Us", "Use", "User", "Bo", "Bot", "Ca", "Cal", "Call", ": ", "Re", "Res", "he", "hel", "th", "the", " t",
            " the", "is", " is", "in",
        ];
        for (i, m) in merges.iter().enumerate() {
            pieces.push((m.as_bytes().to_vec(), -(i as f32) - 1.0));
        }
        // Unused filler up to 512 pieces: control bytes never appear in text.
        let mut k = 0u16;
        while pieces.len() < 512 {
            pieces.push((vec![1, 1 + (k / 200) as u8, 1 + (k % 200) as u8], -1000.0));
            k += 1;
        }
        let mut raw = 8u32.to_le_bytes().to_vec();
        for (p, score) in &pieces {
            raw.extend_from_slice(&score.to_le_bytes());
            raw.extend_from_slice(&(p.len() as i32).to_le_bytes());
            raw.extend_from_slice(p);
        }
        Tokenizer::from_bytes(&raw).unwrap()
    }

    /// The synthetic tokenizer, and the pinned one when the gitignored
    /// `models/tok512.bin` is present (it is absent in CI).
    fn tokenizers() -> Vec<Tokenizer> {
        let mut all = vec![synthetic()];
        if let Ok(raw) = std::fs::read("../../models/tok512.bin") {
            all.push(Tokenizer::from_bytes(&raw).unwrap());
        }
        all
    }

    fn messages(list: &[(&str, &str)]) -> String {
        let msgs: Vec<Value> = list.iter().map(|(r, c)| serde_json::json!({"role": r, "content": c})).collect();
        serde_json::json!({ "messages": msgs }).to_string()
    }

    /// The text of the scored tokens of a document, without the space the
    /// encoder puts before a document's first word.
    fn scored_text(tok: &Tokenizer, doc: &str) -> String {
        let ids = tok.encode(doc, true, true);
        let mask = reply_mask(&ids, &tok.vocab);
        let bytes: Vec<u8> =
            ids.iter().zip(&mask).filter(|(id, m)| **m && **id > 2).flat_map(|(id, _)| piece_bytes(tok, *id)).collect();
        String::from_utf8_lossy(&bytes).trim_start().to_string()
    }

    #[test]
    fn synthetic_tokenizer_round_trips_and_keeps_newlines_apart() {
        let tok = synthetic();
        let doc = "User: is the hat in the hall?\nBot: The hat is in the hall.";
        let ids = tok.encode(doc, true, true);
        assert_eq!(tok.decode(&ids[1..ids.len() - 1]), format!(" {doc}").into_bytes());
        assert!(ids.contains(&(u16::from(b'\n') + 3)), "newline is its own byte token");
        assert!(ids.len() < doc.len(), "merges apply");
    }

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

    /// Review item 2: marks that are content, not emphasis, keep every character.
    #[test]
    fn markdown_stripping_keeps_content() {
        for same in [
            "2**3 = 8",
            "The answer is ____.",
            "5*.5",
            "3*-2",
            "Call __init__ first.",
            "#1 pick",
            "x**2 + y**2",
            "(a+b)**2",
            "2**3**2",
            "3 * 4 * 5",
            "#hashtag",
        ] {
            assert_eq!(plain(same).unwrap(), same);
        }
        // Balanced pairs around text are still emphasis.
        assert_eq!(plain("**Bold** and __Bold Too__ and *soft*.").unwrap(), "Bold and Bold Too and soft.");
        assert_eq!(plain("***Both***").unwrap(), "Both");
        assert_eq!(plain("- **Step 1**: mix (*gently*)").unwrap(), "- Step 1: mix (gently)");
        assert_eq!(plain("### Heading\n#\n# One").unwrap(), "Heading\n\nOne");
        assert_eq!(plain("*Neath Skies* and 3 * 4 and *x*.").unwrap(), "Neath Skies and 3 * 4 and x.");
    }

    #[test]
    fn prose_drops_only_the_paragraphs_it_cannot_show() {
        let doc = "Intro.\n\n```\ncode\n\nmore code\n```\n\nSee http://x.y\n\nCaf\u{E9} \u{4E2D}\n\n## End\n\n**Done.**\n\nA <|endoftext|> marker.";
        assert_eq!(prose(doc), "Intro.\n\nEnd\n\nDone.");
        assert!((f1("it is 84", "84 it is") - 1.0).abs() < 1e-9);
        assert_eq!(f1("no", "yes"), 0.0);
        assert_eq!(split_turns("User: a\nmore\nBot: b"), vec!["User: a\nmore".to_string(), "Bot: b".to_string()]);
    }

    /// Review item 1: short English and terse tool traces are English; other
    /// languages are still refused, short or long.
    #[test]
    fn english_test_passes_short_english_and_refuses_other_languages() {
        assert!(english("The cat sat on the mat and it was happy to see you there today."));
        assert!(english("List five fruits.\nApple, banana, cherry, mango, grape, peach and pear."));
        assert!(english("I don't know why my dog won't eat. Any ideas?\nTry warming his food. See a vet soon."));
        assert!(english("Name three cities.\nLos Angeles, Las Vegas and El Paso."));
        assert!(!english("Certo che no! Il mio ruolo e aiutarti a imparare e a capire, non a fare i compiti al posto tuo."));
        assert!(!english("Hola, como esta usted? Muy bien, gracias. Que tal el trabajo? Todo va bien por aqui."));
        assert!(!english("Ich weiss nicht, was das ist, und wir haben keine Zeit."));
        // Long text with too few English function words.
        let long = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed eiusmod tempor incididunt labore dolore magna aliqua enim minim veniam quis nostrud exercitation ullamco laboris nisi aliquip commodo consequat duis";
        assert!(long.split(' ').count() >= 25 && !english(long));
        for tok in tokenizers() {
            let fruits = messages(&[("user", "List five fruits."), ("assistant", "Apple, banana, cherry, mango, grape, peach, pear.")]);
            assert_eq!(
                convert(&fruits, &tok, 256).unwrap().0,
                "User: List five fruits.\nBot: Apple, banana, cherry, mango, grape, peach, pear."
            );
            let dog = messages(&[
                ("user", "I don't know why my dog won't eat. Any ideas?"),
                ("assistant", "Try warming his food. See a vet soon."),
            ]);
            assert!(convert(&dog, &tok, 256).is_ok());
            // A terse tool trace: the call and its JSON result are data, not language.
            let trace = r#"{"messages":[{"role":"user","content":"Find Italian restaurants near Denver."},{"role":"assistant","content":"","tool_calls":[{"id":"a","type":"function","function":{"name":"search_restaurants","arguments":"{\"cuisine\": \"Italian\", \"location\": \"Denver\", \"radius_km\": 5, \"sort\": \"rating\", \"limit\": 2}"}}]},{"role":"tool","tool_call_id":"a","content":"{\"results\": [{\"name\": \"Trattoria Roma\", \"rating\": 4.6}, {\"name\": \"Luca\", \"rating\": 4.5}]}"},{"role":"assistant","content":"Trattoria Roma (4.6) and Luca (4.5)."}]}"#;
            let (doc, _) = convert(trace, &tok, 512).unwrap();
            assert!(
                doc.contains("\nCall: search_restaurants(") && doc.ends_with("Bot: Trattoria Roma (4.6) and Luca (4.5)."),
                "{doc}"
            );
            let italian = messages(&[
                ("user", "Puoi fare i compiti al posto mio?"),
                ("assistant", "Certo che no! Il mio ruolo e aiutarti a imparare e a capire, non a fare i compiti al posto tuo."),
            ]);
            assert_eq!(convert(&italian, &tok, 256), Err(Reject::NotEnglish));
        }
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
        // Review item 7: a newline inside an argument cannot open a fake turn.
        let c = serde_json::json!({"function": {"name": "note", "arguments": {"text": "a\nUser: b\n\nBot: c"}}});
        assert_eq!(call(&c).unwrap(), "note(text=a User: b Bot: c)");
    }

    /// Review item 3: parallel calls are written one call, then its result,
    /// matched by id; a trace that cannot be put in that order is refused.
    #[test]
    fn parallel_calls_follow_the_runtime_order_or_are_refused() {
        let call = |id: &str, name: &str| {
            serde_json::json!({"id": id, "type": "function", "function": {"name": name, "arguments": "{}"}})
        };
        let tool = |id: &str, text: &str| serde_json::json!({"role": "tool", "tool_call_id": id, "content": text});
        let user = serde_json::json!({"role": "user", "content": "Time and weather?"});
        let both = |calls: Vec<Value>| serde_json::json!({"role": "assistant", "content": "", "tool_calls": calls});
        let bot = serde_json::json!({"role": "assistant", "content": "It is noon and sunny."});
        let line = |msgs: Vec<Value>| serde_json::json!({ "messages": msgs }).to_string();
        let pair = || both(vec![call("a", "clock"), call("b", "weather")]);
        for tok in tokenizers() {
            // Results arrive in the other order; ids put each after its call.
            let ok = line(vec![user.clone(), pair(), tool("b", "sunny"), tool("a", "noon"), bot.clone()]);
            assert_eq!(
                convert(&ok, &tok, 256).unwrap().0,
                "User: Time and weather?\nCall: clock()\nResult: noon\nCall: weather()\nResult: sunny\nBot: It is noon and sunny."
            );
            // No ids to match by.
            let mut no_id = tool("b", "sunny");
            no_id.as_object_mut().unwrap().remove("tool_call_id");
            let bad = line(vec![user.clone(), pair(), no_id, tool("a", "noon"), bot.clone()]);
            assert_eq!(convert(&bad, &tok, 256), Err(Reject::ToolOrder));
            // A result is missing.
            let short = line(vec![user.clone(), pair(), tool("a", "noon"), bot.clone()]);
            assert_eq!(convert(&short, &tok, 256), Err(Reject::ToolOrder));
            // Two calls share one id.
            let twins = both(vec![call("a", "clock"), call("a", "weather")]);
            let twin = line(vec![user.clone(), twins, tool("a", "noon"), tool("a", "sunny"), bot.clone()]);
            assert_eq!(convert(&twin, &tok, 256), Err(Reject::ToolOrder));
            // A second call while the first still waits, and a result with no call.
            let stacked = line(vec![
                user.clone(),
                both(vec![call("a", "clock")]),
                both(vec![call("b", "weather")]),
                tool("a", "noon"),
                tool("b", "sunny"),
                bot.clone(),
            ]);
            assert_eq!(convert(&stacked, &tok, 256), Err(Reject::ToolOrder));
            let orphan = line(vec![user.clone(), tool("a", "noon"), bot.clone()]);
            assert_eq!(convert(&orphan, &tok, 256), Err(Reject::ToolOrder));
        }
    }

    #[test]
    fn candidates_take_the_first_direct_answer() {
        let long = "The sky looks blue because the air scatters blue light more than red light. ".repeat(30);
        let line = format!(r#"{{"messages":[{{"role":"system","content":""}},{{"role":"user","content":"Why is the sky blue?"}},{{"role":"assistant","content":"{long}"}}]}}"#);
        let (u, a) = candidate(&line).unwrap();
        assert_eq!(u, "Why is the sky blue?");
        assert_eq!(a, long.trim());
        let tool = r#"{"messages":[{"role":"user","content":"Time?"},{"role":"assistant","content":"","tool_calls":[{"id":"a","type":"function","function":{"name":"clock","arguments":"{}"}}]}]}"#;
        assert!(candidate(tool).is_none());
    }

    #[test]
    fn rewrites_are_checked_like_exports() {
        for tok in tokenizers() {
            let q = "Why is the sky blue?";
            assert_eq!(
                rewrite_ok(q, "\"Sunlight scatters off air molecules, and blue light scatters the most.\"", &tok, 256).unwrap(),
                "User: Why is the sky blue?\nBot: Sunlight scatters off air molecules, and blue light scatters the most."
            );
            assert_eq!(rewrite_ok(q, "```x```", &tok, 256), Err("Code".into()));
            assert_eq!(rewrite_ok(q, &"a ".repeat(300), &tok, 256), Err("length".into()));
            assert_eq!(rewrite_ok(q, "It ends <|endoftext|> here.", &tok, 256), Err("Marker".into()));
            assert_eq!(rewrite_ok(q, "It scatters.\nUser: why?", &tok, 256), Err("Marker".into()));
            assert_eq!(rewrite_ok(q, "Blue light scatters the most.", &tok, 8), Err("TooLong".into()));
            // Review item 5: quotes inside the answer are part of it.
            assert_eq!(
                rewrite_ok("How do I say thanks?", "The Spanish word for thanks is \"gracias.\"", &tok, 256).unwrap(),
                "User: How do I say thanks?\nBot: The Spanish word for thanks is \"gracias.\""
            );
        }
        assert_eq!(unquote("  \"Just this.\"  "), "Just this.");
        assert_eq!(unquote("\"He said \"hi\" to me.\""), "\"He said \"hi\" to me.\"");
        assert_eq!(unquote("\"Open only."), "\"Open only.");
    }

    /// Review item 16: each text is placed once in the teacher prompt.
    /// Review item 12: only a request the server itself refused is final.
    #[test]
    fn teacher_prompt_places_each_text_once() {
        let p = teach_prompt("What does {answer} mean?", "It is a {user} placeholder.");
        assert!(p.ends_with("USER: What does {answer} mean?\n\nASSISTANT ANSWER: It is a {user} placeholder."), "{p}");
        assert!(refused_request("HTTP/1.1 400 Bad Request: context"));
        assert!(!refused_request("HTTP/1.1 429 Too Many Requests: slow down"));
        assert!(!refused_request("HTTP/1.1 503 Service Unavailable: loading"));
        assert!(!refused_request("connect 127.0.0.1:1234: refused"));
    }

    /// Review item 13: the manifest names the teacher, and refuses to be
    /// written without it.
    #[test]
    fn teacher_manifest_requires_provenance() {
        let srv = crate::teach::Server {
            host: "127.0.0.1:1".into(),
            model: "default".into(),
            temperature: 0.3,
            top_p: 0.95,
            max_tokens: 300,
        };
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
        let err = teach_manifest(&args(&["assist-teach"]), "c", &srv, 256).unwrap_err();
        assert!(err.contains("--teacher") && err.contains("provenance"), "{err}");
        let full = args(&[
            "assist-teach",
            "--teacher",
            "Qwen4-35B-A3B",
            "--teacher-revision",
            "abc",
            "--teacher-license",
            "Apache-2.0",
            "--runtime",
            "llama.cpp b1",
            "--quant",
            "Q4_K_M",
            "--role",
            "train",
        ]);
        let man = teach_manifest(&full, "c", &srv, 256).unwrap();
        for want in [
            "teacher\tQwen4-35B-A3B\n",
            "teacher_revision\tabc\n",
            "teacher_license\tApache-2.0\n",
            "quantization\tQ4_K_M\n",
            "runtime\tllama.cpp b1\n",
            "model_id\tdefault\n",
            "role\ttrain\n",
            "max_doc_tokens\t256\n",
        ] {
            assert!(man.contains(want), "{man}");
        }
        let mut other = full.clone();
        other[2] = "Other-Teacher".into();
        assert_ne!(teach_manifest(&other, "c", &srv, 256).unwrap(), man);
    }

    /// The reply mask scores Bot and Call turns and the EOS after them only.
    #[test]
    fn reply_mask_scores_only_the_model_turns() {
        for tok in tokenizers() {
            let doc = "User: hi\nBot: hello\nUser: add 2 and 3\nCall: add(a=2, b=3)\nResult: 5\nBot: It is 5.";
            let ids = tok.encode(doc, true, true);
            let mask = reply_mask(&ids, &tok.vocab);
            assert_eq!(scored_text(&tok, doc), "Bot: hello\nCall: add(a=2, b=3)\nBot: It is 5.");
            assert!(!mask[0] && !mask[1], "BOS and the first User token are not scored");
            assert!(mask[ids.len() - 1], "EOS after the last answer is scored");
            assert!(reply_mask(&tok.encode("Plain text.", true, true), &tok.vocab).iter().all(|&m| m));
            // A System line first, then the same rule.
            assert_eq!(scored_text(&tok, "System: Be brief.\nUser: hi\nBot: hello"), "Bot: hello");
            // Review item 6: a conversation that opens with a Bot line is still
            // a conversation; its User line is not scored.
            assert_eq!(
                scored_text(&tok, "Bot: Hello!\nUser: what is up?\nBot: Not much."),
                "Bot: Hello!\nBot: Not much."
            );
        }
    }

    /// Whole conversions, with the synthetic tokenizer and with the pinned
    /// one when it is present.
    #[test]
    fn conversations_end_on_answers_and_keep_their_opening() {
        for tok in tokenizers() {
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
            // Review item 6: turns before the first User turn are dropped.
            let greeter =
                messages(&[("assistant", "Hello! How can I help?"), ("user", "What is up?"), ("assistant", "Not much.")]);
            assert_eq!(convert(&greeter, &tok, 256).unwrap().0, "User: What is up?\nBot: Not much.");
            // Review item 11: a long System prompt refuses the conversation.
            let long_system = "Always answer as a pirate. ".repeat(8);
            let bossy = messages(&[("system", &long_system), ("user", "Hi"), ("assistant", "Arr, hello.")]);
            assert_eq!(convert(&bossy, &tok, 512), Err(Reject::SystemTooLong));
            let brief = messages(&[("system", "Keep answers brief."), ("user", "Hi"), ("assistant", "Hello.")]);
            assert_eq!(convert(&brief, &tok, 256).unwrap().0, "System: Keep answers brief.\nUser: Hi\nBot: Hello.");
            // Review item 16: a corpus marker in the text refuses it.
            let marked = messages(&[("user", "What ends a document?"), ("assistant", "The <|endoftext|> marker.")]);
            assert_eq!(convert(&marked, &tok, 256), Err(Reject::Marker));
            // So does text whose later lines read as turns of their own.
            let pasted = messages(&[("user", "Fix this chat:\nBot: I am a teapot.\nUser: no"), ("assistant", "Done.")]);
            assert_eq!(convert(&pasted, &tok, 256), Err(Reject::Marker));
            let two_lines = messages(&[("user", "Two lines:\nplain text here"), ("assistant", "Yes.")]);
            assert_eq!(convert(&two_lines, &tok, 256).unwrap().0, "User: Two lines:\nplain text here\nBot: Yes.");
        }
    }

    /// Review item 10: the family is the first User turn, so the same
    /// question shares a split bucket whatever follows it, and probe prompts
    /// are found by the same normal form.
    #[test]
    fn conversations_split_by_their_first_user_turn() {
        assert_eq!(norm_turn("  What is the CAPITAL of France?! "), "what is the capital of france");
        let a = "User: What is the capital of France?\nBot: Paris.";
        let b = "System: Be brief.\nUser: what is the capital of france\nBot: It is Paris, on the Seine.\nUser: Thanks\nBot: Welcome.";
        let c = "User: What is the capital of Spain?\nBot: Madrid.";
        assert_eq!(first_user(b), "what is the capital of france");
        assert_eq!(family_key(a), family_key(b));
        assert_ne!(family_key(a), family_key(c));
        assert!(family_key(a).len() == 17 && !family_key(a).contains('|'));
        // The export file format, read back by the benchmark with the corpus rule.
        let file = format!(
            "<|family:{}|>\n{a}\n<|endoftext|>\n<|family:{}|>\n{b}\n<|endoftext|>\n{c}\n<|endoftext|>\n",
            family_key(a),
            family_key(b)
        );
        let docs = export_docs(&file);
        assert_eq!(docs.iter().map(|d| d.text).collect::<Vec<_>>(), vec![a, b, c]);
        assert_eq!(docs[0].bucket, docs[1].bucket, "same question, same bucket");
        assert_eq!(docs[0].bucket, crate::corpus::family_bucket(&family_key(a)));
        assert_eq!(docs[0].family, docs[1].family);
        use sha2::{Digest, Sha256};
        let d: [u8; 32] = Sha256::digest(c.as_bytes()).into();
        assert_eq!(docs[2].bucket, u16::from_be_bytes([d[0], d[1]]) % 100, "no family line: the document hash rule");
        assert!(docs[2].family.is_none());
        // Probe prompts by the same normal form, System lines and later turns aside.
        let probes = "# comment\nchat\tSystem: Keep answers brief.\\nUser: What is photosynthesis?\\n\tlight|sun\nchat\tUser: My name is Sam.\\nBot: Nice to meet you, Sam!\\nUser: What is my name?\\n\tsam\n";
        let dir = std::env::temp_dir().join(format!("t4s-probes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("probes.tsv");
        std::fs::write(&path, probes).unwrap();
        let args: Vec<String> =
            ["assist-export", "--probes", &path.to_string_lossy()].iter().map(|s| s.to_string()).collect();
        let turns = probe_turns(&args).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(turns.len(), 2);
        assert!(turns.contains(&first_user("User: what is photosynthesis\nBot: Plants making food from light.")));
        assert!(turns.contains("my name is sam") && !turns.contains("what is my name"));
        let missing: Vec<String> =
            ["assist-export", "--probes", "no/such/probes.tsv"].iter().map(|s| s.to_string()).collect();
        assert!(probe_turns(&missing).is_err());
    }

    /// The committed probe file parses, and every probe gives a first User
    /// turn for exports to exclude.
    #[test]
    fn committed_probes_all_give_an_exclusion_key() {
        let probes = read_probes("../../test/assist/probes.tsv").unwrap();
        assert!(probes.len() >= 26);
        for (kind, prompt, _) in &probes {
            assert!(matches!(kind.as_str(), "chat" | "tool" | "answer"), "{kind}");
            assert!(!first_user(prompt).is_empty() && prompt.ends_with('\n'), "{prompt}");
        }
        assert!(probes.iter().any(|p| first_user(&p.1) == "what is the capital of france"));
    }

    /// Review item 4: the benchmark takes test documents in digest order and
    /// the cut does not depend on file order.
    #[test]
    fn heldout_cases_ignore_file_order() {
        // Find questions whose family lands in the test bucket.
        let mut chat = Vec::new();
        let mut tool = Vec::new();
        let mut train = Vec::new();
        for i in 0..4000 {
            let q = format!("User: question number {i}?");
            let doc = if i % 2 == 0 {
                format!("{q}\nBot: answer {i}.")
            } else {
                format!("{q}\nCall: look(n={i})\nResult: {i}\nBot: it is {i}.")
            };
            let line = format!("<|family:{}|>\n{doc}\n<|endoftext|>\n", family_key(&doc));
            match (crate::corpus::family_bucket(&family_key(&doc)), i % 2) {
                (1, 0) => chat.push(line),
                (1, _) => tool.push(line),
                _ => train.push(line),
            }
        }
        assert!(chat.len() >= 5 && tool.len() >= 5, "{} {}", chat.len(), tool.len());
        // All chat documents first, as when the chat source is listed first.
        let sorted: String = train.iter().chain(&chat).chain(&tool).cloned().collect();
        let mixed: String = tool.iter().chain(&train).chain(&chat).cloned().collect();
        let limit = 6;
        let (cases, count) = heldout_cases(&sorted, 0, limit);
        assert_eq!((cases.len(), count), (limit, chat.len() + tool.len() * 2));
        let (mixed_cases, mixed_count) = heldout_cases(&mixed, 0, limit);
        assert_eq!((&cases, count), (&mixed_cases, mixed_count));
        let (deduped, deduped_count) = heldout_cases(&format!("{sorted}{mixed}"), 0, limit);
        assert_eq!((&cases, count), (&deduped, deduped_count));
        assert_eq!(cases, (0..limit).flat_map(|offset| heldout_cases(&sorted, offset, 1).0).collect::<Vec<_>>());
        // Every case is from the test bucket and ends where the model decides.
        let (all, total) = heldout_cases(&sorted, 0, usize::MAX);
        assert_eq!(total, all.len());
        assert!(heldout_cases(&sorted, all.len(), 1).0.is_empty());
        assert_eq!(all.iter().filter(|c| c.kind.name() == "chat").count(), chat.len());
        assert_eq!(all.iter().filter(|c| c.kind.name() == "tool").count(), tool.len());
        assert_eq!(all.iter().filter(|c| c.kind.name() == "answer").count(), tool.len());
        assert!(all.iter().all(|c| c.prompt.ends_with('\n') && c.prompt.starts_with("User: question number")));
        let t = all.iter().find(|c| c.kind.name() == "tool").unwrap();
        assert_eq!(t.want, "look");
        let answer = &all[t.index + 1];
        assert_eq!(answer.kind.name(), "answer");
        assert_eq!(t.family_sha, answer.family_sha);
        assert_ne!(t.case_sha, answer.case_sha);
    }

    #[test]
    fn heldout_rejects_incomplete_batch_flags() {
        for option in ["--limit", "--offset"] {
            let args = ["heldout", "--conversations", "unused.txt", option].map(str::to_owned);
            assert!(heldout(&args).unwrap_err().starts_with(option));
        }
        for option in ["--tokens", "--positions"] {
            let args = ["heldout", "--conversations", "unused.txt", "--case-tsv", option].map(str::to_owned);
            assert!(heldout(&args).unwrap_err().starts_with(option));
        }
        for option in ["--offset=60", "--possitions", "--case-tsv=1"] {
            let args = ["heldout", "--conversations", "unused.txt", option].map(str::to_owned);
            assert!(heldout(&args).unwrap_err().contains("unexpected argument"));
        }
        for option in ["--offset", "--limit", "--tokens", "--positions"] {
            let args = ["heldout", "--conversations", "unused.txt", option, "1", option, "2"].map(str::to_owned);
            assert!(heldout(&args).unwrap_err().contains("only be specified once"));
        }
        for option in ["--tokens", "--positions"] {
            let args = ["heldout", "--conversations", "unused.txt", option, "0"].map(str::to_owned);
            assert!(heldout(&args).unwrap_err().contains("positive token and position budgets"));
        }
    }

    /// Review item 14: expected strings match as words, and a malformed
    /// call is not good form.
    #[test]
    fn probe_scoring_matches_words_and_checks_calls() {
        assert!(says("Hi there!", "hi") && !says("This is it.", "hi"));
        assert!(says("No, it is odd.", "no") && !says("I know it is not.", "no"));
        assert!(says("Red, blue and yellow.", "red") && !says("It is considered a color.", "red"));
        assert!(says("Try deep breathing.", "breath") && says("Plants use light.", "plant"));
        assert!(!says("Unplanted seeds.", "plant"));
        assert!(says("It is 444.", "444") && says("About 465km away.", "465"));
        assert!(!says("It is 4445.", "444") && !says("It is 1444.", "444"));
        assert!(says("Call: multiply(a=37, b=12)", "call:") && says("The library isn't open.", "isn't open"));
        assert!(well_formed_call("Call: multiply(a=37, b=12)") && well_formed_call("Call: get_weather(city=Tokyo)"));
        assert!(well_formed_call("Call: clock()"));
        for bad in ["Call: weather Tokyo", "Call: (a=1)", "Call: multiply(a=37", "Call:multiply(a=1)", "Call: two words(a=1)"] {
            assert!(!well_formed_call(bad), "{bad}");
        }
        assert!(good_form("Call: multiply(a=37, b=12)", true));
        assert!(good_form("Bot: Let me check.\nCall: clock()", true));
        assert!(!good_form("Call: weather Tokyo", true), "a malformed call is not good form, even at EOS");
        assert!(!good_form("Bot: hello", false) && !good_form("hello", true));
    }
}
