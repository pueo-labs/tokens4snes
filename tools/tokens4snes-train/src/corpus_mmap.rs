//! Memory-mapped read-only corpus splits and bit-packed reply masks (#126).
//!
//! Validates manifest digests, exact file lengths, valid token IDs (< 512),
//! monotone document offsets, BOS/EOS boundaries, and optional reply-mask
//! bitset integrity before exposing zero-copy access.

use crate::ckpt::sha256_hex;
use crate::corpus::Split;
use memmap2::Mmap;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::path::Path;

const VOCAB_SIZE: u16 = 512;

/// Bit-packed per-token reply mask (1 bit per token, 8x smaller than `Vec<bool>`).
/// Backed either by a read-only `Mmap` of `<split>.mask` or an owned byte vector.
pub enum ReplyBitset {
    Mapped { map: Mmap, bits: usize },
    Owned { bytes: Vec<u8>, bits: usize },
}

impl ReplyBitset {
    pub fn from_bools(flags: &[bool]) -> Self {
        let mut bytes = vec![0u8; flags.len().div_ceil(8)];
        for (i, &flag) in flags.iter().enumerate() {
            if flag {
                bytes[i / 8] |= 1u8 << (i % 8);
            }
        }
        Self::Owned {
            bytes,
            bits: flags.len(),
        }
    }

    pub fn from_split_vocab(split: &CorpusData, vocab: &[Vec<u8>]) -> Self {
        let total = split.token_len();
        let mut bytes = vec![0u8; total.div_ceil(8)];
        let mut doc_buf = Vec::new();
        for d in 0..split.doc_count() {
            let start = split.doc_start(d) as usize;
            split.read_doc(d, &mut doc_buf);
            let mask = crate::assist::reply_mask(&doc_buf, vocab);
            for (offset, &flag) in mask.iter().enumerate() {
                if flag {
                    let g = start + offset;
                    bytes[g / 8] |= 1u8 << (g % 8);
                }
            }
        }
        Self::Owned { bytes, bits: total }
    }

