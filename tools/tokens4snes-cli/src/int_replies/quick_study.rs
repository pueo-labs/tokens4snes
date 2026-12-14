//! Reproduce the card adaptation study. The two panels never select weights.
use super::{Candidate, Inputs, cases, decode, load_inputs, sha256_hex};
use crate::{flag_path, rombuild};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    path::Path,
};

const CARDS: &str = include_str!("../../../../test/assist/quick-cards.tsv");
const QUESTIONS: &str = include_str!("../../../../test/assist/quick-questions.tsv");
const PASS: &str = "I don't know.";
const NATIVE: &str = "native\tUser: Mars\\n\t\nnative\tUser: Lime\\n\t\nnative\tUser: Hello\\n\t\n";

struct Case {
    request: String,
    expected: String,
}
struct Study {
    text: String,
    dev: Vec<Case>,
    questions: Vec<Case>,
}

fn sentence(s: &str) -> String {
    let mut text = s.to_ascii_lowercase();
    text[..1].make_ascii_uppercase();
    text
}
fn canonical(raw: &str) -> String {
    let mut ans = raw.to_ascii_lowercase() + ".";
    for proper in [
        "mercury",
        "venus",
        "mars",
        "jupiter",
        "saturn",
        "uranus",
        "the moon",
        "sahara",
        "africa",
        "andes",
        "south america",
        "alps",
        "europe",
        "amazon",
        "nile",
        "egypt",
        "pacific",
        "tokyo",
        "japan",
        "cairo",
        "english",
    ] {
        let title = proper
            .split(' ')
            .map(sentence)
            .collect::<Vec<_>>()
            .join(" ");
        ans = ans.replace(proper, &title);
    }
    ans[..1].make_ascii_uppercase();
    ans
}

fn build() -> Result<Study, String> {
    let mut text = String::new();
    let mut dev = Vec::new();
    let mut questions = Vec::new();
    let mut seen = HashSet::new();
    let mut answers = BTreeMap::new();
    let mut add = |form: usize, req: String, answer: &str| -> Result<(), String> {
        if req.len() > 30 {
            return Ok(());
        }
        let request = sentence(&req);
        if !seen.insert(request.clone()) {
            return Err(format!("duplicate request {request:?}"));
        }
        let key = format!("form-{form}");
        let expected = format!("Bot: {answer}");
        writeln!(
            text,
            "<|family:{key}|>\nUser: {request}\n{expected}\n<|endoftext|>"
        )
        .unwrap();
        match cases::family_bucket(&key) {
            0 => dev.push(Case { request, expected }),
            1 => return Err("unexpected sealed family in development recipe".into()),
            _ => {}
        }
        Ok(())
    };
    let forms = [
        "#",
        "what is #",
        "about #",
        "define #",
        "explain #",
        "tell me about #",
        "one fact on #",
        "show #",
        "find #",
        "look up #",
        "describe #",
        "teach me #",
        "tell me of #",
        "what about #",
        "a fact about #",
        "what is a #",
        "give me a fact on #",
        "i want to know about #",
        "what are #",
        "info on #",
        "please explain #",
        "please look up #",
        "more about #",
        "what is the #",
        "# please",
        "# facts",
        "# meaning",
        "# info",
        "# details",
        "facts about #",
        "what do you know of #",
        "lookup #",
        "show me #",
        "help me with #",
        "quick fact on #",
        "do you know about #",
        "please define #",
    ];
    for row in CARDS.lines() {
        let mut cols = row.split('\t');
        let topic = cols.next().ok_or("missing card id")?;
        let answer = canonical(cols.nth(1).ok_or("missing card text")?);
        for (index, t) in forms.iter().enumerate() {
            add(index, t.replace('#', topic), &answer)?
        }
        add(64, format!("share a fact about {topic}"), &answer)?;
        for (n, t) in [
            "price of #",
            "# in french",
            "who named #",
            "# in german",
            "when was # named",
            "where can i buy #",
        ]
        .iter()
        .enumerate()
        {
            add(40 + n, t.replace('#', topic), PASS)?;
        }
        add(111, format!("{topic} in italian"), PASS)?;
        answers.insert(topic, answer);
    }
    for topic in "papaya cabbage lavender chair raincoat tea coral cheese ribbon cloud sandal candle leaf drum oak lemon daisy tulip cable spoon pillow jacket hat kiwi salmon peach basket pizza tomato forest lake sofa belt mitten bottle violin harp train glove curtain".split_whitespace(){
        for i in [0,1,2,3,4,5,7,10,13,14,20,25]{add(i,forms[i].replace('#',topic),PASS)?}
    }
    for topic in "lily shark orange fox maple granite plum sparrow banana pear eagle fridge rug bed clock lime mango window mirror bell guitar panda walnut scarf bicycle lantern pine rose elm rabbit bedframe".split_whitespace(){
        add(6,forms[6].replace('#',topic),PASS)?;
        add(64,format!("share a fact about {topic}"),PASS)?;
    }
    for row in QUESTIONS.lines() {
        let (raw, id) = row.split_once('\t').ok_or("missing question label")?;
        let request = sentence(raw);
        if !seen.insert(request.clone()) {
            return Err(format!("question overlap {request:?}"));
        }
        let answer = if id == "?" {
            PASS
        } else {
            answers.get(id).ok_or("unknown question card")?
        };
        questions.push(Case {
            request,
            expected: format!("Bot: {answer}"),
        });
    }
    Ok(Study {
        text,
        dev,
        questions,
    })
}

