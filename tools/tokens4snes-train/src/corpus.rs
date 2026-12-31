//! Corpus preparation: tokenized, split and hashed training data.

use crate::ckpt::sha256_hex;
use crate::tok::{EXPECTED_SHA256, Tokenizer};
use crate::flag;
use std::fmt::Write as _;
use std::path::PathBuf;

#[path = "../../corpus_reader.rs"]
mod corpus_reader;
#[path = "../../reply_mask.rs"]
mod reply_labels;
pub(crate) use reply_labels::{decoded_target_offsets, reply_mask};
pub use corpus_reader::CorpusSplit as Split;

pub fn tokenizer(args: &[String]) -> Result<Tokenizer, String> {
    let path = PathBuf::from(flag(args, "--tokenizer").unwrap_or("models/tok512.bin".into()));
    let raw = std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if sha256_hex(&raw) != EXPECTED_SHA256 {
        return Err("tokenizer SHA-256 differs from the pinned tok512.bin".into());
    }
    Tokenizer::from_bytes(&raw)
}

/// Reproduce the CLI's `student-warmup` file for the same shard, so the two
/// encoders can be compared byte for byte on real stories.
pub fn warmup_tsv(args: &[String]) -> Result<String, String> {
    let input = flag(args, "--input").ok_or("missing --input")?;
    let revision = flag(args, "--revision").ok_or("missing --revision")?;
    let raw = std::fs::read(&input).map_err(|e| format!("read {input}: {e}"))?;
    let hash = sha256_hex(&raw);
    let tok = tokenizer(args)?;
    let text = std::str::from_utf8(&raw).map_err(|_| "shard needs UTF-8")?;
    let mut stories: Vec<&str> = text.split("<|endoftext|>").map(str::trim).collect();
    if stories.pop() != Some("") {
        return Err("incomplete final story".into());
    }
    let mut out = format!(
        "t4s-warmup-v1\ttrain\troneneldan/TinyStories/TinyStoriesV2-GPT4-train.txt\t{revision}\t{hash}\t{EXPECTED_SHA256}\n"
    );
    for (id, story) in stories.iter().enumerate() {
        let ids = tok.encode(story, true, true);
        let starts = (0..ids.len().saturating_sub(1)).step_by(63);
        for (index, start) in starts.enumerate() {
            write!(out, "{id}\t{index}").unwrap();
            for t in &ids[start..ids.len().min(start + 64)] {
                write!(out, "\t{t}").unwrap();
            }
            out.push('\n');
        }
    }
    let digest = sha256_hex(out.as_bytes());
    if let Some(path) = flag(args, "--out") {
        crate::write_new(&path, out.as_bytes())?;
    }
    Ok(format!("{} stories, warmup TSV SHA-256 {digest}", stories.len()))
}

