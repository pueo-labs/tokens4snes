//! Offline scoring of a Voice Workshop free-transcription ballot.
//! Each subject contributes four first hearings and two consistency probes.
use crate::sfc::{read_capped, sha256_hex};
use std::path::{Path, PathBuf};

const PHRASES: [&str; 4] = ["MOO PAP", "PAP MOO", "SOUP MOO", "SOME MOO"];

fn value<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, String> {
    let mut hits = args.iter().enumerate().filter(|(_, s)| *s == flag);
    let Some((i, _)) = hits.next() else {
        return Ok(None);
    };
    if hits.next().is_some() {
        return Err(format!("duplicate {flag}"));
    }
    args.get(i + 1)
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .map(|s| Some(s.as_str()))
        .ok_or_else(|| format!("missing value for {flag}"))
}

pub(crate) fn options(args: &[String]) -> Result<Option<(PathBuf, usize)>, String> {
    let order = value(args, "--audition-order")?;
    let Some(dir) = value(args, "--auditions")? else {
        return if order.is_some() {
            Err("--audition-order requires --auditions".into())
        } else {
            Ok(None)
        };
    };
    let order = order
        .unwrap_or("1")
        .parse::<usize>()
        .ok()
        .filter(|v| (1..=4).contains(v))
        .ok_or("choose a voice order from 1 through 4")?;
    Ok(Some((dir.into(), order)))
}

pub(crate) fn permutation(order: usize) -> [usize; 6] {
    // Preserve the original order as group 1. Each phrase occupies each
    // first-hearing position once and repeats twice over four groups.
    [2, 0, 3, 1, 2, 1].map(|id| (id + order - 1) % 4)
}

fn table(path: &Path) -> Result<String, String> {
    let data = read_capped(path, 8192)?;
    String::from_utf8(data).map_err(|_| "expected UTF-8 TSV".to_owned())
}

fn rows<'a>(data: &'a str, header: &str) -> Result<Vec<Vec<&'a str>>, String> {
    let mut lines = data.lines();
    if lines.next() != Some(header) {
        return Err(format!("expected header {header:?}"));
    }
    let mut records = Vec::new();
    for i in 1..=6 {
        let row: Vec<_> = lines
            .next()
            .ok_or("incomplete six-clip table")?
            .split('\t')
            .collect();
        if row.len() != header.split('\t').count() || row[0] != format!("clip-{i}.wav") {
            return Err(format!(
                "wrong columns, duplicate or misplaced clip on row {i}"
            ));
        }
        records.push(row);
    }
    if lines.next().is_some() {
        return Err("unexpected rows after clip 6".into());
    }
    Ok(records)
}

fn checked_order(dir: &Path) -> Result<usize, String> {
    let key = table(&dir.join("reveal-after-listening.tsv"))?;
    let lines = rows(&key, "clip\tinput\twav_sha256")?;
    let order = (1..=4)
        .find(|&group| {
            lines
                .iter()
                .zip(permutation(group))
                .all(|(r, id)| r[1] == PHRASES[id])
        })
        .ok_or("unrecognized voice reveal order")?;
    for (i, line) in lines.iter().enumerate() {
        let bytes = read_capped(&dir.join(line[0]), 1024 * 1024)?;
        if !bytes.starts_with(b"RIFF")
            || bytes.get(8..12) != Some(b"WAVE")
            || sha256_hex(&bytes) != line[2]
        {
            return Err(format!("clip {} does not match the reveal file", i + 1));
        }
        for prior in &lines[..i] {
            if (line[1] == prior[1]) != (line[2] == prior[2]) {
                return Err("repeated-clip audio or distinct-phrase binding changed".into());
            }
        }
    }
    Ok(order)
}

pub(crate) fn verify(dir: &Path) -> Result<(), String> {
    checked_order(dir).map(|_| ())
}

#[derive(Debug, Default, PartialEq)]
struct Ballot {
    exact: usize,
    words: [usize; 2],
    repeats: usize,
    unknown: usize,
}