#[derive(Default, Debug, PartialEq)]
struct Score {
    exact: usize,
    declined: usize,
    other: usize,
    unfinished: usize,
}
impl Score {
    fn record(&mut self, expected: &str, reply: &str, stopped: bool) {
        if !stopped {
            self.unfinished += 1
        } else if expected == reply {
            self.exact += 1
        } else if reply == "Bot: I don't know." {
            self.declined += 1
        } else {
            self.other += 1
        }
    }
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut flags = HashSet::new();
    let mut it = args.iter().skip(1);
    while let Some(flag) = it.next() {
        if !flags.insert(flag.as_str()) {
            return Err(format!("duplicate option {flag}"));
        }
        match flag.as_str() {
            "--model" | "--model-sha256" | "--out" | "--native-prompts" | "--repo-root" => {
                it.next()
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                    .ok_or_else(|| format!("missing value for {flag}"))?;
            }
            "--json" | "--show" => {}
            _ => return Err(format!("unexpected option {flag}")),
        }
    }
    let study = build()?;
    let digest = sha256_hex(study.text.as_bytes());
    let mut out = format!(
        "Development dialogs {digest}, question panel {}\n",
        sha256_hex(QUESTIONS.as_bytes())
    );
    let dialogs = flag_path(args, "--out");
    let prompts = flag_path(args, "--native-prompts");
    if let Some(target) = dialogs.as_ref().or(prompts.as_ref()) {
        if dialogs.is_some() && prompts.is_some()
            || ["--show", "--model", "--model-sha256"]
                .iter()
                .any(|f| flags.contains(f))
        {
            return Err("choose one export or model scoring".into());
        }
        let (bytes, ext) = if dialogs.is_some() {
            (study.text.as_bytes(), "txt")
        } else {
            (NATIVE.as_bytes(), "tsv")
        };
        if target.extension().and_then(|s| s.to_str()) != Some(ext) {
            return Err(format!("expected .{ext} output"));
        }
        rombuild::publish_file(target, bytes, false)?;
        writeln!(out, "Wrote {} bytes to {}", bytes.len(), target.display()).unwrap();
        return Ok(out);
    }
    let mut params = args.to_vec();
    params.extend(["--rounding".into(), "legacy".into()]);
    let Inputs {
        net,
        tokenizer,
        digest,
        format,
    } = load_inputs(repo, &params)?;
    if net.context() < 64 {
        return Err("study needs at least 64 positions".into());
    }
    let mut model = Candidate::build(&net, format)?;
    writeln!(
        out,
        "Host int8-legacy-11-11-11, 64 positions, no native parity. Model {digest}"
    )
    .unwrap();
    for (panel, rows) in [("forms", study.dev), ("questions", study.questions)] {
        let mut supported = Score::default();
        let mut unsupported = Score::default();
        for case in rows {
            let prompt = format!("User: {}\n", case.request);
            let reply = decode::greedy(&mut model, &tokenizer, &prompt, 64, 64)?;
            let score = if case.expected == "Bot: I don't know." {
                &mut unsupported
            } else {
                &mut supported
            };
            score.record(&case.expected, &reply.text, reply.stopped);
            if flags.contains("--show") {
                writeln!(
                    out,
                    "{panel} {:?} expected {:?} got {:?} stop {:?}",
                    case.request, case.expected, reply.text, reply.reason
                )
                .unwrap();
            }
        }
        writeln!(
            out,
            "{panel} supported {supported:?}, unsupported {unsupported:?}"
        )
        .unwrap();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exported_data_matches_training_and_excludes_second_panel() {
        let s = build().unwrap();
        assert_eq!(
            sha256_hex(s.text.as_bytes()),
            "6bc83fb236b95d8cb2e75553a018fc89dc044e2f6ba8dcd4fc0e1fc85f275fd1"
        );
        assert_eq!(s.text.matches("<|endoftext|>").count(), 3420);
        for (rows, total, unknown) in [(&s.dev, 254, 126), (&s.questions, 64, 32)] {
            assert_eq!(rows.len(), total);
            assert_eq!(
                rows.iter()
                    .filter(|c| c.expected == "Bot: I don't know.")
                    .count(),
                unknown
            );
        }
        let scratch = crate::scratch::Scratch::new("study").unwrap();
        for (flag, file, body) in [
            ("--out", "training.txt", s.text.as_str()),
            ("--native-prompts", "tiny.tsv", NATIVE),
        ] {
            let path = scratch.path().join(file);
            let args = [
                "quick-study".into(),
                flag.into(),
                path.to_str().unwrap().into(),
            ];
            run(scratch.path(), &args).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
            assert!(run(scratch.path(), &args).is_err());
        }
        assert_eq!(cases::parse_probes(NATIVE).unwrap().len(), 3);
    }
    #[test]
    fn exact_requires_a_stop_and_matching_the_whole_answer() {
        let mut s = Score::default();
        for (text, end) in [
            ("A", true),
            ("A", false),
            ("A lot", true),
            ("Bot: I don't know.", true),
        ] {
            s.record("A", text, end)
        }
        assert_eq!(
            s,
            Score {
                exact: 1,
                other: 1,
                declined: 1,
                unfinished: 1
            }
        );
        for bad in [
            "--out",
            "--out bad",
            "--out x.txt --show",
            "--model",
            "--wrong",
            "--show --show",
            "--out a.txt --native-prompts b.tsv",
        ] {
            let args = format!("quick-study {bad}")
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>();
            assert!(run(Path::new("."), &args).is_err());
        }
    }
}
