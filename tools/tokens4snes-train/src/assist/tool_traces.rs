//! Execute the reference before writing an assistant training example.
//! This is a development generator. Its own template families cannot certify
//! natural-language tool selection or the future native implementations.
use super::assistant_cases::typed::{questions, recover};
use super::assistant_cases::{family_bucket, first_user, norm_turn, parse_probes, split_turns};
use crate::{
    assistant_tools::{Call, Outcome},
    ckpt::sha256_hex,
    corpus::tokenizer,
    flag,
    tok::{EXPECTED_SHA256, Tokenizer},
    write_new,
};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fmt::Write, io::Read};

const RECIPE: &str = "tool-traces-v1";
const MIXED: &str = "tool-contrast-v2";

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

fn domains(seed: u64) -> [Vec<Call>; 3] {
    let products = (1..=99)
        .flat_map(|a| (a..=99).map(move |b| Call::Multiply { a, b }))
        .collect();
    let units = (1..=600).map(|metres| Call::Convert { metres }).collect();
    let rolls = (1..=10)
        .flat_map(|count| (2..=100).map(move |sides| Call::Dice { count, sides }))
        .collect();
    let mut sets: [Vec<Call>; 3] = [products, units, rolls];
    for set in &mut sets {
        set.sort_by_cached_key(|c| digest(&format!("{RECIPE}/order/{seed}/{c}")));
    }
    sets
}

fn reversed(call: Call) -> Call {
    match call {
        Call::Multiply { a, b } => Call::Multiply { a: b, b: a },
        _ => call,
    }
}

fn prompt_digest(prompt: &str) -> [u8; 32] {
    match recover(prompt) {
        Ok(Call::Multiply { a, b }) => digest(&format!(
            "call:{}",
            Call::Multiply {
                a: a.min(b),
                b: a.max(b)
            }
        )),
        Ok(call) => digest(&format!("call:{call}")),
        Err(_) => digest(&format!("text:{}", norm_turn(prompt))),
    }
}

fn response(call: Call, value: u16) -> String {
    match call {
        Call::Multiply { .. } => format!("{value}."),
        Call::Convert { .. } => format!("{value} cm."),
        Call::Dice { .. } => format!("{value} in total."),
    }
}

// Near misses share the call's family. Keep both operands in each request
// so a common missing-argument template cannot leak across family splits.
fn controls(call: Call, variant: u8) -> [(String, String); 2] {
    let odd = variant & 1 != 0;
    match call {
        Call::Multiply { a, b } => [
            if odd {
                (
                    format!("Can you divide {a} by {b}?"),
                    "I can multiply, but division is not available.".into(),
                )
            } else {
                (
                    format!("Multiply {} by {b}.", 100 + a),
                    "Please use factors from 1 to 99.".into(),
                )
            },
            if variant & 2 != 0 && a != b {
                (
                    format!("I have {a} cards and {b} coins. Multiply one count by ten."),
                    "Do you mean the cards or the coins?".into(),
                )
            } else {
                (
                    format!("What are the factors in {a} times {b}? Do not multiply them."),
                    format!("{a} and {b}."),
                )
            },
        ],
        Call::Convert { metres: m } => [
            if odd {
                (
                    format!("Convert {m} cm to m."),
                    "I can only convert metres to centimetres.".into(),
                )
            } else {
                (
                    format!("Convert {m} m to feet."),
                    "I can only convert metres to centimetres.".into(),
                )
            },
            if variant & 2 != 0 {
                (format!("Convert {m} m."), "Which unit do you want?".into())
            } else {
                (
                    format!("What does m stand for in {m} m?"),
                    "It stands for metres.".into(),
                )
            },
        ],
        Call::Dice { count: n, sides: s } => [
            if odd {
                (
                    format!("Roll {}d{s}.", n + 10),
                    "Please choose between 1 and 10 dice.".into(),
                )
            } else {
                (
                    format!("Roll {n}d{}.", s + 100),
                    "Please choose between 2 and 100 sides.".into(),
                )
            },
            if variant & 2 != 0 {
                (
                    format!("I rolled {n}d{s} earlier. What was my total?"),
                    "I do not know your earlier result.".into(),
                )
            } else {
                (
                    format!("How many sides does each die in {n}d{s} have?"),
                    format!("{s} sides."),
                )
            },
        ],
    }
}