/// Print the schema and a few values of one parquet file.
pub fn inspect(args: &[String]) -> Result<String, String> {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    let input = flag(args, "--input").ok_or("missing --input")?;
    let file = std::fs::File::open(&input).map_err(|e| format!("open {input}: {e}"))?;
    let reader = SerializedFileReader::new(file).map_err(|e| e.to_string())?;
    let meta = reader.metadata();
    let mut out = format!("{} rows in {} row groups\n", meta.file_metadata().num_rows(), meta.num_row_groups());
    for col in meta.file_metadata().schema_descr().columns() {
        writeln!(out, "column {} {:?}", col.name(), col.physical_type()).unwrap();
    }
    if let Some(rg) = meta.row_groups().first() {
        writeln!(out, "compression {:?}", rg.column(0).compression()).unwrap();
    }
    let rows: usize = flag(args, "--rows").and_then(|v| v.parse().ok()).unwrap_or(2);
    for row in reader.get_row_iter(None).map_err(|e| e.to_string())?.take(rows) {
        let row = row.map_err(|e| e.to_string())?;
        for (name, field) in row.get_column_iter() {
            let mut text = field.to_string();
            if text.len() > 300 {
                let mut cut = 300;
                while !text.is_char_boundary(cut) {
                    cut -= 1;
                }
                text.truncate(cut);
                text.push_str("...");
            }
            writeln!(out, "  {name}: {text}").unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}

/// Provenance recorded in every corpus manifest: source, revision, license
/// and, for synthetic text, the teacher model and its license.
fn provenance(args: &[String]) -> Result<String, String> {
    let get = |name: &str| flag(args, name).ok_or(format!("missing {name} (provenance is required)"));
    Ok(format!(
        "\nsource\t{}\nrevision\t{}\nlicense\t{}\nteacher\t{}\nteacher_license\t{}\nrole\t{}\n",
        get("--source")?,
        get("--revision")?,
        get("--license")?,
        get("--teacher")?,
        get("--teacher-license")?,
        get("--role")?,
    ))
}

impl Split {
    fn new() -> Self {
        Self { tokens: Vec::new(), starts: Vec::new(), bytes: Vec::new() }
    }

    fn push(&mut self, ids: &[u16], bytes: usize) {
        self.starts.push(self.tokens.len() as u64);
        self.tokens.extend_from_slice(ids);
        self.bytes.push(bytes as u32);
    }

    fn write(&self, dir: &std::path::Path, name: &str) -> Result<String, String> {
        let mut raw = Vec::with_capacity(self.tokens.len() * 2);
        for t in &self.tokens {
            raw.extend_from_slice(&t.to_le_bytes());
        }
        let mut index = Vec::with_capacity(self.starts.len() * 12);
        for (s, b) in self.starts.iter().zip(&self.bytes) {
            index.extend_from_slice(&s.to_le_bytes());
            index.extend_from_slice(&b.to_le_bytes());
        }
        crate::write_new(&dir.join(format!("{name}.tok")).to_string_lossy(), &raw)?;
        crate::write_new(&dir.join(format!("{name}.idx")).to_string_lossy(), &index)?;
        Ok(format!("{}\t{}\t{}", sha256_hex(&raw), sha256_hex(&index), self.tokens.len()))
    }

    fn write_mask(&self, dir: &std::path::Path, name: &str, vocab: &[Vec<u8>]) -> Result<String, String> {
        let mut flags = vec![false; self.tokens.len()];
        for d in 0..self.starts.len() {
            let at = self.starts[d] as usize;
            let doc = self.doc(d);
            flags[at..at + doc.len()].copy_from_slice(&crate::assist::reply_mask(doc, vocab));
        }
        let bitset = crate::corpus_mmap::ReplyBitset::from_bools(&flags);
        let bytes = bitset.as_bytes();
        crate::write_new(&dir.join(format!("{name}.mask")).to_string_lossy(), bytes)?;
        Ok(sha256_hex(bytes))
    }

    pub fn read(dir: &std::path::Path, name: &str) -> Result<Self, String> {
        let path = dir.join("manifest.tsv");
        match std::fs::read(&path) {
            Ok(manifest) => Self::read_with_manifest(dir, name, &manifest),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (tokens, index) = read_split_files(dir, name)?;
                let split = corpus_reader::read_split_bytes(name, &tokens, &index)?;
                eprintln!("{}: unverified legacy {name} split (no manifest.tsv)", dir.display());
                Ok(split)
            }
            Err(e) => Err(format!("read {}: {e}", path.display())),
        }
    }

    /// Load the split with the exact manifest bytes recorded in the run identity.
    pub fn read_with_manifest(dir: &std::path::Path, name: &str, manifest: &[u8]) -> Result<Self, String> {
        let (tokens, index) = read_split_files(dir, name)?;
        corpus_reader::read_verified_split(manifest, name, &tokens, &index, EXPECTED_SHA256)
    }
}

fn read_split_files(dir: &std::path::Path, name: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    if !matches!(name, "train" | "dev" | "test") {
        return Err(format!("unknown corpus split {name:?}"));
    }
    let read = |suffix| {
        let path = dir.join(format!("{name}.{suffix}"));
        std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))
    };
    Ok((read("tok")?, read("idx")?))
}

