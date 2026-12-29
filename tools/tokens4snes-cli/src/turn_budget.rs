//! Work through the last sampled ID, including optional tool round trips.
//! Never turn a MAC count into a time. Only the stock path has bus anchors.
use crate::convert;
use crate::ref_model::{MAX_POS, Tokenizer};
use crate::sfc::{EXPECTED_TOK_SHA256, read_capped, sha256_hex};
use std::{collections::HashSet, fmt::Write, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Shape {
    Stock,
    S1,
    S2,
}

impl Shape {
    // Tied tok512 checkpoints. Return width, FFN width, layer count, KV width.
    fn geometry(self) -> (u64, u64, u64, u64) {
        match self {
            Self::Stock => (
                convert::DIM as u64,
                convert::HIDDEN as u64,
                convert::N_LAYERS as u64,
                (convert::DIM / convert::N_HEADS * convert::N_KV_HEADS) as u64,
            ),
            Self::S1 => (128, 344, 6, 32),
            Self::S2 => (256, 688, 5, 32),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    shape: Shape,
    prompt: usize,
    cached: usize,
    call: usize,
    result: usize,
    reply: usize,
}

impl Turn {
    fn parse(repo: &Path, args: &[String]) -> Result<Self, String> {
        let mut opts = HashSet::new();
        let mut it = args.iter().skip(1);
        while let Some(key) = it.next() {
            if !opts.insert(key.as_str()) {
                return Err(format!("duplicate {key}"));
            }
            match key.as_str() {
                "--json" => continue,
                "--repo-root" | "--prompt" | "--prompt-ids" | "--tokenizer" | "--cached-ids"
                | "--reply-ids" | "--call-ids" | "--result-ids" | "--shape" => {
                    it.next()
                        .filter(|v| !v.starts_with("--"))
                        .ok_or_else(|| format!("{key} requires a value"))?;
                }
                _ => return Err(format!("unknown turn-budget option {key}")),
            }
        }
        let shape = match crate::flag_value(args, "--shape").as_deref() {
            Some("stock") | None => Shape::Stock,
            Some("s1") => Shape::S1,
            Some("s2") => Shape::S2,
            _ => return Err("--shape expects stock, s1 or s2".into()),
        };
        let count = |key: &str| -> Result<usize, String> {
            crate::flag_value(args, key)
                .unwrap_or_else(|| "0".into())
                .parse()
                .ok()
                .filter(|&n| n <= MAX_POS)
                .ok_or_else(|| format!("{key} must be an ID count in 0..={MAX_POS}"))
        };
        if opts.contains("--prompt") == opts.contains("--prompt-ids") {
            return Err("use exactly one of --prompt and --prompt-ids".into());
        }
        let prompt = if let Some(text) = crate::flag_value(args, "--prompt") {
            if text.len() > 16 * 1024 {
                return Err("--prompt exceeds 16 KiB".into());
            }
            let path = crate::flag_path(args, "--tokenizer")
                .unwrap_or_else(|| repo.join("models/tok512.bin"));
            let raw = read_capped(&path, convert::TOK_READ_CAP)?;
            if sha256_hex(&raw) != EXPECTED_TOK_SHA256 {
                return Err("expected pinned tok512 tokenizer".into());
            }
            Tokenizer::from_bytes(&raw)?
                .encode(&text, true, false)
                .len()
        } else {
            if opts.contains("--tokenizer") {
                return Err("--tokenizer requires --prompt".into());
            }
            count("--prompt-ids")?
        };
        let cached = count("--cached-ids")?;
        let call = count("--call-ids")?;
        let result = count("--result-ids")?;
        let reply = count("--reply-ids")?;
        if cached >= prompt {
            return Err("leave at least one prompt ID uncached to compute the next logits".into());
        }
        if !opts.contains("--reply-ids") || reply + call == 0 {
            return Err("supply --reply-ids (zero only for a call ending in a template)".into());
        }
        if result > 0 && (call == 0 || reply == 0) {
            return Err("--result-ids requires both a generated call and a generated reply".into());
        }
        if prompt + call + result + reply > MAX_POS {
            return Err(format!(
                "turn exceeds {MAX_POS} IDs including the last decision"
            ));
        }
        Ok(Self {
            shape,
            prompt,
            cached,
            call,
            result,
            reply,
        })
    }

    fn work(self) -> Work {
        let (d, h, layers, kv) = self.shape.geometry();
        let body = layers * (2 * d * d + 2 * d * kv + 3 * d * h);
        let head = convert::VOCAB as u64 * d;
        let mut w = Work {
            params: body + head + (2 * layers + 1) * d,
            bytes_per_pos: layers * (2 * kv + 4),
            ..Work::default()
        };
        let call_end = self.prompt + self.call;
        let answer = call_end + self.result;
        let end = answer + self.reply;
        // The final sampled ID needs no subsequent forward. When the
        // template displays the result, the last call ID triggers the tool.
        let first_visible = if self.reply == 0 { end - 1 } else { answer };
        for next in self.cached + 1..end {
            let pos = next - 1;
            let sample = (self.prompt..call_end).contains(&next) || next >= answer;
            w.forwards += 1;
            w.heads += u64::from(sample);
            w.body += body;
            w.attention += 2 * layers * d * next as u64;
            w.classifier += head * u64::from(sample);
            if self.shape == Shape::Stock {
                let (block, classifier) = stock_clocks(pos);
                w.clocks += block + classifier * u64::from(sample);
                w.unskipped += block + classifier;
            }
            if next == first_visible {
                w.first_macs = w.macs();
                w.first_clocks = w.clocks;
            }
        }
        w
    }
}

#[derive(Default, Debug)]
struct Work {
    params: u64,
    bytes_per_pos: u64,
    forwards: u64,
    heads: u64,
    body: u64,
    attention: u64,
    classifier: u64,
    first_macs: u64,
    first_clocks: u64,
    clocks: u64,
    unskipped: u64,
}

impl Work {
    fn macs(&self) -> u64 {
        self.body + self.attention + self.classifier
    }
}

// docs/math.md, "Packed attention reads across both stock WRAM banks".
// Linear interpolation of layers and classifier separately, both cutoffs.
// Use position 1 as a proxy for BOS. No extrapolation to other shapes.
fn stock_clocks(pos: usize) -> (u64, u64) {
    let p = pos.max(1) as u64;
    let between = |one, fifty, last| {
        let (lo, hi, x, span): (u64, u64, u64, u64) = if p <= 50 {
            (one, fifty, p - 1, 49)
        } else {
            (fifty, last, p - 50, 205)
        };
        lo + ((hi - lo) * x + span / 2) / span
    };
    (
        between(141_222_026, 286_863_364, 582_012_378),
        between(13_634_572, 13_651_502, 13_962_744),
    )
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let turn = Turn::parse(repo, args)?;
    let w = turn.work();
    let positions = turn.cached as u64 + w.forwards;
    let mut out = format!(
        "Turn budget, {:?}, {} tied parameters, tok512, full attention\n\
         IDs including BOS: prompt {} ({} already cached), call {}, forced result {}, generated reply {}\n\
         Through last decision: forward passes {}, classifiers {}, {} cached positions x {} B = {} B\n\
         Dense MACs: body {}, attention {}, classifier {}, total {}\n\
         Through first reply ID or template trigger: {} MACs",
        turn.shape,
        w.params,
        turn.prompt,
        turn.cached,
        turn.call,
        turn.result,
        turn.reply,
        w.forwards,
        w.heads,
        positions,
        w.bytes_per_pos,
        positions * w.bytes_per_pos,
        w.body,
        w.attention,
        w.classifier,
        w.macs(),
        w.first_macs
    );
    if turn.shape == Shape::Stock {
        let seconds = |clocks: u64| clocks as f64 / 21_477_273.0;
        write!(
            out,
            "\nStock FastROM bus estimate, no turn parity. T1/T2 matched only at the source anchors.\n\
             Interpolated, position 1 proxy for BOS, skipping unused classifiers: first {:.3} s, total {:.3} s ({} clocks)\n\
             Full classifiers on the same forwards: {:.3} s ({} clocks)",
            seconds(w.first_clocks), seconds(w.clocks), w.clocks, seconds(w.unskipped), w.unskipped
        ).unwrap();
    } else {
        out.push_str("\nNo native timing or parity for this shape.");
    }
    out.push_str("\nExcludes cache restore, tool execution, input, display, audio and any final state commit.");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(options: &str) -> Vec<String> {
        format!("turn-budget {options}")
            .split_whitespace()
            .map(String::from)
            .collect()
    }

    fn parse(options: &str) -> Turn {
        Turn::parse(Path::new("."), &args(options)).unwrap()
    }

    #[test]
    fn stock_positions_and_bus_anchors() {
        for (p, macs, clocks) in [
            (0, 259_968, 154_856_598),
            (1, 260_608, 154_856_598),
            (50, 291_968, 300_514_866),
        ] {
            let w = parse(&format!(
                "--prompt-ids {} --cached-ids {p} --reply-ids 1",
                p + 1
            ))
            .work();
            assert_eq!((w.forwards, w.heads, w.bytes_per_pos), (1, 1, 340));
            assert_eq!((w.macs(), w.first_macs), (macs, macs));
            assert_eq!(
                (w.clocks, w.first_clocks, w.unskipped),
                (clocks, clocks, clocks)
            );
        }
        assert_eq!(stock_clocks(255), (582_012_378, 13_962_744));
        assert_eq!(stock_clocks(153), (435_157_747, 13_807_882));
    }

    #[test]
    fn full_prompt_uses_current_key_and_only_one_head() {
        let w = parse("--prompt-ids 40 --reply-ids 1").work();
        assert_eq!((w.forwards, w.heads), (40, 1));
        assert_eq!(w.body, 40 * 226_560);
        assert_eq!(w.attention, 640 * 820);
        assert_eq!(w.classifier, crate::prefill::CLASSIFIER_MACS);
        assert_eq!(w.macs(), 9_619_968);
        assert!(w.unskipped > w.clocks);
        let r = run(
            Path::new("."),
            &args("--shape stock --prompt-ids 40 --reply-ids 1 --json"),
        )
        .unwrap();
        assert!(
            r.contains("no turn parity") && r.contains("40 cached positions x 340 B = 13600 B")
        );
    }

    #[test]
    fn tool_result_uses_body_and_gets_no_extra_logits() {
        let turn =
            parse("--prompt-ids 40 --cached-ids 11 --call-ids 4 --result-ids 12 --reply-ids 30");
        let w = turn.work();
        assert_eq!((w.forwards, w.heads), (74, 34));
        assert_eq!(w.attention, 640 * (85 * 86 - 11 * 12) / 2);
        // From position 11 through 55, the first reply costs four call
        // decisions plus one answer decision.
        assert_eq!(
            w.first_macs,
            45 * 226_560 + 640 * (56 * 57 - 11 * 12) / 2 + 5 * 32_768
        );
        let short = Turn { reply: 1, ..turn }.work();
        assert_eq!(w.first_clocks, short.clocks);
        let direct = parse("--prompt-ids 40 --call-ids 4 --reply-ids 0").work();
        assert_eq!((direct.forwards, direct.heads), (43, 4));
        assert_eq!(direct.first_macs, direct.macs());
        assert_eq!(direct.first_clocks, direct.clocks);
        assert_eq!(
            direct.clocks,
            parse("--prompt-ids 40 --reply-ids 4").work().clocks
        );
    }

    #[test]
    fn grouped_queries_and_shared_storage_are_counted_separately() {
        let stock = parse("--prompt-ids 255 --reply-ids 1");
        for (shape, params, kv, attention) in [
            (Shape::Stock, 260_032, 340, 640),
            (Shape::S1, 1_105_536, 408, 1536),
            (Shape::S2, 3_513_088, 340, 2560),
        ] {
            let w = Turn { shape, ..stock }.work();
            assert_eq!((w.params, w.bytes_per_pos), (params, kv));
            assert_eq!(w.attention, attention * 255 * 256 / 2);
        }
        for shape in ["s1", "s2"] {
            let report = run(
                Path::new("."),
                &args(&format!("--shape {shape} --prompt-ids 2 --reply-ids 2")),
            )
            .unwrap();
            assert!(report.contains("No native timing"));
            assert!(!report.contains("clocks"));
        }
    }

    #[test]
    fn invalid_or_ambiguous_id_budgets_fail() {
        for s in [
            "--prompt-ids 40",
            "--prompt-ids 0 --reply-ids 1",
            "--prompt-ids 10 --cached-ids 10 --reply-ids 1",
            "--prompt-ids 1 --reply-ids 0",
            "--prompt-ids 1 --result-ids 2 --reply-ids 1",
            "--prompt-ids 1 --result-ids 2 --call-ids 1 --reply-ids 0",
            "--prompt-ids 254 --reply-ids 1 --result-ids 1 --call-ids 1",
            "--prompt-ids 257 --reply-ids 1",
            "--prompt-ids 1 --reply-ids -1",
            "--prompt-ids 2 --prompt-ids 3 --reply-ids 1",
            "--prompt-ids 2 --reply-ids --call-ids 1",
            "--prompt-ids 1 --reply-ids 1 --shape unknown",
            "--prompt-ids 1 --reply-ids 1 --tokenizer ignored",
            "--prompt-ids 2 --prompt Hi --reply-ids 1",
            "--reply-ids 1",
            "--garbage",
        ] {
            assert!(Turn::parse(Path::new("."), &args(s)).is_err(), "{s}");
        }
        let tmp = crate::scratch::Scratch::new("turn-budget").unwrap();
        std::fs::create_dir(tmp.path().join("models")).unwrap();
        std::fs::write(tmp.path().join("models/tok512.bin"), b"bad").unwrap();
        assert!(
            Turn::parse(tmp.path(), &args("--prompt test --reply-ids 2"))
                .unwrap_err()
                .contains("pinned")
        );
        assert!(
            Turn::parse(
                tmp.path(),
                &args(&format!("--prompt {} --reply-ids 2", "x".repeat(16385)))
            )
            .unwrap_err()
            .contains("16 KiB")
        );
    }

    #[test]
    fn text_reproduces_explicit_prompt_count_when_pinned_tokenizer_present() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = repo.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&file]) {
            return;
        }
        let n = Tokenizer::load(&file)
            .unwrap()
            .encode("Hello", true, false)
            .len();
        let by_text = run(&repo, &args("--prompt Hello --reply-ids 5")).unwrap();
        assert_eq!(
            by_text,
            run(&repo, &args(&format!("--prompt-ids {n} --reply-ids 5"))).unwrap()
        );
    }
}
