//! Shared transcript and stopping rules for float and integer assistant decoding.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StopReason {
    EndToken,
    NextUser,
    CompleteCall,
    MalformedCall,
    TokenLimit,
    PositionLimit,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Reply {
    pub(crate) text: String,
    pub(crate) stopped: bool,
    /// Includes a terminating special token or the piece that triggered a text stop.
    pub(crate) token_ids: Vec<usize>,
    pub(crate) prompt_ids: Vec<usize>,
    pub(crate) reason: StopReason,
}

/// The bytes one generated token adds, before UTF-8 replacement and trimming.
pub(crate) fn piece_bytes(vocab: &[Vec<u8>], id: usize) -> Vec<u8> {
    let piece = &vocab[id];
    if piece.len() == 6
        && piece.starts_with(b"<0x")
        && piece.ends_with(b">")
        && let Ok(hex) = std::str::from_utf8(&piece[3..5])
        && let Ok(byte) = u8::from_str_radix(hex, 16)
    {
        return vec![byte];
    }
    piece.clone()
}

/// Decode from BOS-prefixed tokens. The caller selects the position budget and
/// supplies the next token for a prefix that grows by one token per call.
pub(crate) fn greedy<E>(
    prompt_ids: Vec<usize>,
    vocab: &[Vec<u8>],
    max: usize,
    positions: usize,
    mut next: impl FnMut(&[usize]) -> Result<usize, E>,
    mut well_formed_call: impl FnMut(&str) -> bool,
) -> Result<Reply, E> {
    use StopReason::*;
    let start = prompt_ids.len();
    let mut ids = prompt_ids.clone();
    let mut bytes = Vec::new();
    let (reason, text) = loop {
        let limit = if ids.len() - start >= max {
            Some(TokenLimit)
        } else if ids.len() >= positions {
            Some(PositionLimit)
        } else {
            None
        };
        if let Some(reason) = limit {
            break (reason, String::from_utf8_lossy(&bytes).trim().to_owned());
        }
        let token = next(&ids)?;
        ids.push(token);
        if token == 1 || token == 2 {
            break (EndToken, String::from_utf8_lossy(&bytes).trim().to_owned());
        }
        bytes.extend(piece_bytes(vocab, token));
        let text = String::from_utf8_lossy(&bytes);
        if let Some(i) = text.find("\nUser:") {
            break (NextUser, text[..i].trim().to_owned());
        }
        if let Some(line) = text
            .trim_start()
            .strip_suffix('\n')
            .and_then(|done| done.lines().next_back())
            && line.starts_with("Call:")
        {
            let reason = if well_formed_call(line) {
                CompleteCall
            } else {
                MalformedCall
            };
            break (reason, text.trim().to_owned());
        }
    };
    Ok(Reply {
        text,
        stopped: matches!(reason, EndToken | CompleteCall),
        token_ids: ids.split_off(start),
        prompt_ids,
        reason,
    })
}

/// Prompt vectors matched by the stock 65816 tokenizer. Run the same
/// examples through the trainer heap and the CLI reference when available.
#[cfg(test)]
pub(crate) fn check_prompt_ids(encode: impl Fn(&str) -> Vec<usize>) {
    for (prompt, expected) in [
        ("", &[1][..]),
        (" hi", &[1, 410, 270, 417]),
        ("a\r\nb\n", &[1, 261, 16, 13, 430, 13]),
        ("café海", &[1, 280, 412, 431, 485, 233, 184, 186]),
        (
            "User: Hi there!\n",
            &[1, 410, 471, 419, 285, 467, 320, 417, 383, 443, 13],
        ),
    ] {
        assert_eq!(encode(prompt), expected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    fn run(tokens: &[usize], max: usize, positions: usize) -> Reply {
        let mut tokens = tokens.iter().copied();
        let vocab = [
            b"".as_slice(),
            b"<s>",
            b"</s>",
            b" hello ",
            b"<0xc3>",
            b"<0xA9>",
            b"\nUs",
            b"er: continuation",
            b" Call: clock()",
            b"<0x0A>",
            b" Call: clock(\n",
            b"<0xOO>",
        ]
        .map(<[u8]>::to_vec);
        let mut consumed = vec![1];
        greedy(
            vec![1],
            &vocab,
            max,
            positions,
            |prefix| {
                assert_eq!(prefix, consumed);
                let id = tokens.next().expect("one token per allowed step");
                consumed.push(id);
                Ok::<_, Infallible>(id)
            },
            |line| line == "Call: clock()",
        )
        .unwrap()
    }

    #[test]
    fn ended_and_next_user_retain_trigger_token() {
        for end in [1, 2] {
            let reply = run(&[3, 4, 5, end], 4, 5);
            assert_eq!(reply.text, "hello é");
            assert!(reply.stopped);
            assert_eq!(reply.reason, StopReason::EndToken);
            assert_eq!(reply.token_ids, [3, 4, 5, end]);
            assert_eq!(reply.prompt_ids, [1]);
        }
        let reply = run(&[3, 6, 7], 8, 8);
        assert_eq!(reply.text, "hello");
        assert!(!reply.stopped);
        assert_eq!(reply.reason, StopReason::NextUser);
        assert_eq!(reply.token_ids, [3, 6, 7]);
    }

    #[test]
    fn completed_calls_and_caps_preserve_stop_precedence() {
        let reply = run(&[8, 9], 2, 3);
        assert_eq!(reply.text, "Call: clock()");
        assert!(reply.stopped);
        assert_eq!(reply.reason, StopReason::CompleteCall);

        let reply = run(&[10], 1, 2);
        assert_eq!(reply.text, "Call: clock(");
        assert!(!reply.stopped);
        assert_eq!(reply.reason, StopReason::MalformedCall);

        let reply = run(&[8], 2, 2);
        assert_eq!(reply.text, "Call: clock()");
        assert!(!reply.stopped);
        assert_eq!(reply.reason, StopReason::PositionLimit);
        assert_eq!(run(&[11], 1, 2).text, "<0xOO>");
        assert_eq!(run(&[11], 1, 2).reason, StopReason::TokenLimit);
        assert_eq!(run(&[], 3, 1).reason, StopReason::PositionLimit);
        assert_eq!(run(&[], 0, 8).reason, StopReason::TokenLimit);
    }
}