/// Build a corpus from Cosmopedia parquet shards.
/// Keeps rows whose `format` is in --formats (default story_children),
/// drops exact duplicate texts, and assigns each text to dev (1%), test
/// (1%, sealed) or train by the first byte pair of its SHA-256, so the split
/// never depends on shard order or thread count.
pub fn build(args: &[String]) -> Result<String, String> {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::RowAccessor;
    let dir = PathBuf::from(flag(args, "--input").ok_or("missing --input directory")?);
    let out = PathBuf::from(flag(args, "--out").ok_or("missing --out directory")?);
    let formats: Vec<String> = flag(args, "--formats")
        .unwrap_or("story_children".into())
        .split(',')
        .map(String::from)
        .collect();
    let max_docs: usize = flag(args, "--max-docs").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let tok = tokenizer(args)?;
    // Texts that must never be trained on, such as an eval source.
    let mut exclude = std::collections::HashSet::new();
    if let Some(path) = flag(args, "--exclude") {
        let raw = std::fs::read(&path).map_err(|e| format!("read {path}: {e}"))?;
        let text = std::str::from_utf8(&raw).map_err(|_| "exclude file needs UTF-8")?;
        for story in text.split("<|endoftext|>").map(str::trim).filter(|s| !s.is_empty()) {
            use sha2::{Digest, Sha256};
            exclude.insert(<[u8; 32]>::from(Sha256::digest(story.as_bytes())));
        }
    }
    let provenance = provenance(args)?;
    let require_manifest = args.iter().any(|a| a == "--require-sealed-manifest");
    let (sealed_guard, sealed_notice) = crate::sealed::SealedGuard::discover_with_policy(
        flag(args, "--sealed-manifest").as_deref(),
        require_manifest,
    )?;
    if let Some(ref notice) = sealed_notice {
        eprintln!("{notice}");
    }
    if dir.is_file() {
        let mut report = build_text(
            &dir,
            &out,
            &tok,
            max_docs,
            &exclude,
            sealed_guard.as_ref(),
            &provenance,
        )?;
        if let Some(notice) = sealed_notice {
            report = format!("{notice}\n{report}");
        }
        return Ok(report);
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "parquet"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err("no parquet files".into());
    }
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    // Per file: (file hash, rows read, rows kept, encoded docs).
    type Doc = ([u8; 32], Vec<u16>, usize);
    type FileOut = Result<(String, usize, usize, Vec<Doc>), String>;
    let results: Vec<std::sync::Mutex<Option<FileOut>>> =
        files.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = files.get(i) else { break };
                let result = (|| -> FileOut {
                    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                    if let Some(guard) = sealed_guard.as_ref() {
                        guard.check_raw_file(&path.display().to_string(), &bytes)?;
                    }
                    let hash = sha256_hex(&bytes);
                    let reader = SerializedFileReader::new(bytes::Bytes::from(bytes)).map_err(|e| e.to_string())?;
                    let schema = reader.metadata().file_metadata().schema_descr();
                    let col = |name: &str| schema.columns().iter().position(|c| c.name() == name);
                    let (ti, fi) = (col("text").ok_or("no text column")?, col("format").ok_or("no format column")?);
                    let (mut read, mut docs) = (0, Vec::new());
                    for row in reader.get_row_iter(None).map_err(|e| e.to_string())? {
                        let row = row.map_err(|e| e.to_string())?;
                        read += 1;
                        let format = row.get_string(fi).map_err(|e| e.to_string())?;
                        if !formats.iter().any(|f| f == format) {
                            continue;
                        }
                        let text = row.get_string(ti).map_err(|e| e.to_string())?.trim();
                        if text.is_empty() {
                            continue;
                        }
                        if let Some(guard) = sealed_guard.as_ref() {
                            guard.check_document(&path.display().to_string(), text)?;
                        }
                        use sha2::{Digest, Sha256};
                        let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
                        docs.push((digest, tok.encode(text, true, true), text.len()));
                    }
                    let kept = docs.len();
                    Ok((hash, read, kept, docs))
                })();
                *results[i].lock().unwrap() = Some(result);
            });
        }
    });
    let mut seen = std::collections::HashSet::new();
    let (mut train, mut dev, mut test) = (Split::new(), Split::new(), Split::new());
    let mut manifest = String::from("file\tsha256\trows\tkept\n");
    let (mut rows, mut kept, mut dupes, mut docs_total) = (0, 0, 0, 0);
    for (path, slot) in files.iter().zip(results) {
        let (hash, read, k, docs) = slot.into_inner().unwrap().unwrap()?;
        writeln!(manifest, "{}\t{hash}\t{read}\t{k}", path.file_name().unwrap().to_string_lossy()).unwrap();
        rows += read;
        kept += k;
        for (digest, ids, bytes) in docs {
            if docs_total >= max_docs {
                break;
            }
            if exclude.contains(&digest) || !seen.insert(digest) {
                dupes += 1;
                continue;
            }
            docs_total += 1;
            let bucket = u16::from_be_bytes([digest[0], digest[1]]) % 100;
            match bucket {
                0 => dev.push(&ids, bytes),
                1 => test.push(&ids, bytes),
                _ => train.push(&ids, bytes),
            }
        }
    }
    let mut report = format!(
        "{} files, {rows} rows, {kept} kept by format {formats:?}, {dupes} duplicates dropped\n",
        files.len()
    );
    writeln!(manifest, "\nsplit\ttok_sha256\tidx_sha256\ttokens\tdocs").unwrap();
    let mut mask_lines = String::new();
    for (name, split) in [("train", &train), ("dev", &dev), ("test", &test)] {
        let line = split.write(&out, name)?;
        let mask_sha = split.write_mask(&out, name, &tok.vocab)?;
        writeln!(manifest, "{name}\t{line}\t{}", split.starts.len()).unwrap();
        writeln!(mask_lines, "mask_sha256.{name}\t{mask_sha}").unwrap();
        writeln!(report, "{name}: {} docs, {} tokens", split.starts.len(), split.tokens.len()).unwrap();
    }
    writeln!(manifest, "\ntokenizer\t{EXPECTED_SHA256}\nformats\t{}\nsplit_rule\tsha256(text)[0..2] mod 100: 0 dev, 1 test, else train\n{}", formats.join(","), mask_lines.trim_end()).unwrap();
    manifest.push_str(&provenance);
    crate::write_new(&out.join("manifest.tsv").to_string_lossy(), manifest.as_bytes())?;
    if let Some(notice) = sealed_notice {
        report = format!("{notice}\n{report}");
    }
    Ok(report)
}

