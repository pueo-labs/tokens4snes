//! Load user-only supervision from the verified training split of a tool trace corpus.
use crate::assistant_cases::typed::{questions, recover};
use crate::assistant_tools::Call;
use crate::corpus_reader::{CorpusSplit, read_verified_split};
use crate::ref_model::Tokenizer;
use crate::sfc::{EXPECTED_TOK_SHA256, read_capped, sha256_hex};
use std::path::Path;

type Examples = Vec<(String, u8)>;

pub(super) fn training(repo: &Path, dir: &Path) -> Result<(String, Examples), String> {
    let manifest = read_capped(&dir.join("manifest.tsv"), 1024 * 1024)?;
    let tokenizer = read_capped(&repo.join("models/tok512.bin"), 16384)?;
    if sha256_hex(&tokenizer) != EXPECTED_TOK_SHA256 {
        return Err("expected the pinned tok512 tokenizer".into());
    }
    let tokenizer = Tokenizer::from_bytes(&tokenizer)?;
    let split = read_verified_split(
        &manifest,
        "train",
        &read_capped(&dir.join("train.tok"), 64 * 1024 * 1024)?,
        &read_capped(&dir.join("train.idx"), 2 * 1024 * 1024)?,
        EXPECTED_TOK_SHA256,
    )?;
    Ok((sha256_hex(&manifest), examples(&split, &tokenizer)?))
}

fn examples(split: &CorpusSplit, tokenizer: &Tokenizer) -> Result<Examples, String> {
    if split.starts.is_empty() {
        return Err("empty tool trace training split".into());
    }
    (0..split.starts.len())
        .map(|i| {
            let read = || {
                let ids = split.doc(i);
                if !(3..=256).contains(&ids.len()) || split.bytes[i] > 1024 {
                    return Err("tool trace exceeds document budget");
                }
                let mut bytes = Vec::new();
                let mut prev = 1;
                for &id in &ids[1..ids.len() - 1] {
                    if id < 3 {
                        return Err("unexpected special token inside tool trace");
                    }
                    bytes.extend_from_slice(&tokenizer.decode_bytes(prev, usize::from(id)));
                    prev = usize::from(id);
                }
                if bytes.len() != split.bytes[i] as usize
                    || !bytes.iter().all(|&b| b == b'\n' || (32..=126).contains(&b))
                {
                    return Err("tool trace disagrees with source byte count or ASCII contract");
                }
                let doc = std::str::from_utf8(&bytes).map_err(|_| "invalid tool trace UTF-8")?;
                example(doc)
            };
            read().map_err(|error| format!("tool trace train document {i}: {error}"))
        })
        .collect()
}

fn content<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix)
        .filter(|text| !text.is_empty() && text.trim() == *text)
}

fn example(doc: &str) -> Result<(String, u8), &'static str> {
    let mut lines = doc.split('\n');
    let user = lines
        .next()
        .and_then(|line| content(line, "User: "))
        .ok_or("expected User turn")?;
    let next = lines.next().ok_or("missing assistant turn")?;
    if content(next, "Bot: ").is_some() {
        if lines.next().is_some() || recover(user).is_ok() {
            return Err("invalid no-call tool trace");
        }
        return Ok((user.to_owned(), 0));
    }
    let call: Call = content(next, "Call: ")
        .ok_or("expected canonical Call turn")?
        .parse()
        .map_err(|_| "invalid canonical Call")?;
    if recover(user).ok() != Some(call) || !questions(call).iter().any(|q| q == user) {
        return Err("tool request disagrees with call arguments");
    }
    let result = lines
        .next()
        .and_then(|line| content(line, "Result: "))
        .ok_or("expected Result turn")?;
    let value = result
        .parse::<u16>()
        .ok()
        .filter(|value| value.to_string() == result)
        .ok_or("expected canonical unsigned result")?;
    let reply = lines
        .next()
        .and_then(|line| content(line, "Bot: "))
        .ok_or("expected Bot turn")?;
    if lines.next().is_some() {
        return Err("unexpected turn after reply");
    }
    let (label, valid, expected_reply) = match call {
        Call::Multiply { a, b } => (1, value == a * b, format!("{value}.")),
        Call::Convert { metres } => (2, value == metres * 100, format!("{value} cm.")),
        // Corpus documents omit the starting RNG. Verify the attainable
        // sum range and the rendered result, never invent a seed.
        Call::Dice { count, sides } => (
            3,
            (count..=count * sides).contains(&value),
            format!("{value} in total."),
        ),
    };
    if !valid || reply != expected_reply {
        return Err("tool result or reply disagrees with call");
    }
    Ok((user.to_owned(), label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_only_the_user_request_for_all_labels() {
        for (doc, expected) in [
            (
                "User: Divide 3 by 2.\nBot: I can only multiply.",
                ("Divide 3 by 2.", 0),
            ),
            (
                "User: What is 37 times 12?\nCall: multiply(a=37, b=12)\nResult: 444\nBot: 444.",
                ("What is 37 times 12?", 1),
            ),
            (
                "User: Convert 21 m to cm.\nCall: convert(metres=21)\nResult: 2100\nBot: 2100 cm.",
                ("Convert 21 m to cm.", 2),
            ),
            (
                "User: Roll 2d6.\nCall: dice(count=2, sides=6)\nResult: 12\nBot: 12 in total.",
                ("Roll 2d6.", 3),
            ),
        ] {
            assert_eq!(example(doc), Ok((expected.0.to_owned(), expected.1)));
        }
    }

    #[test]
    fn rejects_malformed_and_contradictory_traces() {
        let good = "User: Roll 2d6.\nCall: dice(count=2, sides=6)\nResult: 12\nBot: 12 in total.";
        for bad in [
            good.replace("User: ", "System: "),
            good.replace("2d6", "-2d6"),
            good.replace("sides=6", "sides=5"),
            good.replace("12", "13"),
            good.replace("Result: 12", "Result: 012"),
            good.replace("Bot: 12", "Bot: 11"),
            format!("{good}\nUser: Again."),
            "User: Roll 2d6.\nBot: Hello.".into(),
            "User: Hi.\nBot: ".into(),
            "User: Convert 1 m to cm.\nCall: convert(metres=1)\nResult: 10\nBot: 10 cm.".into(),
        ] {
            assert!(example(&bad).is_err(), "{bad}");
        }
    }
}
