//! The stock tok512 byte-pair encoder, made fast for corpus preparation.
//!
//! It produces the same IDs as the CLI's `ref_model::bpe_encode` (a copy
//! of llama2.c): leading space piece, UTF-8 characters with byte fallback
//! at byte + 3, then repeated merges of the highest-scoring adjacent pair,
//! ties to the leftmost. The reference rescans every pair after each merge;
//! this keeps a heap of candidate merges over a linked list. Positions keep
//! their order, so "leftmost" is the smallest original index, and stale
//! heap entries are skipped. `prepare --warmup-tsv` reproduces the CLI's
//! documented warmup file byte for byte as the equivalence check.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

pub const EXPECTED_SHA256: &str =
    "037cb335abb25d1fa9e8ecae30ed2a3a8ace9302862ebcdc05d51a6bbb10c312";

pub struct Tokenizer {
    pub vocab: Vec<Vec<u8>>,
    scores: Vec<f32>,
    piece: HashMap<Vec<u8>, u16>,
    merge: HashMap<(u16, u16), u16>,
}

#[derive(PartialEq)]
struct Candidate {
    score: f32,
    left: usize,
    a: u16,
    b: u16,
}

impl Eq for Candidate {}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        // Max-heap: higher score first, then smaller position.
        self.score.total_cmp(&other.score).then(other.left.cmp(&self.left))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Tokenizer {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        let mut pos = 4;
        let (mut vocab, mut scores) = (Vec::new(), Vec::new());
        for i in 0..512 {
            let field = |at: usize| -> Result<[u8; 4], String> {
                raw.get(at..at + 4)
                    .map(|b| b.try_into().unwrap())
                    .ok_or(format!("tokenizer truncated at {i}"))
            };
            let score = f32::from_le_bytes(field(pos)?);
            let len = i32::from_le_bytes(field(pos + 4)?);
            pos += 8;
            let len = usize::try_from(len).map_err(|_| format!("negative length at {i}"))?;
            let bytes = raw.get(pos..pos + len).ok_or(format!("tokenizer overrun at {i}"))?;
            pos += len;
            vocab.push(bytes.to_vec());
            scores.push(score);
        }
        // A repeated piece keeps the highest index, as in the reference map.
        let mut piece = HashMap::new();
        for (i, p) in vocab.iter().enumerate() {
            piece.insert(p.clone(), i as u16);
        }
        let mut merge = HashMap::new();
        for a in 0..vocab.len() {
            for b in 0..vocab.len() {
                let mut joined = vocab[a].clone();
                joined.extend_from_slice(&vocab[b]);
                if let Some(&id) = piece.get(&joined) {
                    merge.insert((a as u16, b as u16), id);
                }
            }
        }
        Ok(Self { vocab, scores, piece, merge })
    }

    /// Text bytes of IDs: byte-fallback IDs 3..=258 give their byte, the
    /// rest give their piece. The leading space piece is kept.
    pub fn decode(&self, ids: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        for &id in ids {
            match id {
                3..=258 => out.push((id - 3) as u8),
                _ => out.extend_from_slice(&self.vocab[id as usize]),
            }
        }
        out
    }

    fn push(&self, heap: &mut BinaryHeap<Candidate>, left: usize, a: u16, b: u16) {
        if let Some(&id) = self.merge.get(&(a, b)) {
            heap.push(Candidate { score: self.scores[id as usize], left, a, b });
        }
    }

    pub fn encode(&self, text: &str, bos: bool, eos: bool) -> Vec<u16> {
        let mut out = Vec::new();
        if bos {
            out.push(1);
        }
        if !text.is_empty() {
            let mut ids: Vec<u16> = Vec::with_capacity(text.len() + 1);
            if let Some(&sp) = self.piece.get(b" ".as_slice()) {
                ids.push(sp);
            }
            for ch in text.chars() {
                let mut buf = [0u8; 4];
                let bytes = ch.encode_utf8(&mut buf).as_bytes();
                match self.piece.get(bytes) {
                    Some(&id) => ids.push(id),
                    None => ids.extend(bytes.iter().map(|&b| u16::from(b) + 3)),
                }
            }
            let n = ids.len();
            let mut next: Vec<usize> = (1..=n).collect();
            let mut prev: Vec<usize> = (0..n).map(|i| i.wrapping_sub(1)).collect();
            let mut alive = vec![true; n];
            let mut heap = BinaryHeap::new();
            for i in 0..n.saturating_sub(1) {
                self.push(&mut heap, i, ids[i], ids[i + 1]);
            }
            while let Some(c) = heap.pop() {
                let r = next[c.left];
                // Stale: either side changed or was merged away since this entry.
                if !alive[c.left] || r >= n || ids[c.left] != c.a || ids[r] != c.b {
                    continue;
                }
                let id = self.merge[&(c.a, c.b)];
                // Equal-score candidates further left must win; the heap
                // order already guarantees that.
                ids[c.left] = id;
                alive[r] = false;
                next[c.left] = next[r];
                if next[r] < n {
                    prev[next[r]] = c.left;
                }
                let p = prev[c.left];
                if p != usize::MAX {
                    self.push(&mut heap, p, ids[p], id);
                }
                if next[c.left] < n {
                    self.push(&mut heap, c.left, id, ids[next[c.left]]);
                }
            }
            let mut i = 0;
            while i < n {
                out.push(ids[i]);
                i = next[i];
            }
        }
        if eos {
            out.push(2);
        }
        out
    }
}
