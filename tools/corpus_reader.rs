//! Verified reader for the trainer's little-endian corpus splits.

use sha2::{Digest, Sha256};

const SPLIT_HEADER: &str = "split\ttok_sha256\tidx_sha256\ttokens\tdocs";
const SPLIT_NAMES: [&str; 3] = ["train", "dev", "test"];
const VOCAB_SIZE: u16 = 512;

/// A concatenated token stream plus per-document starts and source byte counts.
pub struct CorpusSplit {
    pub tokens: Vec<u16>,
    pub starts: Vec<u64>,
    pub bytes: Vec<u32>,
}

impl CorpusSplit {
    pub fn doc(&self, i: usize) -> &[u16] {
        let end = self
            .starts
            .get(i + 1)
            .map_or(self.tokens.len(), |&e| e as usize);
        &self.tokens[self.starts[i] as usize..end]
    }
}

struct SplitReceipt<'a> {
    token_hash: &'a str,
    index_hash: &'a str,
    tokens: usize,
    docs: usize,
}

fn is_sha256(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn matches_sha256(raw: &[u8], expected: &str) -> bool {
    let actual: String = Sha256::digest(raw)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    actual.eq_ignore_ascii_case(expected)
}

fn split_receipt<'a>(
    manifest: &'a [u8],
    name: &str,
    tokenizer: &str,
) -> Result<SplitReceipt<'a>, String> {
    let text = std::str::from_utf8(manifest).map_err(|_| "corpus manifest.tsv needs UTF-8")?;
    let mut lines = text.lines();
    if !lines.by_ref().any(|line| line == SPLIT_HEADER) {
        return Err("corpus manifest.tsv is missing its split table".into());
    }
    let mut seen = [false; SPLIT_NAMES.len()];
    let mut selected = None;
    for _ in SPLIT_NAMES {
        let line = lines
            .next()
            .ok_or("corpus manifest.tsv has an incomplete split table")?;
        let mut fields = line.split('\t');
        let split = fields.next().unwrap();
        let slot = SPLIT_NAMES
            .iter()
            .position(|&entry| entry == split)
            .ok_or_else(|| format!("corpus manifest.tsv has an unknown split {split:?}"))?;
        if std::mem::replace(&mut seen[slot], true) {
            return Err(format!("corpus manifest.tsv repeats the {split} split"));
        }
        let mut digest = || {
            fields
                .next()
                .filter(|hash| is_sha256(hash))
                .ok_or_else(|| format!("corpus manifest.tsv has an invalid {split} split digest"))
        };
        let token_hash = digest()?;
        let index_hash = digest()?;
        let mut count = || {
            fields
                .next()
                .and_then(|value| value.parse::<usize>().ok())
                .ok_or_else(|| format!("corpus manifest.tsv has an invalid {split} split count"))
        };
        let tokens = count()?;
        let docs = count()?;
        if tokens.checked_mul(2).is_none()
            || docs.checked_mul(12).is_none()
            || docs > u32::MAX as usize
            || docs > tokens / 2
            || (docs == 0) != (tokens == 0)
        {
            return Err(format!(
                "corpus manifest.tsv has inconsistent {split} split sizes"
            ));
        }
        if fields.next().is_some() {
            return Err(format!(
                "corpus manifest.tsv has extra fields for the {split} split"
            ));
        }
        if split == name {
            selected = Some(SplitReceipt {
                token_hash,
                index_hash,
                tokens,
                docs,
            });
        }
    }
    if lines.next() != Some("") {
        return Err("corpus manifest.tsv must end the split table with a blank line".into());
    }
    let mut recorded_tokenizer = None;
    for line in lines {
        if line == SPLIT_HEADER {
            return Err("corpus manifest.tsv repeats the split table".into());
        }
        if let Some(hash) = line.strip_prefix("tokenizer\t")
            && recorded_tokenizer.replace(hash).is_some()
        {
            return Err("corpus manifest.tsv repeats the tokenizer SHA-256".into());
        }
    }
    if !is_sha256(tokenizer)
        || !recorded_tokenizer.is_some_and(|hash| hash.eq_ignore_ascii_case(tokenizer))
    {
        return Err("corpus manifest.tsv needs one matching tokenizer SHA-256".into());
    }
    selected.ok_or_else(|| format!("unknown corpus split {name:?}"))
}

