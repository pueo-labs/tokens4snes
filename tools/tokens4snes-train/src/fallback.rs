//! Account for two reversible text layouts after the existing BPE pass.
//! No new tokenizer, checkpoint, control semantics or model inputs are written.
use crate::{ckpt::sha256_hex, corpus, flag, tok::EXPECTED_SHA256};
use std::{collections::HashSet, fmt::Write, path::Path};

const ESC: u16 = 195;
// Pair 29 low controls with E0..FC. Keep tab, LF and CR direct.
const LOW: [u16; 29] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
    29, 30, 31,
];

#[derive(Clone, Copy, Debug)]
enum Layout {
    Direct,
    Swap,
}

impl Layout {
    // This byte permutation is its own inverse.
    fn permute(self, b: u16) -> u16 {
        match (self, b) {
            (Self::Swap, 224..=252) => LOW[(b - 224) as usize],
            (Self::Swap, 0..=31) => LOW
                .iter()
                .position(|&x| x == b)
                .map_or(b, |i| 224 + i as u16),
            _ => b,
        }
    }
    fn pack(self, id: u16, out: &mut Vec<u16>) -> Result<(), String> {
        match id {
            0..=2 | 259..=511 => out.push(id),
            3..=258 => {
                let b = self.permute(id - 3);
                if b < 192 {
                    out.push(3 + b);
                } else {
                    out.extend([ESC, 131 + (b - 192)]);
                }
            }
            _ => return Err(format!("invalid tok512 id {id}")),
        }
        Ok(())
    }
    fn unpack(self, words: &[u16], out: &mut Vec<u16>) -> Result<(), String> {
        let mut stream = words.iter().copied();
        while let Some(id) = stream.next() {
            match id {
                0..=2 | 259..=511 => out.push(id),
                3..=194 => out.push(3 + self.permute(id - 3)),
                ESC => {
                    let Some(payload @ 131..=194) = stream.next() else {
                        return Err("expected escape payload ID 131 through 194".into());
                    };
                    out.push(3 + self.permute(192 + (payload - 131)));
                }
                _ => return Err(format!("control or invalid id {id} in text")),
            }
        }
        Ok(())
    }
}

#[derive(Default, Debug)]
struct Cost {
    ids: u64,
    expanded_docs: u64,
    lost_fit: u64,
    max_ids: usize,
}

