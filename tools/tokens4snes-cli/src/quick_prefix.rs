//! Cache only the fixed role prefix. Never include the draft or any reply.
use super::{IntTransformer, Tokenizer};
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-QUICK-KV\0";
const MAX: usize = 7;
const HEADER: usize = 4 + 2 * MAX;
const TABLE: usize = HEADER + 340 * MAX;

fn key(tok: &Tokenizer) -> Vec<usize> {
    tok.encode("User:", true, false)
}

pub(super) fn matched(tok: &Tokenizer, prompt: &[usize]) -> usize {
    let ids = key(tok);
    if prompt.len() > ids.len() && prompt.starts_with(&ids) {
        ids.len()
    } else {
        0
    }
}

fn location(bank: &[u8]) -> Result<usize, String> {
    let mut offsets = bank
        .windows(MARKER.len())
        .enumerate()
        .filter_map(|(i, w)| (w == MARKER).then_some(i + MARKER.len()));
    let index = offsets.next().ok_or("missing chat prefix table")?;
    if offsets.next().is_some() || index + TABLE > bank.len() {
        return Err("invalid chat prefix span".into());
    }
    Ok(index)
}

pub(crate) fn install(bank: &mut [u8], tables: &Path, tok: &Tokenizer) -> Result<(), String> {
    let ids = key(tok);
    if !(1..=MAX).contains(&ids.len()) || ids.iter().any(|&n| n >= 512) {
        return Err("invalid chat prefix ids".into());
    }
    let at = location(bank)?;
    let dest = &mut bank[at..at + TABLE];
    if dest.iter().any(|&b| b != 0) {
        return Err("prefix table overlaps code".into());
    }
    let mut model = IntTransformer::load(tables)?;
    let stride = ids.len() * 68;
    dest[..2].copy_from_slice(&(ids.len() as u16).to_le_bytes());
    dest[2..4].copy_from_slice(&(stride as u16).to_le_bytes());
    for (pos, &id) in ids.iter().enumerate() {
        dest[4 + 2 * pos..6 + 2 * pos].copy_from_slice(&(id as u16).to_le_bytes());
        model.forward(id, pos);
    }
    let rows = model.pack_prefix_kv(ids.len())?;
    for (pos, row) in rows.as_chunks::<340>().0.iter().enumerate() {
        for (layer, pair) in row.as_chunks::<68>().0.iter().enumerate() {
            let start = HEADER + layer * stride + pos * 68;
            dest[start..start + 68].copy_from_slice(pair);
        }
    }
    Ok(())
}

// Mismatch only the last ID to exercise the full key check in both core jobs.
pub(super) fn mismatched_fixture(rom: &mut [u8]) -> Result<(), String> {
    let bank = &mut rom[14 * 32768..15 * 32768];
    let at = location(bank)?;
    let n = usize::from(u16::from_le_bytes([bank[at], bank[at + 1]]));
    if !(1..=MAX).contains(&n) {
        return Err("bad synthetic prefix".into());
    }
    bank[at + 4 + 2 * (n - 1)] ^= 1;
    crate::sfc::fix_lorom_checksum(rom)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    #[test]
    fn fixed_key_requires_another_position_and_every_id() {
        let tok = super::super::fixture_tokenizer();
        let mut ids = key(&tok);
        assert_eq!(matched(&tok, &ids), 0);
        ids.push(13);
        assert_eq!(matched(&tok, &ids), ids.len() - 1);
        for i in 0..ids.len() - 1 {
            ids[i] ^= 1;
            assert_eq!(matched(&tok, &ids), 0);
            ids[i] ^= 1;
        }
    }

    #[test]
    fn packed_prefix_uses_layer_major_dma_order() {
        let tables = Scratch::new("quick-prefix").unwrap();
        super::super::synthetic_pack(tables.path()).unwrap();
        let tok = super::super::fixture_tokenizer();
        let mut bank = MARKER.to_vec();
        assert!(location(&bank).is_err());
        bank.resize(MARKER.len() + TABLE, 0);
        install(&mut bank, tables.path(), &tok).unwrap();
        assert!(install(&mut bank, tables.path(), &tok).is_err());
        let turn = super::super::reference(tables.path(), &tok, 64, "HEY").unwrap();
        let n = matched(&tok, &turn.prompt);
        assert!(n > 0);
        let data = &bank[MARKER.len()..];
        assert_eq!(data[0] as usize, n);
        assert_eq!(u16::from_le_bytes([data[2], data[3]]) as usize, n * 68);
        for pos in 0..n {
            for layer in 0..5 {
                let dst = HEADER + (layer * n + pos) * 68;
                let src = (5 * pos + layer) * 68;
                assert_eq!(data[dst..dst + 68], turn.kv[src..src + 68]);
            }
        }
        bank.extend(MARKER);
        assert!(location(&bank).is_err());
        assert!(location(&[]).is_err());
    }
}