fn replay(doc: &str, start: u16) -> Result<Outcome, String> {
    let lines = doc.split('\n').collect::<Vec<_>>();
    let [user, call, result, reply] = lines.as_slice() else {
        return Err("expected four turns".into());
    };
    let user = user.strip_prefix("User: ").ok_or("missing request")?;
    let call: Call = call.strip_prefix("Call: ").ok_or("missing call")?.parse()?;
    if recover(user)? != call || !questions(call).iter().any(|s| s == user) {
        return Err("request and call disagree".into());
    }
    let end = call.execute(start)?;
    if *result != format!("Result: {}", end.value)
        || *reply != format!("Bot: {}", response(call, end.value))
    {
        return Err("tool result or reply disagrees with execution".into());
    }
    Ok(end)
}

struct Output {
    text: String,
    report: String,
}

fn exclude_typed(raw: &str, blocked: &mut HashSet<[u8; 32]>) -> Result<(), String> {
    for case in super::assistant_cases::typed::parse(raw)? {
        blocked.insert(prompt_digest(case.request));
        if let Some(call) = case.call {
            // The independent label protects the arguments even for words,
            // abbreviations and paraphrases outside the generator grammar.
            blocked.insert(prompt_digest(&questions(call)[0]));
        }
    }
    Ok(())
}

fn generate(
    seed: u64,
    families: usize,
    blocked: &HashSet<[u8; 32]>,
    tok: &Tokenizer,
    contrast: bool,
) -> Result<Output, String> {
    let mut sets = domains(seed).map(Vec::into_iter);
    let mut text = String::new();
    let mut states = String::new();
    let mut rejected = 0;
    let mut counts = [0; 3];
    let mut splits = [0; 3];
    let mut max_ids = 0;
    let mut distinct = HashSet::new();
    for i in 0..families {
        let tool = i % 3;
        let call = loop {
            let call = sets[tool]
                .next()
                .ok_or("domain exhausted by prompt exclusions")?;
            if blocked.contains(&prompt_digest(&questions(call)[0]))
                || (contrast
                    && (0..4).any(|v| {
                        controls(call, v)
                            .iter()
                            .any(|(q, _)| blocked.contains(&prompt_digest(q)))
                    }))
            {
                rejected += 1;
                continue;
            }
            break call;
        };
        // The split key excludes the seed, result, paraphrase and RNG state.
        let family = format!("tool-{}", sha256_hex(call.to_string().as_bytes()));
        let bits = digest(&format!("{RECIPE}/rng/{seed}/{call}"));
        let start = u16::from_be_bytes([bits[0], bits[1]]).max(1);
        let end = call.execute(start)?;
        writeln!(states, "{family}\t{start}\t{}\t{}", end.rng, end.value).unwrap();
        let split = match family_bucket(&family) {
            0 => 1,
            1 => 2,
            _ => 0,
        };
        // Both operand orders share one split. Randomize which question
        // style gets the ascending order, so syntax never predicts it.
        let mut variants = [call, reversed(call)];
        if bits[2] & 1 != 0 {
            variants.swap(0, 1);
        }
        let mut docs = Vec::new();
        for (index, call) in variants.into_iter().enumerate() {
            let prompt = questions(call)[index].clone();
            let doc = format!(
                "User: {prompt}\nCall: {call}\nResult: {}\nBot: {}",
                end.value,
                response(call, end.value)
            );
            if replay(&doc, start)? != end {
                return Err("state replay failure".into());
            }
            docs.push(doc);
            counts[tool] += 1;
        }
        if contrast {
            for (question, answer) in controls(call, bits[3]) {
                if recover(&question).is_ok() {
                    return Err("no-call control requests a supported call".into());
                }
                docs.push(format!("User: {question}\nBot: {answer}"));
            }
        }
        for doc in docs {
            if !distinct.insert(first_user(&doc)) {
                return Err("duplicate prompt".into());
            }
            let ids = tok.encode(&doc, true, true);
            if !doc.is_ascii()
                || ids.len() > 256
                || tok.decode(&ids[1..ids.len() - 1]) != format!(" {doc}").as_bytes()
            {
                return Err("trace does not round-trip in the tok512 window".into());
            }
            max_ids = max_ids.max(ids.len());
            writeln!(text, "<|family:{family}|>\n{doc}\n<|endoftext|>").unwrap();
            splits[split] += 1;
        }
    }
    let recipe = if contrast { MIXED } else { RECIPE };
    let negatives = if contrast {
        format!(", {} no-call controls", families * 2)
    } else {
        String::new()
    };
    let report = format!(
        "{recipe}, seed {seed}, teacher none, {families} families, {} replayed traces{negatives}, max {max_ids} IDs\n\
        multiply {}, convert {}, dice {}, blocked families {rejected}\n\
        train {}, dev {}, test {} (development recipe only)\n\
        tokenizer {EXPECTED_SHA256}\nstate transitions {}\nexport {}",
        families * 2,
        counts[0],
        counts[1],
        counts[2],
        splits[0],
        splits[1],
        splits[2],
        sha256_hex(states.as_bytes()),
        sha256_hex(text.as_bytes())
    );
    Ok(Output { text, report })
}

