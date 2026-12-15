//! Editable Notice Board summaries and the source-only test vocabulary.
use crate::{ref_model::Tokenizer, sfc};
use std::path::Path;

const ORIGINAL_CONTEXT: &str = "Mira and the kettle\nMira and the lamp\n";
const CONTEXT_PATH: &str = "test/notice/rumor-context.txt";

pub(in crate::projection) fn read(project: &Path) -> Result<[String; 2], String> {
    let path = project.join(CONTEXT_PATH);
    let text = match std::fs::symlink_metadata(&path) {
        Ok(_) => String::from_utf8(sfc::read_capped(&path, 256)?)
            .map_err(|_| format!("{CONTEXT_PATH} is not UTF-8"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ORIGINAL_CONTEXT.to_owned(),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let lines: Vec<_> = text.lines().collect();
    let [kettle, lamp] = lines.as_slice() else {
        return Err(format!(
            "{CONTEXT_PATH} needs two lines, first kettle, then lamp"
        ));
    };
    if [kettle, lamp]
        .iter()
        .any(|line| line.trim().is_empty() || line.chars().any(char::is_control))
    {
        return Err(format!(
            "{CONTEXT_PATH} needs a nonempty printable summary for each posting"
        ));
    }
    Ok([kettle.to_string(), lamp.to_string()])
}

// Offline test vocabulary: printable bytes and prefix merges for the two
// historical prompts and four choices. Preserve the original diagnostic
// IDs so unchanged projects reproduce their earlier fixture cartridges.
pub(super) fn fixture_tokenizer() -> Tokenizer {
    let mut vocab: Vec<_> = (0..512)
        .map(|id| format!("<unused-{id}>").into_bytes())
        .collect();
    let mut scores = vec![0.0; 512];
    for byte in 0..=255u8 {
        vocab[usize::from(byte) + 3] = vec![byte];
    }
    let mut next = 259;
    for (word, id) in [
        (" Mira and the kettle", 31),
        (" Mira and the lamp", 400),
        (" I", 359),
        (" we", 382),
        (" saw", 394),
        (" had", 381),
    ] {
        for end in 2..=word.len() {
            let prefix = &word.as_bytes()[..end];
            if vocab.iter().any(|p| p == prefix) {
                continue;
            }
            let slot = if end == word.len() {
                id
            } else {
                let slot = next;
                next += 1;
                slot
            };
            vocab[slot] = prefix.to_vec();
            scores[slot] = end as f32;
        }
    }
    Tokenizer { vocab, scores }
}

#[cfg(test)]
mod tests {
    use super::super::scene_words::Words;
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn old_project_and_fixture_vocab_reproduce_the_original_ids() {
        let scratch = Scratch::new("old-notice-context").unwrap();
        let context = read(scratch.path()).unwrap();
        assert_eq!(context, ["Mira and the kettle", "Mira and the lamp"]);
        let words = Words::from_labels(
            &fixture_tokenizer(),
            [&context[0], &context[1]],
            ["I", "we", "saw", "had"],
        )
        .unwrap();
        assert_eq!(words.prompts, [vec![1, 31], vec![1, 400]]);
        assert_eq!(words.allowed, [359, 382, 394, 381]);
    }

    #[test]
    fn invalid_or_oversize_existing_file_cannot_revert_to_the_default() {
        let scratch = Scratch::new("bad-notice-context").unwrap();
        let file = scratch.path().join(CONTEXT_PATH);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        for bad in [
            &b"only one\n"[..],
            b"one\ntwo\nthree",
            b"one\n\t",
            b"one\ntwo\0",
            b"\xff\ntwo",
            &[b'a'; 257],
        ] {
            std::fs::write(&file, bad).unwrap();
            assert!(read(scratch.path()).is_err());
        }
        std::fs::write(&file, b"Mira and the kettle\r\nMira at dusk\r\n").unwrap();
        assert_eq!(
            read(scratch.path()).unwrap(),
            ["Mira and the kettle", "Mira at dusk"]
        );
    }

    #[test]
    fn tokenized_inputs_reserve_space_for_the_generated_speaker() {
        let tokenizer = fixture_tokenizer();
        let choices = ["I", "we", "saw", "had"];
        let at_cap = "z".repeat(13);
        let too_long = "z".repeat(14);
        let words = Words::from_labels(&tokenizer, [&at_cap, "Mira at dusk"], choices).unwrap();
        assert_eq!(words.prompts[0].len(), 15);
        assert_ne!(words.prompts[1], vec![1, 400]);
        assert!(Words::from_labels(&tokenizer, ["Mira at dusk", &too_long], choices).is_err());
    }
}
