//! Validated reply records and the learned weights for Quick Chat contacts.

#[path = "chat_cast_model.rs"]
pub(super) mod model;

use crate::chat_font;
use std::collections::HashSet;

const SOURCE: &str = include_str!("../../../test/assist/chat-cast.tsv");
const LABELS: [&str; 38] = [
    "other",
    "hello",
    "name",
    "job",
    "home",
    "friend",
    "food",
    "fear",
    "dream",
    "joke",
    "story",
    "secret",
    "help",
    "sad",
    "happy",
    "thanks",
    "bye",
    "again",
    "yes",
    "no",
    "nextstory",
    "nextjoke",
    "invite",
    "saved",
    "corrected",
    "readnote",
    "nonote",
    "shared",
    "signoff",
    "cleared",
    "wrongrole",
    "badpier",
    "",
    "",
    "",
    "starterone",
    "startertwo",
    "starterthree",
];
const WIDTH: usize = 30;
const RECORD: usize = 64;
const ROWS_PER_CONTACT: usize = 64;
const CONTACTS: usize = 2;

pub(super) type Samples = Vec<(String, usize)>;

fn valid_prompt(text: &str) -> bool {
    (1..=WIDTH).contains(&text.len())
        && text
            .split(' ')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_uppercase()))
}

fn render(line: &str, dest: &mut [u8], pier: bool) -> Result<(), String> {
    if !(1..=WIDTH).contains(&line.len()) {
        return Err("reply line needs 1 through 30 display characters".into());
    }
    let (line, dest) = if pier {
        let rest = line
            .strip_prefix("#      ")
            .ok_or("pier reply needs a placeholder and six spaces at the start of line two")?;
        (rest, &mut dest[7..])
    } else {
        (line, dest)
    };
    if line.is_empty() || line.trim() != line {
        return Err("reply line needs visible text without leading or trailing spaces".into());
    }
    for (out, byte) in dest.iter_mut().zip(line.bytes()) {
        if !byte.is_ascii_uppercase() && !matches!(byte, b' ' | b',' | b'.' | b'\'' | b'?' | b'!') {
            return Err("reply contains an unsupported display character".into());
        }
        *out = chat_font::tile(char::from(byte));
    }
    Ok(())
}

fn reply(record: &mut [u8], text: &str, row: usize) -> Result<(), String> {
    if row >= 35 && !valid_prompt(text) {
        return Err("starter needs an uppercase single-line prompt".into());
    }
    let (first, second) = text.split_once('|').unwrap_or((text, ""));
    let pier = matches!(row, 23..=25 | 27 | 28);
    if second.is_empty() && (pier || text.contains('|')) {
        return Err("missing second reply line".into());
    }
    render(first, &mut record[..WIDTH], false)?;
    if !second.is_empty() {
        render(second, &mut record[WIDTH..WIDTH * 2], pier)?;
    }
    Ok(())
}

fn parse(raw: &str) -> Result<(Vec<u8>, Samples), String> {
    let mut rows = raw.lines();
    let mut packed = vec![0; CONTACTS * ROWS_PER_CONTACT * RECORD];
    let mut seen = HashSet::new();
    let mut samples = Vec::new();
    for (id, label) in LABELS.iter().enumerate() {
        let line = rows
            .next()
            .ok_or_else(|| format!("missing chat row {label}"))?;
        if label.is_empty() {
            if !line.is_empty() {
                return Err(format!("runtime tool row {id} must be blank"));
            }
            continue;
        }
        let fields: Vec<_> = line.split('\t').collect();
        let [name, examples, rune, mara] = fields.as_slice() else {
            return Err(format!("chat row {label} needs four columns"));
        };
        if name != label {
            return Err(format!("expected chat row {label}, found {name}"));
        }
        if (1..20).contains(&id) {
            for sample in examples.split('|') {
                if !valid_prompt(sample) || !seen.insert(sample) {
                    return Err(format!("invalid or duplicate example in chat row {label}"));
                }
                samples.push((sample.to_owned(), id));
            }
        } else if !examples.is_empty() {
            return Err(format!("chat row {label} must not have training examples"));
        }
        for (contact, text) in [rune, mara].into_iter().enumerate() {
            let start = (contact * ROWS_PER_CONTACT + id) * RECORD;
            reply(&mut packed[start..start + RECORD], text, id)
                .map_err(|e| format!("chat row {label}, contact {}: {e}", contact + 1))?;
        }
    }
    if rows.next().is_some() {
        return Err("unexpected chat rows after the last starter".into());
    }
    Ok((packed, samples))
}

pub(super) fn extend(samples: &mut Samples, raw: &str) -> Result<(), String> {
    let mut seen: HashSet<_> = samples.iter().map(|r| r.0.clone()).collect();
    for line in raw.lines() {
        let (topic, text) = line.split_once('\t').ok_or("expected topic and request")?;
        let id = topic.parse::<usize>().map_err(|_| "invalid topic")?;
        if id >= 20 || !valid_prompt(text) || !seen.insert(text.to_owned()) {
            return Err(format!("invalid or duplicate chat example {line}"));
        }
        samples.push((text.to_owned(), id));
    }
    Ok(())
}