fn score(data: &str, order: usize) -> Result<Ballot, String> {
    let lines = rows(data, "clip\twords_heard")?;
    let mut heard = Vec::new();
    let mut stats = Ballot::default();
    for (i, line) in lines.iter().enumerate() {
        let words: Vec<_> = line[1]
            .split_whitespace()
            .map(|word| word.to_ascii_uppercase())
            .collect();
        if words.is_empty() || words.len() > 16 || line[1].chars().any(char::is_control) {
            return Err(format!("enter a transcription or ? for clip {}", i + 1));
        }
        if i < 4 {
            let expected = PHRASES[permutation(order)[i]]
                .split_whitespace()
                .collect::<Vec<_>>();
            stats.exact += usize::from(words == expected);
            for (j, word) in expected.iter().enumerate() {
                stats.words[j] += usize::from(words.get(j).is_some_and(|v| v == word));
                stats.unknown += usize::from(words.get(j).is_none_or(|v| v == "?"));
            }
        }
        heard.push(words);
    }
    for (a, b) in [(0, 4), (3, 5)] {
        if heard[a] == heard[b] && !heard[a].iter().any(|w| w == "?") {
            stats.repeats += 1;
        }
    }
    Ok(stats)
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let dir = value(args, "--kit")?.ok_or("voice-score needs --kit")?;
    let response = value(args, "--responses")?.ok_or("voice-score needs --responses")?;
    let order = checked_order(Path::new(dir))?;
    let s = score(&table(Path::new(response))?, order)?;
    Ok(format!(
        "Voice Workshop order {order}, one listener. First hearings: exact {}/4, first word {}/4, second word {}/4, missing or unclear {}/8. Repeat agreement {}/2. No population estimate.",
        s.exact, s.words[0], s.words[1], s.unknown, s.repeats
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn form(words: [&str; 6]) -> String {
        let mut rows = String::from("clip\twords_heard\n");
        for (i, w) in words.into_iter().enumerate() {
            rows.push_str(&format!("clip-{}.wav\t{w}\n", i + 1));
        }
        rows
    }

    #[test]
    fn balanced_orders_match_the_first_kit_and_keep_repeats_out_of_the_denominator() {
        assert_eq!(permutation(1), [2, 0, 3, 1, 2, 1]);
        for pos in 0..4 {
            let mut ids = [1, 2, 3, 4].map(|order| permutation(order)[pos]);
            ids.sort();
            assert_eq!(ids, [0, 1, 2, 3]);
        }
        for order in 1..=4 {
            let answers = form(permutation(order).map(|id| PHRASES[id]));
            assert_eq!(
                score(&answers, order).unwrap(),
                Ballot {
                    exact: 4,
                    words: [4, 4],
                    repeats: 2,
                    unknown: 0
                }
            );
        }
        let mixed = form([
            "soup moo",
            "MOO ?",
            "some",
            "pap moo extra",
            "SOUP   MOO",
            "?",
        ]);
        assert_eq!(
            score(&mixed.replace('\n', "\r\n"), 1).unwrap(),
            Ballot {
                exact: 1,
                words: [4, 2],
                repeats: 1,
                unknown: 2
            }
        );
        let unclear = score(&form(["?"; 6]), 1).unwrap();
        assert_eq!((unclear.unknown, unclear.repeats), (8, 0));
        for bad in [
            form([""; 6]),
            mixed.replace("clip-2", "clip-1"),
            mixed.replace("clip-4", "../a"),
            mixed.clone() + "\n",
            mixed.replace("MOO ?", "MOO\t?"),
        ] {
            assert!(score(&bad, 1).is_err());
        }
    }

    #[test]
    fn kit_rejects_a_swapped_wav_or_modified_reveal() {
        let tmp = crate::scratch::Scratch::new("voice-key").unwrap();
        let dir = tmp.path();
        let mut key = "clip\tinput\twav_sha256\n".to_owned();
        for (i, id) in permutation(3).into_iter().enumerate() {
            let file = format!("clip-{}.wav", i + 1);
            let bytes = format!("RIFF0000WAVE{id}");
            key.push_str(&format!(
                "{file}\t{}\t{}\n",
                PHRASES[id],
                sha256_hex(bytes.as_bytes())
            ));
            fs::write(dir.join(file), bytes).unwrap();
        }
        let reveal = dir.join("reveal-after-listening.tsv");
        fs::write(&reveal, &key).unwrap();
        assert_eq!(checked_order(dir).unwrap(), 3);
        fs::write(&reveal, key.replacen("MOO PAP", "SOUP MOO", 1)).unwrap();
        assert!(verify(dir).is_err());
        fs::write(&reveal, &key).unwrap();
        fs::copy(dir.join("clip-1.wav"), dir.join("clip-2.wav")).unwrap();
        assert!(verify(dir).is_err());
    }

    #[test]
    fn order_requires_a_unique_destination_and_valid_group() {
        for flags in [
            "--audition-order 1",
            "--auditions out --audition-order 5",
            "--auditions a --auditions b",
            "--auditions",
            "--auditions out --audition-order 0",
        ] {
            assert!(
                options(
                    &flags
                        .split_whitespace()
                        .map(String::from)
                        .collect::<Vec<_>>()
                )
                .is_err()
            );
        }
        assert_eq!(
            options(&["--auditions".into(), "kit".into()]).unwrap(),
            Some(("kit".into(), 1))
        );
    }
}