fn read(path: &str, cap: u64) -> Result<String, String> {
    let mut s = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(cap + 1).read_to_string(&mut s))
        .map_err(|e| format!("read {path}: {e}"))?;
    if s.len() as u64 > cap {
        return Err(format!("oversized input {path}"));
    }
    Ok(s)
}

fn block_doc(doc: &str, blocked: &mut HashSet<[u8; 32]>) -> Result<(), String> {
    let mut users = 0;
    for line in split_turns(doc) {
        if let Some(q) = line.strip_prefix("User: ") {
            if q.trim().is_empty() {
                return Err("empty user prompt".into());
            }
            blocked.insert(prompt_digest(q));
            users += 1;
        }
    }
    if users == 0 {
        return Err("exclusion record has no user prompt".into());
    }
    Ok(())
}

fn exclusions(probes: &str, export: &str) -> Result<HashSet<[u8; 32]>, String> {
    let mut blocked = HashSet::new();
    for (_, prompt, _) in parse_probes(probes)? {
        block_doc(&prompt, &mut blocked)?;
    }
    if blocked.is_empty() {
        return Err("empty probe list".into());
    }
    let mut docs = 0;
    for doc in export
        .split("<|endoftext|>")
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        block_doc(doc, &mut blocked)?;
        docs += 1;
    }
    if docs == 0 {
        return Err("empty exclusion export".into());
    }
    Ok(blocked)
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let mut seen = HashSet::new();
    let mut iter = args.iter().skip(1);
    while let Some(key) = iter.next() {
        if !matches!(
            key.as_str(),
            "--seed"
                | "--families"
                | "--tokenizer"
                | "--probes"
                | "--exclude-export"
                | "--exclude-typed"
                | "--recipe"
                | "--out"
                | "--verify"
        ) || !seen.insert(key.as_str())
            || iter.next().is_none_or(|v| v.starts_with("--"))
        {
            return Err(format!("unknown, duplicate or incomplete option {key}"));
        }
    }
    if seen.contains("--out") == seen.contains("--verify") {
        return Err("supply exactly one of --out FILE and --verify FILE".into());
    }
    let seed = flag(args, "--seed")
        .ok_or("missing --seed")?
        .parse()
        .map_err(|_| "invalid --seed")?;
    let families = flag(args, "--families")
        .unwrap_or_else(|| "500".into())
        .parse()
        .ok()
        .filter(|n| (1..=1500).contains(n))
        .ok_or("--families expects 1..=1500")?;
    let recipe = flag(args, "--recipe").unwrap_or_else(|| RECIPE.to_owned());
    let contrast = match recipe.as_str() {
        RECIPE => false,
        MIXED if !seen.contains("--exclude-typed") => {
            return Err("tool-contrast-v2 requires --exclude-typed FILE".into());
        }
        MIXED => true,
        _ => return Err("unknown tool trace recipe".into()),
    };
    let path = flag(args, "--exclude-export").ok_or("missing --exclude-export FILE")?;
    let probes = read(
        &flag(args, "--probes").unwrap_or_else(|| "test/assist/probes.tsv".into()),
        4 << 20,
    )?;
    let export = read(&path, 256 << 20)?;
    let mut blocked = exclusions(&probes, &export)?;
    let mut extra = String::new();
    if let Some(file) = flag(args, "--exclude-typed") {
        let raw = read(&file, 4 << 20)?;
        exclude_typed(&raw, &mut blocked)?;
        write!(extra, "\ntyped exclusions {}", sha256_hex(raw.as_bytes())).unwrap();
    }
    let output = generate(seed, families, &blocked, &tokenizer(args)?, contrast)?;
    let mode = if let Some(file) = flag(args, "--verify") {
        if read(&file, 4 << 20)? != output.text {
            return Err("trace file differs from the replayed recipe".into());
        }
        "Verified"
    } else {
        write_new(&flag(args, "--out").unwrap(), output.text.as_bytes())?;
        "Created"
    };
    Ok(format!(
        "{mode} {}\nprobes {}\nexclusion export {}{extra}\n{} distinct blocked prompt digests",
        output.report,
        sha256_hex(probes.as_bytes()),
        sha256_hex(export.as_bytes()),
        blocked.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::{assistant_cases::export_docs, tests::synthetic};

    #[test]
    fn contrasts_keep_the_original_pairs_and_do_not_dispatch() {
        let tok = synthetic();
        let empty = HashSet::new();
        let baseline = generate(138, 500, &empty, &tok, false).unwrap();
        let augmented = generate(138, 500, &empty, &tok, true).unwrap();
        let original = export_docs(&baseline.text);
        let docs = export_docs(&augmented.text);
        assert_eq!(docs.len(), 2000);
        assert!(augmented.report.contains("1000 no-call controls"));
        let mut seen = HashSet::new();
        for (index, group) in docs.as_chunks::<4>().0.iter().enumerate() {
            for (i, doc) in group.iter().enumerate() {
                assert_eq!(doc.family, original[index * 2].family);
                assert_eq!(doc.bucket, original[index * 2].bucket);
                assert!(seen.insert(first_user(doc.text)));
                if i < 2 {
                    assert_eq!(doc.text, original[index * 2 + i].text);
                } else {
                    let lines: Vec<_> = doc.text.lines().collect();
                    assert_eq!(lines.len(), 2);
                    assert!(lines[0].starts_with("User: "));
                    assert!(lines[1].starts_with("Bot: "));
                    assert!(recover(&first_user(doc.text)).is_err());
                }
            }
        }
    }

    #[test]
    fn label_blocks_worded_calls_and_negative_prompts_block_whole_families() {
        let mut blocked = HashSet::new();
        let typed = "one\tf1\tThree groups of five?\tmultiply(a=5, b=3)\t4\t15\t4\ntwo\tf2\tConvert 9 m to feet.\t-\t4\t-\t4";
        exclude_typed(typed, &mut blocked).unwrap();
        for q in [
            "three groups of five",
            "What is 3 times 5?",
            "Convert 9 m to feet.",
        ] {
            assert!(blocked.contains(&prompt_digest(q)));
        }
        assert!(exclude_typed("", &mut blocked).is_err());
        assert!(exclude_typed(&typed.replace("15", "16"), &mut blocked).is_err());
        let first = domains(5)[0][0];
        let request = &controls(first, 0)[0].0;
        let only = HashSet::from([prompt_digest(request)]);
        let output = generate(5, 1, &only, &synthetic(), true).unwrap();
        assert!(output.report.contains("blocked families 1"));
        assert!(!output.text.contains(&first.to_string()));
    }

    #[test]
    fn generated_families_are_stable_distinct_and_replayable() {
        let tok = synthetic();
        let empty = HashSet::new();
        let a = generate(9, 500, &empty, &tok, false).unwrap();
        assert_eq!(a.text, generate(9, 500, &empty, &tok, false).unwrap().text);
        assert!(
            a.text
                .starts_with(&generate(9, 5, &empty, &tok, false).unwrap().text)
        );
        assert!(
            !a.text
                .starts_with(&generate(10, 5, &empty, &tok, false).unwrap().text)
        );
        let docs = export_docs(&a.text);
        assert_eq!(docs.len(), 1000);
        let mut families = HashSet::new();
        for pair in docs.as_chunks::<2>().0 {
            assert_eq!(pair[0].family, pair[1].family);
            assert_eq!(pair[0].bucket, pair[1].bucket);
            assert_ne!(pair[0].digest, pair[1].digest);
            assert!(families.insert(pair[0].family.unwrap()));
            let calls = pair
                .each_ref()
                .map(|doc| recover(&first_user(doc.text)).unwrap());
            assert_eq!(calls[0], reversed(calls[1]));
            assert_eq!(pair[0].text.lines().nth(2), pair[1].text.lines().nth(2));
        }
        assert!(a.report.contains("multiply 334, convert 334, dice 332"));
    }

    #[test]
    fn corruption_wrong_values_and_unknown_intents_fail_closed() {
        let good = "User: What is 37 times 12?\nCall: multiply(a=37, b=12)\nResult: 444\nBot: 444.";
        assert_eq!(
            replay(good, 123).unwrap(),
            Outcome {
                value: 444,
                rng: 123
            }
        );
        for bad in [
            good.replace("a=37", "a=38"),
            good.replace("a=37, b=12", "a=12, b=37"),
            good.replace("times", "plus"),
            good.replace("What is 37 times 12?", "What is the weather?"),
            good.replace("What is 37 times 12?", "Hello."),
            good.replace("What is 37 times 12?", "Multiply 37."),
            good.replace("Result: 444", "Result: 445"),
            good.replace("Bot: 444.", "Bot: 445."),
            good.replace("multiply", "unknown"),
            good.replace("User:", "System:"),
            format!("{good}\nCall: dice(count=1, sides=6)"),
        ] {
            assert!(replay(&bad, 123).is_err(), "{bad}");
        }
        for q in ["Roll 2.", "Roll 3d7d8.", "Convert lots m to cm."] {
            assert!(recover(q).is_err());
        }
        let dice =
            "User: Roll 1d100.\nCall: dice(count=1, sides=100)\nResult: 23\nBot: 23 in total.";
        assert_eq!(
            replay(dice, 0x97ff).unwrap(),
            Outcome {
                value: 23,
                rng: 0xcbff
            }
        );
        assert!(replay(dice, 0).is_err());
    }

    #[test]
    fn matching_either_paraphrase_blocks_the_whole_family() {
        let [p, c, _] = domains(5);
        let probe = format!(
            "tool\tUser: {}\tanything",
            questions(p[0])[1].to_uppercase()
        );
        let corpus = format!("User: Good day\nBot: Hello!\nUser: {}", questions(c[0])[0]);
        let blocked = exclusions(&probe, &corpus).unwrap();
        assert_eq!(blocked.len(), 3);
        let output = generate(5, 6, &blocked, &synthetic(), false).unwrap();
        assert!(output.report.contains("blocked families 2"));
        for call in [p[0], c[0]] {
            assert!(!output.text.contains(&call.to_string()));
        }
        let blocked = p
            .iter()
            .flat_map(|c| questions(*c))
            .map(|q| prompt_digest(&q))
            .collect();
        assert!(generate(5, 1, &blocked, &synthetic(), false).is_err());
        for bad in ["", "broken", "chat\tno user line"] {
            assert!(exclusions(bad, &corpus).is_err());
        }
        assert!(exclusions(&probe, "empty").is_err());
    }

    #[test]
    fn blocked_families_include_swapped_arguments_and_complete_turns() {
        let blocked = exclusions(
            "tool\tUser: Hi\\nBot: Hello\\nUser: What is 37 times 12?",
            "User: Convert 9 m\nto cm.\nBot: 900 cm.\n<|endoftext|>\nUser: Roll 5d20.",
        )
        .unwrap();
        for alias in [
            "Find the product of 12 and 37.",
            "How many centimetres are in 9 m?",
            "Roll 5 dice with 20 sides each and give the total.",
        ] {
            assert!(blocked.contains(&prompt_digest(alias)));
        }
        assert!(!blocked.contains(&prompt_digest("Roll 5d21.")));
    }

    #[test]
    fn pinned_export_replays_and_rejects_a_forged_result() {
        let pinned =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/tok512.bin");
        if !pinned.exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("t4s-traces-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let export = dir.join("excluded.txt");
        let probes = dir.join("probes.tsv");
        let file = dir.join("output.txt");
        std::fs::write(&export, "User: excluded\nBot: sample").unwrap();
        std::fs::write(&probes, "tool\tUser: Roll 2d6.\troll").unwrap();
        let mut args = vec![
            "tool-traces".into(),
            "--seed".into(),
            "1".into(),
            "--families".into(),
            "6".into(),
            "--exclude-export".into(),
            export.display().to_string(),
            "--tokenizer".into(),
            pinned.display().to_string(),
            "--probes".into(),
            probes.display().to_string(),
            "--out".into(),
            file.display().to_string(),
        ];
        let receipt = run(&args).unwrap();
        assert!(receipt.contains("12 replayed traces"));
        assert!(run(&args).unwrap_err().contains("never overwritten"));
        let mode = args.len() - 2;
        args[mode] = "--verify".into();
        assert_eq!(
            run(&args).unwrap(),
            receipt.replacen("Created", "Verified", 1)
        );
        let old = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, old.replacen("Result: ", "Result: 0", 1)).unwrap();
        assert!(run(&args).unwrap_err().contains("differs"));
        assert!(
            read(file.to_str().unwrap(), 4)
                .unwrap_err()
                .contains("oversized")
        );
        std::fs::remove_file(file).unwrap();
        let typed = dir.join("typed.tsv");
        std::fs::write(&typed, "q\tunit\tConvert 9 m to feet.\t-\t1\t-\t1").unwrap();
        args[mode] = "--out".into();
        args.extend(["--recipe".into(), MIXED.into()]);
        assert!(run(&args).unwrap_err().contains("requires --exclude-typed"));
        args.extend(["--exclude-typed".into(), typed.display().to_string()]);
        let report = run(&args).unwrap();
        assert!(report.contains("typed exclusions"));
        assert!(report.contains("12 no-call controls"));
        args[mode] = "--verify".into();
        run(&args).unwrap();
        std::fs::remove_file(&args[mode + 1]).unwrap();
        std::fs::remove_file(typed).unwrap();
        std::fs::remove_file(probes).unwrap();
        std::fs::remove_file(export).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn cli_rejects_unclear_recipes_before_reading_files() {
        for opts in [
            "--bad x",
            "--seed 1 --seed 2",
            "--out a --verify b",
            "--out a --seed --families 5",
            "--out a --seed",
            "--out a",
            "--out a --seed bad",
            "--out a --seed 4 --families 0",
            "--out a --seed 4 --recipe unknown",
            "--out a --seed 4 --families 1501",
            "--out a --seed 4",
        ] {
            let args = format!("tool-traces {opts}")
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            assert!(run(&args).is_err(), "{opts}");
        }
    }
}