/// Check the counts, tokenizer and exact token/index digests before decoding.
pub fn read_verified_split(
    manifest: &[u8],
    name: &str,
    tokens: &[u8],
    index: &[u8],
    expected_tokenizer: &str,
) -> Result<CorpusSplit, String> {
    let receipt = split_receipt(manifest, name, expected_tokenizer)?;
    for (suffix, raw, count, size, hash) in [
        ("tok", tokens, receipt.tokens, 2, receipt.token_hash),
        ("idx", index, receipt.docs, 12, receipt.index_hash),
    ] {
        if count.checked_mul(size) != Some(raw.len()) {
            return Err(format!(
                "{name}.{suffix} length differs from the corpus manifest"
            ));
        }
        if !matches_sha256(raw, hash) {
            return Err(format!(
                "{name}.{suffix} SHA-256 differs from the corpus manifest"
            ));
        }
    }
    read_split_bytes(name, tokens, index)
}

/// Structural checks are also used for legacy corpora without a manifest.
pub fn read_split_bytes(name: &str, raw: &[u8], index: &[u8]) -> Result<CorpusSplit, String> {
    let (ids, token_tail) = raw.as_chunks::<2>();
    let (records, index_tail) = index.as_chunks::<12>();
    if !token_tail.is_empty() || !index_tail.is_empty() {
        return Err(format!("{name} split has a partial token or index record"));
    }
    if records.is_empty() != ids.is_empty()
        || records.len() > ids.len() / 2
        || records.len() > u32::MAX as usize
    {
        return Err(format!(
            "{name} split has inconsistent token and document counts"
        ));
    }
    let mut starts = Vec::with_capacity(records.len());
    let mut bytes = Vec::with_capacity(records.len());
    for rec in records {
        let offset = u64::from_le_bytes(rec[..8].try_into().unwrap());
        if offset >= ids.len() as u64
            || starts
                .last()
                .map_or(offset != 0, |&previous| previous >= offset)
        {
            return Err(format!(
                "{name}.idx invalid start {offset} for document {}",
                starts.len()
            ));
        }
        starts.push(offset);
        bytes.push(u32::from_le_bytes(rec[8..].try_into().unwrap()));
    }
    let mut tokens = Vec::with_capacity(ids.len());
    for (at, &bytes) in ids.iter().enumerate() {
        let id = u16::from_le_bytes(bytes);
        if id >= VOCAB_SIZE {
            return Err(format!(
                "{name}.tok token {id} at offset {at} is outside tok512"
            ));
        }
        tokens.push(id);
    }
    let split = CorpusSplit {
        tokens,
        starts,
        bytes,
    };
    for i in 0..split.starts.len() {
        let doc = split.doc(i);
        if !(2..=u32::MAX as usize).contains(&doc.len())
            || doc.first() != Some(&1)
            || doc.last() != Some(&2)
        {
            return Err(format!(
                "{name} document {i} has invalid length or BOS/EOS boundaries"
            ));
        }
        // Byte fallback emits at most one token per source byte, plus the
        // leading space and BOS/EOS. Merges can only reduce that count.
        let source_bytes = split.bytes[i] as usize;
        if (source_bytes == 0) != (doc.len() == 2) || doc.len().saturating_sub(3) > source_bytes {
            return Err(format!(
                "{name}.idx invalid source byte count for document {i}"
            ));
        }
    }
    Ok(split)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENIZER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn tokens(values: &[u16]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }

    fn index(starts: &[u64]) -> Vec<u8> {
        let mut out = Vec::new();
        for start in starts {
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
        }
        out
    }

    fn manifest(raw: &[u8], index: &[u8]) -> String {
        let hex = |bytes: &[u8]| {
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        let empty = hex(&[]);
        format!(
            "{SPLIT_HEADER}\ntrain\t{empty}\t{empty}\t0\t0\n\
             dev\t{}\t{}\t{}\t{}\ntest\t{empty}\t{empty}\t0\t0\n\ntokenizer\t{TOKENIZER}\n",
            hex(raw),
            hex(index),
            raw.len() / 2,
            index.len() / 12,
        )
    }

    #[test]
    fn verified_split_binds_the_tokenizer_and_bytes() {
        let raw = tokens(&[1, 511, 2, 1, 3, 2]);
        let idx = index(&[0, 3]);
        let manifest = manifest(&raw, &idx);
        let split = read_verified_split(manifest.as_bytes(), "dev", &raw, &idx, TOKENIZER).unwrap();
        assert_eq!(split.doc(0), [1, 511, 2]);
        assert_eq!(split.doc(1), [1, 3, 2]);
        assert_eq!(split.bytes, [1, 1]);
        assert!(read_verified_split(manifest.as_bytes(), "train", &[], &[], TOKENIZER).is_ok());
        assert!(
            read_verified_split(manifest.as_bytes(), "dev", &raw, &idx, &"a".repeat(64)).is_err()
        );
        let mutated = tokens(&[1, 510, 2, 1, 3, 2]);
        assert!(
            read_verified_split(manifest.as_bytes(), "dev", &mutated, &idx, TOKENIZER)
                .err()
                .unwrap()
                .contains("dev.tok SHA-256")
        );
        let mut changed_index = idx.clone();
        changed_index[8] = 2;
        assert!(
            read_verified_split(manifest.as_bytes(), "dev", &raw, &changed_index, TOKENIZER)
                .err()
                .unwrap()
                .contains("dev.idx SHA-256")
        );
        assert!(
            read_verified_split(manifest.as_bytes(), "dev", &raw[..2], &idx, TOKENIZER)
                .err()
                .unwrap()
                .contains("dev.tok length")
        );
    }

    #[test]
    fn manifest_rejects_duplicate_or_missing_receipts() {
        let raw = tokens(&[1, 3, 2]);
        let idx = index(&[0]);
        let good = manifest(&raw, &idx);
        for bad in [
            good.replace("test\t", "train\t"),
            good.replace("idx_sha256", "different"),
            good.replace(&format!("tokenizer\t{TOKENIZER}\n"), ""),
            format!("{good}tokenizer\t{TOKENIZER}\n"),
        ] {
            assert!(read_verified_split(bad.as_bytes(), "dev", &raw, &idx, TOKENIZER).is_err());
        }
    }

    #[test]
    fn rejects_partial_records_and_bad_documents_even_with_matching_hashes() {
        let raw = tokens(&[1, 511, 2, 1, 3, 2]);
        let idx = index(&[0, 3]);
        assert!(read_split_bytes("dev", &raw[..raw.len() - 1], &idx).is_err());
        assert!(read_split_bytes("dev", &raw, &idx[..idx.len() - 1]).is_err());
        for bad in [
            index(&[1, 3]),
            index(&[0, 0]),
            index(&[0, 6]),
            index(&[0, 3, 2]),
            Vec::new(),
        ] {
            assert!(
                read_verified_split(
                    manifest(&raw, &bad).as_bytes(),
                    "dev",
                    &raw,
                    &bad,
                    TOKENIZER
                )
                .is_err()
            );
        }
        for bad in [
            tokens(&[1, 512, 2, 1, 3, 2]),
            tokens(&[1, 511, 2, 4, 3, 2]),
            tokens(&[1, 511, 0, 1, 3, 2]),
            tokens(&[1, 511, 2, 1]),
        ] {
            assert!(
                read_verified_split(
                    manifest(&bad, &idx).as_bytes(),
                    "dev",
                    &bad,
                    &idx,
                    TOKENIZER
                )
                .is_err()
            );
        }
    }
}
