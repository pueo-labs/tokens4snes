//! Compile the offline reference deck into a bounded, collision-free
//! two-letter directory. The reference search below scans plain card text
//! independently of the packed posting lists used by the cartridge.
use crate::chat_font::tile;
use std::collections::{BTreeMap, HashSet};

const CARDS: &str = include_str!("../../../test/assist/quick-cards.tsv");
const IGNORE: &str = "WHAT IS ARE THE A AN OF IN ON TO DO DOES HOW MANY MUCH TELL ME ABOUT SHOW FIND LOOK UP PLEASE FOR";
const MARKER: &[u8] = b"TOKENS4SNES-QUICK1\0";
const DIRECTORY: usize = 26 * 32;
const MAX_RECORDS: usize = 6000;
pub(super) const LABELS: [&str; 7] = [
    "X QUICK     START NEURAL CHAT",
    "MATH AND 64 REFERENCE CARDS",
    "CALCULATOR",
    "REFERENCE CARD 00",
    "NO UNIQUE MATCH",
    "TRY SIX TIMES NINE OR MARS",
    "L AND R TOGETHER CLEAR TEXT",
];

pub(super) struct Card<'a> {
    pub id: &'a str,
    terms: Vec<&'a str>,
    pub answer: &'a str,
}

pub(super) fn tiles(s: &str) -> Result<[u8; 30], String> {
    if s.len() > 30
        || !s
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || b" ,.'!:".contains(&c))
    {
        return Err(format!("invalid quick line {s:?}"));
    }
    let mut row = [0; 30];
    for (cell, c) in row.iter_mut().zip(s.chars()) {
        *cell = tile(c);
    }
    Ok(row)
}

fn parse(raw: &str) -> Result<Vec<Card<'_>>, String> {
    let mut ids = HashSet::new();
    let mut cards = Vec::new();
    for line in raw.lines() {
        let mut fields = line.split('\t');
        let (Some(id), Some(words), Some(answer), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(format!("malformed reference card {line:?}"));
        };
        let terms = words.split(' ').collect::<Vec<_>>();
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || !ids.insert(id)
            || !(3..=8).contains(&terms.len())
            || answer.trim() != answer
            || answer.is_empty()
        {
            return Err(format!("invalid reference card {id}"));
        }
        tiles(answer)?;
        for (i, &word) in terms.iter().enumerate() {
            if !(1..=30).contains(&word.len())
                || !word.bytes().all(|b| b.is_ascii_uppercase())
                || terms[..i].contains(&word)
                || IGNORE.split(' ').any(|s| s == word)
            {
                return Err(format!("invalid term {word:?} on {id}"));
            }
        }
        cards.push(Card { id, terms, answer });
    }
    if cards.len() != 64 {
        return Err("quick search needs exactly 64 reference cards".into());
    }
    Ok(cards)
}

pub(super) fn cards() -> Result<Vec<Card<'static>>, String> {
    parse(CARDS)
}