fn study<'a>(docs: impl Iterator<Item = &'a [u16]>, source: &str) -> Result<String, String> {
    let mut uses = [0u64; 256];
    let (mut count, mut original, mut fits) = (0u64, 0u64, 0u64);
    let mut costs = [Cost::default(), Cost::default()];
    let (mut packed, mut restored) = (Vec::new(), Vec::new());
    for doc in docs {
        count += 1;
        original += doc.len() as u64;
        fits += u64::from(doc.len() <= 256);
        for &id in doc {
            if let 3..=258 = id {
                uses[(id - 3) as usize] += 1;
            }
        }
        for (layout, cost) in [Layout::Direct, Layout::Swap].into_iter().zip(&mut costs) {
            packed.clear();
            restored.clear();
            for &id in doc {
                layout.pack(id, &mut packed)?;
            }
            layout.unpack(&packed, &mut restored)?;
            if restored != doc {
                return Err(format!("round trip failed at document {count}"));
            }
            cost.ids += packed.len() as u64;
            cost.expanded_docs += u64::from(packed.len() > doc.len());
            cost.lost_fit += u64::from(doc.len() <= 256 && packed.len() > 256);
            cost.max_ids = cost.max_ids.max(packed.len());
        }
    }
    if count == 0 {
        return Err("empty training split".into());
    }
    let mut out = format!(
        "tok-fallback v1, fixed segmentation, host study only\nsource {source}\ntokenizer {EXPECTED_SHA256}\ndocuments {count}, IDs including BOS/EOS {original}, fitting 256 IDs {fits}\n{} fallback IDs, {} distinct bytes",
        uses.iter().sum::<u64>(),
        uses.iter().filter(|&&n| n != 0).count()
    );
    for (name, cost) in ["direct", "swap"].into_iter().zip(costs) {
        write!(out,"\n{name}: {} IDs (+{}), {} expanded documents, {} newly over 256, max {} IDs, exact text ID round trip",
            cost.ids,cost.ids-original,cost.expanded_docs,cost.lost_fit,cost.max_ids).unwrap();
    }
    out.push_str("\nid\tbyte_hex\tcount");
    for (i, n) in uses.iter().enumerate() {
        write!(out, "\n{}\t{i:02X}\t{n}", i + 3).unwrap();
    }
    Ok(out)
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let mut seen = HashSet::new();
    let mut it = args.iter().skip(1);
    while let Some(key) = it.next() {
        if !matches!(key.as_str(), "--corpus" | "--text" | "--tokenizer")
            || !seen.insert(key.as_str())
            || it
                .next()
                .is_none_or(|s| s.starts_with("--") || s.is_empty())
        {
            return Err(format!("unknown, duplicate or incomplete option {key}"));
        }
    }
    match (flag(args, "--corpus"), flag(args, "--text")) {
        (Some(dir), None) if !seen.contains("--tokenizer") => {
            let dir = Path::new(&dir);
            let meta = std::fs::read(dir.join("manifest.tsv"))
                .map_err(|e| format!("read manifest.tsv: {e}"))?;
            let split = corpus::Split::read_with_manifest(dir, "train", &meta)?;
            let source = format!("train manifest {}", sha256_hex(&meta));
            study((0..split.starts.len()).map(|i| split.doc(i)), &source)
        }
        (None, Some(text)) => {
            let tok = corpus::tokenizer(args)?;
            let ids = tok.encode(&text, true, true);
            let source = format!("text {}", sha256_hex(text.as_bytes()));
            study(std::iter::once(ids.as_slice()), &source)
        }
        _ => Err("tok-fallback --corpus DIR or --text TEXT [--tokenizer FILE]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_singleton_has_one_unambiguous_codeword() {
        for layout in [Layout::Direct, Layout::Swap] {
            let mut singles = HashSet::new();
            let mut tails = HashSet::new();
            let mut buf = Vec::new();
            let mut restored = Vec::new();
            for id in 0..512 {
                let mut words = Vec::new();
                layout.pack(id, &mut words).unwrap();
                assert!(words.iter().all(|n| !(196..=258).contains(n)));
                match words.as_slice() {
                    [one] => assert!(*one != ESC && singles.insert(*one)),
                    [ESC, p] => assert!((131..=194).contains(p) && tails.insert(*p)),
                    _ => panic!("invalid codeword"),
                }
                if !(3..=258).contains(&id) {
                    assert_eq!(words, [id]);
                }
                buf.extend(words);
            }
            assert_eq!((singles.len(), tails.len()), (448, 64));
            layout.unpack(&buf, &mut restored).unwrap();
            assert!(restored.into_iter().eq(0..512));
            assert!(layout.pack(512, &mut Vec::new()).is_err());
            for bad in [
                &[ESC][..],
                &[ESC, 130],
                &[ESC, ESC],
                &[ESC, 196],
                &[196],
                &[258],
                &[512],
            ] {
                assert!(layout.unpack(bad, &mut Vec::new()).is_err());
            }
        }
    }

    #[test]
    fn swap_rescues_a_three_byte_character_and_charges_rare_controls() {
        let mut doc = vec![1];
        doc.extend([300; 251]);
        doc.extend([3 + 0xe3, 3 + 0x81, 3 + 0x82, 2]);
        let other = [1, 3, 12, 13, 16, 3 + 0xc2, 2];
        let result = study([doc.as_slice(), &other].into_iter(), "case").unwrap();
        assert!(result.contains("documents 2, IDs including BOS/EOS 263, fitting 256 IDs 2"));
        assert!(result.contains("8 fallback IDs, 8 distinct bytes"));
        assert!(result.contains("direct: 265 IDs (+2), 2 expanded documents, 1 newly over 256"));
        assert!(result.contains("swap: 265 IDs (+2), 1 expanded documents, 0 newly over 256"));
        assert!(result.contains("\n13\t0A\t1\n"));
        assert!(result.ends_with("258\tFF\t0"));
        assert!(study(std::iter::empty(), "empty").is_err());
    }

    #[test]
    fn reads_only_verified_training_bytes() {
        let dir = std::env::temp_dir().join(format!("t4s-fallback-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let args = vec![
            "tok-fallback".into(),
            "--corpus".into(),
            dir.display().to_string(),
        ];
        assert!(run(&args).is_err());
        let tokens = [1u16, 13, 2]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut idx = [0; 12];
        idx[8] = 1;
        let empty = sha256_hex(&[]);
        let meta = format!(
            "split\ttok_sha256\tidx_sha256\ttokens\tdocs\ntrain\t{}\t{}\t3\t1\n\
             dev\t{empty}\t{empty}\t0\t0\ntest\t{empty}\t{empty}\t0\t0\n\ntokenizer\t{EXPECTED_SHA256}\n",
            sha256_hex(&tokens),
            sha256_hex(&idx)
        );
        std::fs::write(dir.join("manifest.tsv"), meta).unwrap();
        std::fs::write(dir.join("train.tok"), tokens).unwrap();
        std::fs::write(dir.join("train.idx"), idx).unwrap();
        assert!(run(&args).unwrap().contains("\n13\t0A\t1\n"));
        idx[8] = 2;
        std::fs::write(dir.join("train.idx"), idx).unwrap();
        assert!(run(&args).unwrap_err().contains("SHA-256"));
        for file in ["train.tok", "train.idx", "manifest.tsv"] {
            std::fs::remove_file(dir.join(file)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn pinned_text_optional_and_options_checked() {
        for opts in [
            "",
            "--test x",
            "--corpus x --tokenizer b",
            "--corpus x --text y",
            "--text x --text x",
            "--corpus",
            "--text --tokenizer x",
        ] {
            assert!(
                run(&format!("tok-fallback {opts}")
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>())
                .is_err()
            );
        }
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/tok512.bin");
        if file.exists() {
            let out = run(&[
                "tok-fallback".into(),
                "--text".into(),
                "海".into(),
                "--tokenizer".into(),
                file.display().to_string(),
            ])
            .unwrap();
            assert!(out.contains("direct: 7 IDs (+1)"));
            assert!(out.contains("swap: 6 IDs (+0)"));
        }
    }
}