/// A plain text file of stories separated by <|endoftext|>, as TinyStories
/// ships. Same dedupe and content-hash split as the parquet path.
fn build_text(
    path: &std::path::Path,
    out: &std::path::Path,
    tok: &Tokenizer,
    max_docs: usize,
    exclude: &std::collections::HashSet<[u8; 32]>,
    sealed_guard: Option<&crate::sealed::SealedGuard>,
    provenance: &str,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let label = path.display().to_string();
    if let Some(guard) = sealed_guard {
        guard.check_raw_file(&label, &raw)?;
    }
    let hash = sha256_hex(&raw);
    let text = std::str::from_utf8(&raw).map_err(|_| "input needs UTF-8")?;
    let stories: Vec<&str> =
        text.split("<|endoftext|>").map(str::trim).filter(|s| !s.is_empty()).take(max_docs).collect();
    if let Some(guard) = sealed_guard {
        for story in &stories {
            let body = match story.strip_prefix("<|family:").and_then(|r| r.split_once("|>")) {
                Some((_, rest)) => rest.trim(),
                None => *story,
            };
            guard.check_document(&label, body)?;
        }
    }
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let chunk = stories.len().div_ceil(threads).max(1);
    // (text digest, split bucket, token IDs, UTF-8 bytes) per document.
    type Encoded = ([u8; 32], u16, Vec<u16>, usize);
    let encoded: Vec<Vec<Encoded>> = std::thread::scope(|s| {
        let handles: Vec<_> = stories
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|t| {
                            // Generated documents carry `<|family:K|>` on their first line:
                            // the split follows the family, so paired twins never straddle it.
                            let (key, t) = match t.strip_prefix("<|family:").and_then(|r| r.split_once("|>")) {
                                Some((k, rest)) => (Some(k), rest.trim()),
                                None => (None, *t),
                            };
                            let digest: [u8; 32] = Sha256::digest(t.as_bytes()).into();
                            let bucket = match key {
                                Some(k) => family_bucket(k),
                                None => u16::from_be_bytes([digest[0], digest[1]]) % 100,
                            };
                            (digest, bucket, tok.encode(t, true, true), t.len())
                        })
                        .collect()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    let (mut train, mut dev, mut test) = (Split::new(), Split::new(), Split::new());
    let (mut dupes, mut excluded) = (0, 0);
    for (digest, bucket, ids, bytes) in encoded.into_iter().flatten() {
        if exclude.contains(&digest) {
            excluded += 1;
            continue;
        }
        if !seen.insert(digest) {
            dupes += 1;
            continue;
        }
        match bucket {
            0 => dev.push(&ids, bytes),
            1 => test.push(&ids, bytes),
            _ => train.push(&ids, bytes),
        }
    }
    let mut manifest = format!(
        "file\tsha256\tstories\tduplicates\texcluded\n{}\t{hash}\t{}\t{dupes}\t{excluded}\n",
        path.display(),
        stories.len()
    );
    let mut report = format!(
        "{} stories, {dupes} duplicates dropped, {excluded} excluded ({} texts in the exclude list)\n",
        stories.len(),
        exclude.len()
    );
    writeln!(manifest, "\nsplit\ttok_sha256\tidx_sha256\ttokens\tdocs").unwrap();
    let mut mask_lines = String::new();
    for (name, split) in [("train", &train), ("dev", &dev), ("test", &test)] {
        let line = split.write(out, name)?;
        let mask_sha = split.write_mask(out, name, &tok.vocab)?;
        writeln!(manifest, "{name}\t{line}\t{}", split.starts.len()).unwrap();
        writeln!(mask_lines, "mask_sha256.{name}\t{mask_sha}").unwrap();
        writeln!(report, "{name}: {} docs, {} tokens", split.starts.len(), split.tokens.len()).unwrap();
    }
    let has_family = stories.iter().any(|story| {
        story.strip_prefix("<|family:").is_some_and(|rest| rest.contains("|>"))
    });
    let split_key = if has_family {
        "family:<key> for tagged documents, text otherwise"
    } else {
        "text"
    };
    writeln!(manifest, "\ntokenizer\t{EXPECTED_SHA256}\nsplit_rule\tsha256({split_key})[0..2] mod 100: 0 dev, 1 test, else train\n{}", mask_lines.trim_end()).unwrap();
    manifest.push_str(provenance);
    crate::write_new(&out.join("manifest.tsv").to_string_lossy(), manifest.as_bytes())?;
    Ok(report)
}

pub(crate) use crate::assist::assistant_cases::family_bucket;

/// Count rows by (format, audience, seed_data) across parquet files, to see
/// which seeds a subset was generated from before choosing it.
pub fn stats(args: &[String]) -> Result<String, String> {
    use parquet::file::reader::{FileReader, SerializedFileReader};
    use parquet::record::RowAccessor;
    let dir = PathBuf::from(flag(args, "--input").ok_or("missing --input directory")?);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "parquet"))
        .collect();
    files.sort();
    let limit: usize = flag(args, "--files").and_then(|v| v.parse().ok()).unwrap_or(files.len());
    let mut counts: std::collections::BTreeMap<(String, String, String), (usize, i64)> = Default::default();
    for path in files.iter().take(limit) {
        let reader = SerializedFileReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let schema = reader.metadata().file_metadata().schema_descr();
        let col = |name: &str| schema.columns().iter().position(|c| c.name() == name);
        let (fi, ai, si, li) = (col("format"), col("audience"), col("seed_data"), col("text_token_length"));
        for row in reader.get_row_iter(None).map_err(|e| e.to_string())? {
            let row = row.map_err(|e| e.to_string())?;
            let get = |i: Option<usize>| i.and_then(|i| row.get_string(i).ok().cloned()).unwrap_or_default();
            let e = counts.entry((get(fi), get(ai), get(si))).or_default();
            e.0 += 1;
            e.1 += li.and_then(|i| row.get_long(i).ok()).unwrap_or(0);
        }
    }
    let mut out = format!("{} files\nformat\taudience\tseed_data\trows\tsource_tokens\n", limit.min(files.len()));
    for ((f, a, s), (n, t)) in counts {
        writeln!(out, "{f}\t{a}\t{s}\t{n}\t{t}").unwrap();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn build_text_fails_closed_when_training_input_matches_a_sealed_set() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "t4s-corpus-sealed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(crate::sealed::DEFAULT_MANIFEST);
        let guard = crate::sealed::SealedGuard::load(&manifest).unwrap();
        let tok = crate::assist::tests::synthetic();
        let exclude = std::collections::HashSet::new();
        let prov = "\nsource\tfixture\nrevision\t1\nlicense\tCC0\nteacher\tnone\nteacher_license\tn/a\nrole\ttest\n";

        // Planted leak: a sealed owner showcase prompt inside a training text file.
        let leaked = root.join("leaked.txt");
        std::fs::write(
            &leaked,
            "A clean harbor tale.\n<|endoftext|>\nrobot breakdancing on a New York street\n<|endoftext|>\n",
        )
        .unwrap();
        let err = build_text(
            &leaked,
            &root.join("out-leaked"),
            &tok,
            usize::MAX,
            &exclude,
            Some(&guard),
            prov,
        )
        .unwrap_err();
        assert!(err.contains("sealed leak"), "{err}");
        assert!(!root.join("out-leaked/manifest.tsv").exists());

        // Clean original training input succeeds.
        let clean = root.join("clean.txt");
        std::fs::write(
            &clean,
            "One quiet harbor morning by the pier.\n<|endoftext|>\nTwo timber skiffs waited beside the stone quay.\n<|endoftext|>\n",
        )
        .unwrap();
        build_text(
            &clean,
            &root.join("out-clean"),
            &tok,
            usize::MAX,
            &exclude,
            Some(&guard),
            prov,
        )
        .unwrap();
        assert!(root.join("out-clean/manifest.tsv").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn build_fails_closed_when_explicit_sealed_manifest_is_missing() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "t4s-corpus-missing-manifest-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let input = root.join("clean.txt");
        std::fs::write(&input, "One quiet harbor morning.\n<|endoftext|>\n").unwrap();
        let missing_manifest = root.join("does-not-exist.tsv");
        let missing_tok = root.join("tok.bin");
        // Verify discover_in warning and require_manifest behavior directly (corpus::build calls it).
        let (guard, notice) =
            crate::sealed::SealedGuard::discover_in(None, &root, &root, false).unwrap();
        assert!(guard.is_none());
        assert!(
            notice
                .as_deref()
                .is_some_and(|n| n.contains("WARNING: sealed manifest not found"))
        );
        assert!(crate::sealed::SealedGuard::discover_in(None, &root, &root, true).is_err());
        assert!(
            crate::sealed::SealedGuard::discover_in(
                Some(&missing_manifest.to_string_lossy()),
                &root,
                &root,
                true,
            )
            .is_err()
        );
        let _ = missing_tok;
        let _ = std::fs::remove_dir_all(&root);
    }
}