pub(super) fn training() -> Result<(Vec<u8>, Samples, usize), String> {
    let (replies, mut samples) = parse(SOURCE)?;
    let original = samples.len();
    extend(
        &mut samples,
        include_str!("../../../test/assist/chat-cast-extra.tsv"),
    )?;
    Ok((replies, samples, original))
}

pub(super) fn pack() -> Result<(Vec<u8>, Vec<u8>), String> {
    let (replies, samples, _) = training()?;
    Ok((replies, model::contrast(&samples)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_rows_validate_before_training_and_evaluation() {
        let (_, samples, original) = training().unwrap();
        assert_eq!((original, samples.len()), (196, 455));
        assert_eq!(samples.iter().filter(|(_, y)| *y == 0).count(), 114);
        for bad in [
            "0",
            "A\tZ",
            "20\tZ",
            "0\t",
            "1\ta",
            "0\tHEY",
            "0\tXYZ\n3\tXYZ",
            "0\tA  B",
        ] {
            assert!(extend(&mut samples.clone(), bad).is_err(), "{bad}");
        }
        let (_, weights) = pack().unwrap();
        assert_eq!(
            crate::sfc::sha256_hex(&weights),
            "4b5a9560d8cc88833223fcfb41ad7ea7823642b96d4a9690ba45988b239e0fbd"
        );
    }

    fn record(bytes: &[u8], contact: usize, id: usize) -> &[u8] {
        let start = (contact * ROWS_PER_CONTACT + id) * RECORD;
        &bytes[start..start + RECORD]
    }

    #[test]
    fn reply_banks_reserve_pier_and_tool_tiles() {
        let (bytes, _) = pack().unwrap();
        assert_eq!(bytes.len(), 8192);
        for contact in 0..2 {
            for id in [23, 24, 25, 27, 28] {
                let row = record(&bytes, contact, id);
                assert_eq!(&row[30..37], &[0; 7]);
                assert_ne!(row[37], 0);
                assert_eq!(&row[60..], &[0; 4]);
            }
            for id in (32..=34).chain(38..64) {
                assert_eq!(record(&bytes, contact, id), &[0; RECORD]);
            }
        }
        for (contact, requests) in [
            (0, ["HEY", "SIX TIMES NINE", "SHARE NOTE"]),
            (1, ["HEY", "HALF OF SEVEN", "SIGN OFF"]),
        ] {
            for (offset, request) in requests.into_iter().enumerate() {
                let row = record(&bytes, contact, 35 + offset);
                let prefix: Vec<_> = request.chars().map(chat_font::tile).collect();
                assert_eq!(&row[..prefix.len()], prefix.as_slice());
                assert!(row[prefix.len()..].iter().all(|&byte| byte == 0));
            }
        }
    }

    #[test]
    fn authored_samples_win_and_key_prompts_clear_native_gates() {
        let (_, samples) = parse(SOURCE).unwrap();
        let (_, weights) = pack().unwrap();
        assert_eq!(weights.len(), 1024 * 20);
        for (request, label) in &samples {
            let scores = model::classify(&weights, request);
            assert!(
                scores
                    .iter()
                    .enumerate()
                    .all(|(id, &s)| id == *label || s < scores[*label]),
                "{request}: {scores:?}"
            );
        }
        for (request, label) in [
            ("HEY", 1),
            ("TELL ME A STORY", 10),
            ("GO ON", 17),
            ("YES", 18),
            ("AGAIN", 17),
        ] {
            let scores = model::classify(&weights, request);
            let rival = scores
                .iter()
                .enumerate()
                .filter(|&(id, _)| id != label)
                .map(|(_, &score)| score)
                .max()
                .unwrap();
            assert!(
                scores[label] >= 256 && scores[label] - rival >= 96,
                "{request}: {scores:?}"
            );
        }
    }

    #[test]
    fn rejects_misordered_rows_duplicate_training_and_invalid_display() {
        assert!(parse(&SOURCE.replacen("hello\t", "name\t", 1)).is_err());
        assert!(parse(&SOURCE.replacen("HELLO|HI|HEY", "HELLO|HELLO|HEY", 1)).is_err());
        assert!(parse(&SOURCE.replacen("#      ", "#     ", 1)).is_err());
        assert!(parse(&SOURCE.replacen("THAT ONE RAN OFF MY PAGE.", "that", 1)).is_err());
        assert!(
            parse(&SOURCE.replacen("\n\n\n\nstarterone", "\nJUNK\n\n\nstarterone", 1)).is_err()
        );
        assert!(
            parse(&SOURCE.replacen(
                "HEY\tHEY",
                " TOO LONG BY A LOT AND STARTS WITH SPACE\tHEY",
                1
            ))
            .is_err()
        );
        assert!(parse(&format!("{SOURCE}extra")).is_err());
    }
}
