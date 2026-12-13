//! Shared target labels for trainer score and CPU integer studies.

/// Which tokens of a document are the model's own turn, for `--loss-on
/// replies`: flag i is set when token i (as a target) lies in a `Bot:` or
/// `Call:` line, its label and closing newline included, or is the EOS after
/// one. A document in which no line opens with `User: ` is plain text and
/// keeps every token.
pub fn reply_mask(ids: &[u16], vocab: &[Vec<u8>]) -> Vec<bool> {
    let (text, at) = decoded_target_offsets(ids, vocab);
    let starts_with = |i: usize, s: &[u8]| text.get(i..i + s.len()) == Some(s);
    let line_start = |i: usize| i == 0 || text[i - 1] == b'\n';
    if !(0..text.len()).any(|i| line_start(i) && starts_with(i, b"User: ")) {
        return vec![true; ids.len()];
    }
    // Byte i is in a reply when its line opened with Bot: or Call:.
    let mut reply = vec![false; text.len()];
    let mut on = false;
    for (i, r) in reply.iter_mut().enumerate() {
        if line_start(i) {
            if starts_with(i, b"Bot: ") || starts_with(i, b"Call: ") {
                on = true;
            } else if [&b"User: "[..], b"Result: ", b"System: "]
                .iter()
                .any(|s| starts_with(i, s))
            {
                on = false;
            }
        }
        *r = on;
    }
    let mut mask = vec![false; ids.len()];
    for i in 1..ids.len() {
        mask[i] = if ids[i] == 2 {
            mask[i - 1]
        } else {
            reply.get(at[i]).copied().unwrap_or(false)
        };
    }
    mask
}

pub(crate) fn decoded_target_offsets(ids: &[u16], vocab: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
    // Decoded bytes and the byte offset where each token starts.
    let mut text = Vec::new();
    let mut at = Vec::with_capacity(ids.len());
    for (i, &id) in ids.iter().enumerate() {
        at.push(text.len());
        if id < 3 {
            continue;
        }
        let p = &vocab[id as usize];
        if p.len() == 6 && p.starts_with(b"<0x") && p.ends_with(b">") {
            if let Some(b) = std::str::from_utf8(&p[3..5])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                text.push(b);
            }
            continue;
        }
        let strip = i > 0 && ids[i - 1] == 1 && p.starts_with(b" ");
        text.extend_from_slice(&p[usize::from(strip)..]);
    }
    (text, at)
}