    pub fn open_verified(
        path: &Path,
        expected_bits: usize,
        expected_sha256: &str,
    ) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let expected_bytes = expected_bits.div_ceil(8);
        let len = file.metadata().map_err(|e| e.to_string())?.len() as usize;
        if len != expected_bytes {
            return Err(format!(
                "{}: reply mask length {len} != expected {expected_bytes}",
                path.display()
            ));
        }
        // SAFETY: Read-only mapping of an immutable prepared corpus artifact
        // whose length and SHA-256 digest are verified immediately below.
        let map = unsafe { Mmap::map(&file) }
            .map_err(|e| format!("mmap {}: {e}", path.display()))?;
        let actual = sha256_hex(&map);
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(format!(
                "{}: reply mask SHA-256 differs from corpus manifest",
                path.display()
            ));
        }
        // Trailing padding bits above `expected_bits` must be zero.
        let rem = expected_bits % 8;
        if rem != 0 && let Some(&last) = map.last() && (last >> rem) != 0 {
            return Err(format!(
                "{}: reply mask has nonzero trailing padding bits",
                path.display()
            ));
        }
        Ok(Self::Mapped {
            map,
            bits: expected_bits,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Mapped { map, .. } => map,
            Self::Owned { bytes, .. } => bytes,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Mapped { bits, .. } | Self::Owned { bits, .. } => *bits,
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> bool {
        debug_assert!(index < self.len());
        let byte = self.as_bytes()[index / 8];
        ((byte >> (index % 8)) & 1) != 0
    }

    /// Reads the target reply flags for one window `(doc, start, len)` into `out`.
    pub fn read_window(&self, doc_start: usize, start: usize, len: usize, out: &mut Vec<bool>) {
        out.clear();
        let g = doc_start + start;
        for pos in g + 1..g + len {
            out.push(self.get(pos));
        }
    }
}

/// A verified read-only memory-mapped corpus split (`<name>.tok` and `<name>.idx`).
pub struct MmapSplit {
    tok: Option<Mmap>,
    idx: Option<Mmap>,
    token_count: usize,
    doc_count: usize,
}

impl MmapSplit {
    pub fn open_verified(
        dir: &Path,
        name: &str,
        manifest: &[u8],
        expected_tokenizer: &str,
    ) -> Result<Self, String> {
        if !matches!(name, "train" | "dev" | "test") {
            return Err(format!("unknown corpus split {name:?}"));
        }
        let receipt = parse_manifest_split(manifest, name, expected_tokenizer)?;
        let tok_path = dir.join(format!("{name}.tok"));
        let idx_path = dir.join(format!("{name}.idx"));
        let tok_file =
            File::open(&tok_path).map_err(|e| format!("open {}: {e}", tok_path.display()))?;
        let idx_file =
            File::open(&idx_path).map_err(|e| format!("open {}: {e}", idx_path.display()))?;
        let tok_len = tok_file.metadata().map_err(|e| e.to_string())?.len() as usize;
        let idx_len = idx_file.metadata().map_err(|e| e.to_string())?.len() as usize;
        if receipt.tokens.checked_mul(2) != Some(tok_len) {
            return Err(format!("{name}.tok length differs from the corpus manifest"));
        }
        if receipt.docs.checked_mul(12) != Some(idx_len) {
            return Err(format!("{name}.idx length differs from the corpus manifest"));
        }
        // Empty splits cannot be mapped on every OS; handle 0-byte files cleanly.
        let tok = if tok_len == 0 {
            None
        } else {
            // SAFETY: Immutable prepared corpus file verified against manifest SHA-256 below.
            Some(unsafe { Mmap::map(&tok_file) }.map_err(|e| format!("mmap {name}.tok: {e}"))?)
        };
        let idx = if idx_len == 0 {
            None
        } else {
            // SAFETY: Immutable prepared corpus file verified against manifest SHA-256 below.
            Some(unsafe { Mmap::map(&idx_file) }.map_err(|e| format!("mmap {name}.idx: {e}"))?)
        };
        let tok_bytes: &[u8] = tok.as_deref().unwrap_or(&[]);
        let idx_bytes: &[u8] = idx.as_deref().unwrap_or(&[]);
        if !sha256_matches(tok_bytes, &receipt.token_hash) {
            return Err(format!("{name}.tok SHA-256 differs from the corpus manifest"));
        }
        if !sha256_matches(idx_bytes, &receipt.index_hash) {
            return Err(format!("{name}.idx SHA-256 differs from the corpus manifest"));
        }
        validate_mapped_bytes(name, tok_bytes, idx_bytes)?;
        Ok(Self {
            tok,
            idx,
            token_count: receipt.tokens,
            doc_count: receipt.docs,
        })
    }

    #[inline]
    pub fn token_len(&self) -> usize {
        self.token_count
    }

    #[inline]
    pub fn doc_count(&self) -> usize {
        self.doc_count
    }

    #[inline]
    fn idx_bytes(&self) -> &[u8] {
        self.idx.as_deref().unwrap_or(&[])
    }

    #[inline]
    fn tok_bytes(&self) -> &[u8] {
        self.tok.as_deref().unwrap_or(&[])
    }

    #[inline]
    pub fn doc_start(&self, doc: usize) -> u64 {
        let base = doc * 12;
        u64::from_le_bytes(self.idx_bytes()[base..base + 8].try_into().unwrap())
    }

    #[inline]
    #[allow(dead_code)]
    pub fn doc_bytes(&self, doc: usize) -> u32 {
        let base = doc * 12 + 8;
        u32::from_le_bytes(self.idx_bytes()[base..base + 4].try_into().unwrap())
    }

    #[inline]
    pub fn doc_end(&self, doc: usize) -> u64 {
        if doc + 1 < self.doc_count {
            self.doc_start(doc + 1)
        } else {
            self.token_count as u64
        }
    }

    #[inline]
    pub fn doc_len(&self, doc: usize) -> usize {
        (self.doc_end(doc) - self.doc_start(doc)) as usize
    }

    pub fn read_doc(&self, doc: usize, out: &mut Vec<u16>) {
        out.clear();
        let start = self.doc_start(doc) as usize;
        let end = self.doc_end(doc) as usize;
        let raw = &self.tok_bytes()[start * 2..end * 2];
        out.reserve(end - start);
        for pair in raw.as_chunks::<2>().0 {
            out.push(u16::from_le_bytes(*pair));
        }
    }

    pub fn read_window_usize(&self, doc: usize, start: usize, len: usize, out: &mut Vec<usize>) {
        out.clear();
        let base = self.doc_start(doc) as usize + start;
        let raw = &self.tok_bytes()[base * 2..(base + len) * 2];
        out.reserve(len);
        for pair in raw.as_chunks::<2>().0 {
            out.push(usize::from(u16::from_le_bytes(*pair)));
        }
    }

    pub fn read_window_u16(&self, doc: usize, start: usize, len: usize, out: &mut Vec<u16>) {
        out.clear();
        let base = self.doc_start(doc) as usize + start;
        let raw = &self.tok_bytes()[base * 2..(base + len) * 2];
        out.reserve(len);
        for pair in raw.as_chunks::<2>().0 {
            out.push(u16::from_le_bytes(*pair));
        }
    }
}

/// Unified corpus split storage: either zero-copy memory-mapped (`Mmap`, default)
/// or legacy in-memory `Vec<u16>` (`Memory`, retained for parity checks and
/// combined replay splits).
pub enum CorpusData {
    Memory(Split),
    Mapped(MmapSplit),
}

impl CorpusData {
    pub fn token_len(&self) -> usize {
        match self {
            Self::Memory(s) => s.tokens.len(),
            Self::Mapped(m) => m.token_len(),
        }
    }

    pub fn doc_count(&self) -> usize {
        match self {
            Self::Memory(s) => s.starts.len(),
            Self::Mapped(m) => m.doc_count(),
        }
    }

    pub fn doc_start(&self, doc: usize) -> u64 {
        match self {
            Self::Memory(s) => s.starts[doc],
            Self::Mapped(m) => m.doc_start(doc),
        }
    }

    pub fn doc_len(&self, doc: usize) -> usize {
        match self {
            Self::Memory(s) => s.doc(doc).len(),
            Self::Mapped(m) => m.doc_len(doc),
        }
    }

    pub fn read_doc(&self, doc: usize, out: &mut Vec<u16>) {
        match self {
            Self::Memory(s) => {
                out.clear();
                out.extend_from_slice(s.doc(doc));
            }
            Self::Mapped(m) => m.read_doc(doc, out),
        }
    }

    pub fn read_window_usize(&self, doc: usize, start: usize, len: usize, out: &mut Vec<usize>) {
        match self {
            Self::Memory(s) => {
                out.clear();
                let slice = &s.doc(doc)[start..start + len];
                out.extend(slice.iter().map(|&t| usize::from(t)));
            }
            Self::Mapped(m) => m.read_window_usize(doc, start, len, out),
        }
    }

    pub fn read_window_u16(&self, doc: usize, start: usize, len: usize, out: &mut Vec<u16>) {
        match self {
            Self::Memory(s) => {
                out.clear();
                out.extend_from_slice(&s.doc(doc)[start..start + len]);
            }
            Self::Mapped(m) => m.read_window_u16(doc, start, len, out),
        }
    }

    /// Materializes a `Split` copy (used only when concatenating a secondary
    /// replay corpus in memory).
    #[allow(dead_code)]
    pub fn into_memory(self) -> Split {
        match self {
            Self::Memory(s) => s,
            Self::Mapped(m) => {
                let mut tokens = Vec::with_capacity(m.token_len());
                for pair in m.tok_bytes().as_chunks::<2>().0 {
                    tokens.push(u16::from_le_bytes(*pair));
                }
                let mut starts = Vec::with_capacity(m.doc_count());
                let mut bytes = Vec::with_capacity(m.doc_count());
                for d in 0..m.doc_count() {
                    starts.push(m.doc_start(d));
                    bytes.push(m.doc_bytes(d));
                }
                Split {
                    tokens,
                    starts,
                    bytes,
                }
            }
        }
    }
}

/// Looks up an optional `mask_sha256.<split>` digest recorded in `manifest.tsv`.
pub fn manifest_mask_sha256(manifest: &[u8], name: &str) -> Option<String> {
    let text = std::str::from_utf8(manifest).ok()?;
    let prefix = format!("mask_sha256.{name}\t");
    text.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(str::to_owned)
}

struct SplitReceipt {
    token_hash: String,
    index_hash: String,
    tokens: usize,
    docs: usize,
}

fn sha256_matches(raw: &[u8], expected: &str) -> bool {
    let actual: String = Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    actual.eq_ignore_ascii_case(expected)
}

fn parse_manifest_split(
    manifest: &[u8],
    name: &str,
    expected_tokenizer: &str,
) -> Result<SplitReceipt, String> {
    const SPLIT_HEADER: &str = "split\ttok_sha256\tidx_sha256\ttokens\tdocs";
    let text = std::str::from_utf8(manifest).map_err(|_| "corpus manifest.tsv needs UTF-8")?;
    let mut lines = text.lines();
    if !lines.by_ref().any(|line| line == SPLIT_HEADER) {
        return Err("corpus manifest.tsv is missing its split table".into());
    }
    let mut selected = None;
    let mut seen = [false; 3];
    for _ in 0..3 {
        let line = lines
            .next()
            .ok_or("corpus manifest.tsv has an incomplete split table")?;
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 5 {
            return Err("corpus manifest.tsv has a malformed split row".into());
        }
        let slot = ["train", "dev", "test"]
            .iter()
            .position(|&s| s == cols[0])
            .ok_or_else(|| format!("corpus manifest.tsv has an unknown split {:?}", cols[0]))?;
        if std::mem::replace(&mut seen[slot], true) {
            return Err(format!("corpus manifest.tsv repeats the {} split", cols[0]));
        }
        let tokens: usize = cols[3]
            .parse()
            .map_err(|_| "corpus manifest.tsv has an invalid token count")?;
        let docs: usize = cols[4]
            .parse()
            .map_err(|_| "corpus manifest.tsv has an invalid document count")?;
        if cols[0] == name {
            selected = Some(SplitReceipt {
                token_hash: cols[1].to_string(),
                index_hash: cols[2].to_string(),
                tokens,
                docs,
            });
        }
    }
    if lines.next() != Some("") {
        return Err("corpus manifest.tsv must end the split table with a blank line".into());
    }
    let mut recorded_tok = None;
    for line in lines {
        if let Some(hash) = line.strip_prefix("tokenizer\t")
            && recorded_tok.replace(hash).is_some()
        {
            return Err("corpus manifest.tsv repeats tokenizer SHA-256".into());
        }
    }
    if !recorded_tok.is_some_and(|h| h.eq_ignore_ascii_case(expected_tokenizer)) {
        return Err("corpus manifest.tsv needs one matching tokenizer SHA-256".into());
    }
    selected.ok_or_else(|| format!("unknown corpus split {name:?}"))
}

fn validate_mapped_bytes(name: &str, tok_bytes: &[u8], idx_bytes: &[u8]) -> Result<(), String> {
    let (ids, tok_tail) = tok_bytes.as_chunks::<2>();
    let (records, idx_tail) = idx_bytes.as_chunks::<12>();
    if !tok_tail.is_empty() || !idx_tail.is_empty() {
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
    for (at, pair) in ids.iter().enumerate() {
        let id = u16::from_le_bytes(*pair);
        if id >= VOCAB_SIZE {
            return Err(format!(
                "{name}.tok token {id} at offset {at} is outside tok512"
            ));
        }
    }
    let mut prev: Option<u64> = None;
    for (doc_i, rec) in records.iter().enumerate() {
        let offset = u64::from_le_bytes(rec[..8].try_into().unwrap());
        if offset >= ids.len() as u64
            || prev.map_or(offset != 0, |p| p >= offset)
        {
            return Err(format!(
                "{name}.idx invalid start {offset} for document {doc_i}"
            ));
        }
        let next_offset = if doc_i + 1 < records.len() {
            u64::from_le_bytes(records[doc_i + 1][..8].try_into().unwrap())
        } else {
            ids.len() as u64
        };
        if next_offset <= offset || next_offset > ids.len() as u64 {
            return Err(format!("{name}.idx out-of-bounds document {doc_i}"));
        }
        let doc_len = (next_offset - offset) as usize;
        let first = u16::from_le_bytes(ids[offset as usize]);
        let last = u16::from_le_bytes(ids[next_offset as usize - 1]);
        if !(2..=u32::MAX as usize).contains(&doc_len) || first != 1 || last != 2 {
            return Err(format!(
                "{name} document {doc_i} has invalid length or BOS/EOS boundaries"
            ));
        }
        let source_bytes = u32::from_le_bytes(rec[8..].try_into().unwrap()) as usize;
        if (source_bytes == 0) != (doc_len == 2) || doc_len.saturating_sub(3) > source_bytes {
            return Err(format!(
                "{name}.idx invalid source byte count for document {doc_i}"
            ));
        }
        prev = Some(offset);
    }
    Ok(())
}

/// Keyed 4-round balanced Feistel permutation over `[0, len)` using cycle
/// walking, requiring O(1) memory for any `len >= 1` (including odd and
/// non-power-of-two sizes).
#[derive(Clone, Copy, Debug)]
pub struct FeistelPermutation {
    len: usize,
    half_bits: u32,
    half_mask: u64,
    key: u64,
}

impl FeistelPermutation {
    pub fn new(len: usize, seed: u64, epoch: usize) -> Self {
        assert!(len >= 1, "Feistel permutation requires len >= 1");
        let bits = if len <= 1 {
            2
        } else {
            let b = (usize::BITS - (len - 1).leading_zeros()).max(2);
            // Round up to even bit width for balanced halves.
            b + (b % 2)
        };
        let half_bits = bits / 2;
        let half_mask = (1u64 << half_bits) - 1;
        let key = splitmix64(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (epoch as u64 + 1));
        Self {
            len,
            half_bits,
            half_mask,
            key,
        }
    }

    #[inline]
    fn feistel_round(&self, val: u64, round: u64) -> u64 {
        let mixed = splitmix64(val ^ self.key ^ round.wrapping_mul(0xbf58_476d_1ce4_e5b9));
        mixed & self.half_mask
    }

    #[inline]
    fn encrypt_domain(&self, x: u64) -> u64 {
        let mut l = (x >> self.half_bits) & self.half_mask;
        let mut r = x & self.half_mask;
        for round in 0..4u64 {
            let next_l = r;
            let next_r = l ^ self.feistel_round(r, round);
            l = next_l;
            r = next_r;
        }
        (l << self.half_bits) | r
    }

    #[inline]
    pub fn permute(&self, index: usize) -> usize {
        debug_assert!(index < self.len);
        if self.len == 1 {
            return 0;
        }
        let mut x = index as u64;
        loop {
            x = self.encrypt_domain(x);
            if (x as usize) < self.len {
                return x as usize;
            }
        }
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-mmap-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn feistel_is_exact_bijection_on_odd_and_non_power_of_two_sizes() {
        for len in [1usize, 2, 3, 5, 7, 15, 16, 17, 63, 100, 1001] {
            for epoch in [0usize, 1, 7] {
                let perm = FeistelPermutation::new(len, 42, epoch);
                let mut seen = BTreeSet::new();
                for i in 0..len {
                    let y = perm.permute(i);
                    assert!(y < len, "len={len} out of range {y}");
                    assert!(seen.insert(y), "len={len} duplicate image {y}");
                }
                assert_eq!(seen.len(), len);
                // Deterministic on re-instantiation (exact O(1) resume).
                let again = FeistelPermutation::new(len, 42, epoch);
                for i in 0..len.min(32) {
                    assert_eq!(perm.permute(i), again.permute(i));
                }
            }
        }
    }

    #[test]
    fn mmap_and_memory_loaders_produce_identical_1000_batches_and_reply_masks() {
        let dir = temp_dir("parity-1000");
        let tok = crate::assist::tests::synthetic();
        let docs = [
            "User: hi\nBot: hello there at the pier.",
            "User: add 2 and 3\nCall: add(a=2, b=3)\nResult: 5\nBot: The sum is 5.",
            "System: Be brief.\nUser: where is the lamp\nBot: On the shelf.",
            "User: check the tide\nBot: Low tide arrives at dawn.",
            "User: ring the bell\nBot: Two bells echoed across the cove.",
            "User: open the north gate\nBot: The north gate opens at six.",
            "User: pack the lantern\nBot: Packed beside the spare oil tin.",
            "User: read the weather log\nBot: Steady breeze from the east.",
        ];
        let mut tokens = Vec::new();
        let mut starts = Vec::new();
        let mut bytes = Vec::new();
        for d in docs {
            starts.push(tokens.len() as u64);
            tokens.extend(tok.encode(d, true, true));
            bytes.push(d.len() as u32);
        }
        let split = Split {
            tokens,
            starts,
            bytes,
        };
        let raw_tok: Vec<u8> = split.tokens.iter().flat_map(|t| t.to_le_bytes()).collect();
        let mut raw_idx = Vec::new();
        for (&s, &b) in split.starts.iter().zip(&split.bytes) {
            raw_idx.extend_from_slice(&s.to_le_bytes());
            raw_idx.extend_from_slice(&b.to_le_bytes());
        }
        let mut flags = vec![false; split.tokens.len()];
        for d in 0..split.starts.len() {
            let at = split.starts[d] as usize;
            let doc = split.doc(d);
            flags[at..at + doc.len()].copy_from_slice(&crate::assist::reply_mask(doc, &tok.vocab));
        }
        let bitset = ReplyBitset::from_bools(&flags);
        let mask_bytes = bitset.as_bytes().to_vec();
        let empty_sha = sha256_hex(&[]);
        let manifest = format!(
            "split\ttok_sha256\tidx_sha256\ttokens\tdocs\n\
             train\t{}\t{}\t{}\t{}\n\
             dev\t{empty_sha}\t{empty_sha}\t0\t0\n\
             test\t{empty_sha}\t{empty_sha}\t0\t0\n\n\
             tokenizer\t{}\n\
             mask_sha256.train\t{}\n",
            sha256_hex(&raw_tok),
            sha256_hex(&raw_idx),
            split.tokens.len(),
            split.starts.len(),
            crate::tok::EXPECTED_SHA256,
            sha256_hex(&mask_bytes),
        );
        std::fs::write(dir.join("train.tok"), &raw_tok).unwrap();
        std::fs::write(dir.join("train.idx"), &raw_idx).unwrap();
        std::fs::write(dir.join("train.mask"), &mask_bytes).unwrap();
        std::fs::write(dir.join("manifest.tsv"), &manifest).unwrap();

        let mem = CorpusData::Memory(
            Split::read_with_manifest(&dir, "train", manifest.as_bytes()).unwrap(),
        );
        let mapped = CorpusData::Mapped(
            MmapSplit::open_verified(&dir, "train", manifest.as_bytes(), crate::tok::EXPECTED_SHA256)
                .unwrap(),
        );
        let mapped_mask = ReplyBitset::open_verified(
            &dir.join("train.mask"),
            mapped.token_len(),
            &manifest_mask_sha256(manifest.as_bytes(), "train").unwrap(),
        )
        .unwrap();
        let mem_mask = ReplyBitset::from_split_vocab(&mem, &tok.vocab);
        assert_eq!(mapped_mask.as_bytes(), mem_mask.as_bytes());

        // Build identical windows on both readers and hash the first 1,000 shuffled batches.
        let build_wins = |data: &CorpusData| -> Vec<(u32, u32, u16)> {
            let seq = 8usize;
            let mut w = Vec::new();
            for d in 0..data.doc_count() {
                let n = data.doc_len(d);
                for s in (0..n - 1).step_by(seq - 1) {
                    w.push((d as u32, s as u32, (n - s).min(seq) as u16));
                }
            }
            w
        };
        let wins_mem = build_wins(&mem);
        let wins_map = build_wins(&mapped);
        assert_eq!(wins_mem, wins_map);

        let hash_batches = |data: &CorpusData, mask: &ReplyBitset, wins: &[(u32, u32, u16)]| -> String {
            let mut h = Sha256::new();
            let batch_size = 4usize;
            let per_epoch = wins.len() / batch_size;
            let mut order: Vec<u32> = Vec::new();
            let mut cur_epoch = usize::MAX;
            let mut id_buf = Vec::new();
            let mut mask_buf = Vec::new();
            for step in 0..1000usize {
                let epoch = step / per_epoch;
                if epoch != cur_epoch {
                    order.clear();
                    order.extend(0..wins.len() as u32);
                    let mut state = 139u64.wrapping_mul(0x9e37_79b9) ^ (epoch as u64 + 1);
                    for i in (1..order.len()).rev() {
                        state ^= state >> 12;
                        state ^= state << 25;
                        state ^= state >> 27;
                        let r = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) % (i as u64 + 1)) as usize;
                        order.swap(i, r);
                    }
                    cur_epoch = epoch;
                }
                let at = (step % per_epoch) * batch_size;
                for &widx in &order[at..at + batch_size] {
                    let (d, s, l) = wins[widx as usize];
                    h.update(d.to_le_bytes());
                    h.update(s.to_le_bytes());
                    h.update(l.to_le_bytes());
                    data.read_window_usize(d as usize, s as usize, l as usize, &mut id_buf);
                    for &t in &id_buf {
                        h.update((t as u16).to_le_bytes());
                    }
                    mask.read_window(data.doc_start(d as usize) as usize, s as usize, l as usize, &mut mask_buf);
                    for &f in &mask_buf {
                        h.update([u8::from(f)]);
                    }
                }
            }
            h.finalize().iter().map(|b| format!("{b:02x}")).collect()
        };

        assert_eq!(
            hash_batches(&mem, &mem_mask, &wins_mem),
            hash_batches(&mapped, &mapped_mask, &wins_map)
        );

        // Drop open file mappings before rewriting train.mask (Windows locks mapped files).
        let token_len = mapped.token_len();
        drop(mapped_mask);
        drop(mapped);

        // Tampered mask bitset must fail closed.
        let mut bad_mask = mask_bytes.clone();
        bad_mask[0] ^= 1;
        std::fs::write(dir.join("train.mask"), &bad_mask).unwrap();
        assert!(
            ReplyBitset::open_verified(
                &dir.join("train.mask"),
                token_len,
                &manifest_mask_sha256(manifest.as_bytes(), "train").unwrap(),
            )
            .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