pub(super) fn search(cards: &[Card<'_>], raw: &str) -> u64 {
    let mut mask = 0u64;
    for (i, card) in cards.iter().enumerate() {
        if raw
            .split_ascii_whitespace()
            .all(|word| IGNORE.split(' ').any(|s| s == word) || card.terms.contains(&word))
        {
            mask |= 1u64 << i;
        }
    }
    mask
}

fn bucket(term: &str) -> usize {
    let bytes = term.as_bytes();
    usize::from(bytes[0] - b'A') * 32 + bytes.get(1).map_or(0, |b| usize::from(*b - b'@'))
}

fn pack(cards: &[Card<'_>]) -> Result<Vec<u8>, String> {
    let mut masks = BTreeMap::new();
    let mut bytes = Vec::new();
    for label in LABELS {
        bytes.extend(tiles(label)?);
    }
    for (n, card) in cards.iter().enumerate() {
        for &word in &card.terms {
            *masks.entry(word).or_insert(0u64) |= 1 << n;
        }
        bytes.extend(tiles(card.answer)?);
        bytes.extend([0, 0]);
    }
    for word in IGNORE.split(' ') {
        masks.insert(word, u64::MAX);
    }
    let mut groups = vec![Vec::new(); DIRECTORY];
    for (word, mask) in masks {
        let group = &mut groups[bucket(word)];
        let tail = word.get(2..).unwrap_or("");
        group.push((tail.len() + 1) as u8);
        group.extend(tail.bytes().map(|b| b - b'@'));
        group.extend(mask.to_le_bytes());
    }
    // Empty directory slots point to a shared terminator at offset zero.
    let mut records = vec![0u8];
    for group in groups {
        let mut offset = 0u16;
        if !group.is_empty() {
            offset = u16::try_from(records.len()).map_err(|_| "quick index offset overflow")?;
            records.extend(group);
            records.push(0);
        }
        bytes.extend(offset.to_le_bytes());
    }
    // The 65816 reads a word at the terminator. Reserve one guard byte.
    if records.len() >= MAX_RECORDS {
        return Err("quick reference index exceeds its bank allocation".into());
    }
    records.resize(MAX_RECORDS, 0);
    bytes.extend(records);
    Ok(bytes)
}

pub(crate) fn install(rom: &mut [u8]) -> Result<(), String> {
    let mut offsets = rom
        .windows(MARKER.len())
        .enumerate()
        .filter_map(|(i, b)| (b == MARKER).then_some(i + MARKER.len()));
    let at = offsets.next().ok_or("missing quick reference table")?;
    if offsets.next().is_some() {
        return Err("duplicate quick reference table".into());
    }
    let data = pack(&cards()?)?;
    let dest = rom
        .get_mut(at..at + data.len())
        .ok_or("short quick reference table")?;
    if dest.iter().any(|&b| b != 0) {
        return Err("quick reference table overlaps code".into());
    }
    dest.copy_from_slice(&data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_word_and_prefix_bucket_matches_the_independent_scan() {
        let deck = cards().unwrap();
        let data = pack(&deck).unwrap();
        let dir = &data[LABELS.len() * 30 + 64 * 32..];
        let records = &dir[DIRECTORY * 2..];
        for word in deck
            .iter()
            .flat_map(|c| c.terms.iter().copied())
            .chain(IGNORE.split(' '))
            .chain(["Z", "AA", "MARTIAN", "MAR", "CARTOON"])
        {
            let b = bucket(word) * 2;
            let mut cursor = u16::from_le_bytes([dir[b], dir[b + 1]]) as usize;
            let mut mask = 0;
            while records[cursor] != 0 {
                let n = usize::from(records[cursor] - 1);
                let suffix = &records[cursor + 1..cursor + 1 + n];
                cursor += 1 + n;
                if suffix
                    .iter()
                    .copied()
                    .eq(word.bytes().skip(2).map(|b| b - b'@'))
                {
                    mask = u64::from_le_bytes(records[cursor..cursor + 8].try_into().unwrap());
                    break;
                }
                cursor += 8;
            }
            assert_eq!(mask, search(&deck, word), "{word}");
        }
    }

    #[test]
    fn installer_and_card_validation_fail_closed() {
        let len = pack(&cards().unwrap()).unwrap().len();
        let mut rom = MARKER.to_vec();
        assert!(install(&mut rom).is_err());
        rom.resize(rom.len() + len, 0);
        install(&mut rom).unwrap();
        assert!(install(&mut rom).is_err());
        rom.extend(MARKER);
        assert!(install(&mut rom).is_err());
        assert!(install(&mut []).is_err());
        for bad in ["", "x\tONE TWO THREE\tHELLO", "not a card"] {
            assert!(parse(bad).is_err());
        }
        for bad in [
            "THE PLANET SUN",
            "NOT NOT NOW",
            "bad WORD HERE",
            "WORD  BAD",
            "A1 LETTER BAD",
        ] {
            assert!(parse(&CARDS.replacen("MERCURY PLANET ORBIT SUN INNER", bad, 1)).is_err());
        }
        assert!(tiles("MiXeD").is_err());
        assert!(tiles(&"X".repeat(31)).is_err());
    }
}
