//! ROM digests of the cartridges the check verbs build, without an emulator
//! core, and the check that binds the digests quoted in
//! `docs/verification.md` to them (#267).
//!
//! Each registered verb maps to the function that builds the same cartridge
//! image or images the verb replays. `rom-digests` prints them. `rom-digests
//! --check-docs` reads the notes, finds every quoted digest that stands beside
//! a registered verb and fails when it is not a prefix of a digest that verb
//! builds today.
//!
//! How a quoted digest is read:
//!
//! - A quote is a backtick span whose last word is 12 or more lowercase hex
//!   digits followed by `...`, or a span that is exactly 12 hex digits.
//! - A line is bound to the registered verbs it names in backticks. A line
//!   that names no check verb at all (a table row, a bullet under a "Run
//!   `x-check`" paragraph) is bound to the registered verbs named anywhere in
//!   its `###` section. A line that names only unregistered check verbs is
//!   left unbound and listed.
//! - A quote is not a ROM digest when its span starts with `pkg` or
//!   `manifest_sha256 =`, or when the words before it end in `SHA`,
//!   `SHA-256`, `SHA-256 prefix` or `CRC` without `ROM` in front.
//! - A quote is historical, and so exempt, when the words before it end in
//!   `historical` or `historical ROM`.

use std::collections::BTreeMap;
use std::path::Path;

use crate::sfc;

pub(crate) type Digests = Vec<(String, String)>;
type Build = fn(&Path) -> Result<Digests, String>;

pub(crate) struct Entry {
    pub(crate) verb: &'static str,
    build: Build,
    /// Cartridges the verb replays that need a weight file and are therefore
    /// not built here: label and reason.
    pub(crate) unbuilt: &'static [(&'static str, &'static str)],
}

const NEEDS_CHECKPOINT: &str =
    "needs models/stories260K.bin; verify with board-check --stock-replay";

fn pair(build: impl Fn(bool) -> Result<Vec<u8>, String>) -> Result<Digests, String> {
    Ok(vec![
        ("4 MiB HiROM".to_string(), sfc::sha256_hex(&build(false)?)),
        ("6 MiB ExHiROM".to_string(), sfc::sha256_hex(&build(true)?)),
    ])
}

fn single(label: &str, rom: Result<Vec<u8>, String>) -> Result<Digests, String> {
    Ok(vec![(label.to_string(), sfc::sha256_hex(&rom?))])
}

macro_rules! entry {
    ($verb:literal, $build:expr) => {
        Entry { verb: $verb, build: $build, unbuilt: &[] }
    };
}

/// Every verb whose cartridges can be rebuilt without an emulator core.
pub(crate) const REGISTRY: &[Entry] = &[
    Entry {
        verb: "board-check",
        build: crate::boards::rom_digests,
        unbuilt: &[
            ("stock 8-token BOS replay on 4 MiB HiROM", NEEDS_CHECKPOINT),
            ("stock terminal on 4 MiB HiROM", NEEDS_CHECKPOINT),
        ],
    },
    entry!("recurrent-bench", crate::recurrent_bench::rom_digests),
    entry!("recurrent-runtime-check", crate::recurrent_runtime::rom_digests),
    entry!("overlap-check", crate::overlap::rom_digests),
    entry!("pkg-check", crate::pkg_cart::rom_digests),
    entry!("paired-kv-bench", crate::paired_kv_bench::rom_digests),
    entry!("save-slots-check", crate::save_slots::rom_digests),
    entry!("picture-pad-check", crate::picture::pad::rom_digests),
    entry!("parlor-check", |repo| pair(|x| crate::parlor::build_image(repo, x).map(|b| b.rom))),
    entry!("sdsp-check", crate::sdsp::rom_digests),
    entry!("speech-fe-check", crate::speech_fe::rom_digests),
    entry!("signal-voice-check", crate::signal_voice::rom_digests),
    entry!("speech-ja-check", crate::speech_ja::rom_digests),
    entry!("woodshed-check", |repo| pair(|x| crate::woodshed::build_rom(repo, x).map(|b| b.0))),
    entry!("song-writer-check", crate::song_writer::rom_digests),
    entry!("telegram-check", |repo| pair(|x| crate::telegram::build_rom(repo, x))),
    entry!("learners-check", crate::learners::rom_digests),
    entry!("console-receipt-check", crate::console_receipt::rom_digests),
    entry!("jackdaw-check", |repo| pair(|x| crate::jackdaw::build_rom(repo, x))),
    entry!("riposte-check", |repo| pair(|x| crate::riposte::build_rom(repo, x))),
    entry!("turn-machine-check", crate::tool_wire::wave24::wire_rom_digests),
    entry!("studio-check", crate::studio::rom_digests),
    entry!("fact-cards-check", crate::fact_cards::rom_digests),
    entry!("quiz-check", |repo| pair(|x| crate::lantern_quiz::build_rom(repo, x))),
    entry!("copydesk-check", |repo| pair(|x| crate::copy_desk::build_rom(repo, x))),
    entry!("quill-check", crate::quill::rom_digests),
    entry!("almanac-check", |repo| pair(|x| crate::harbor_almanac::build_rom(repo, x))),
    entry!("terminal512-check", crate::terminal512::rom_digests),
    entry!("desk-check", |repo| single("midnight-desk", crate::midnight_desk::build_rom(repo))),
    entry!("morning-ferry-check", |repo| pair(|x| crate::morning_ferry::build_rom(repo, x))),
    entry!("school-check", |repo| pair(|x| crate::night_school::build_rom(repo, x))),
    entry!("faircopy-check", |repo| pair(|x| crate::fair_copy::build_rom(repo, x))),
    entry!("nightline-check", |repo| pair(|x| crate::night_line::build_rom(repo, x).map(|b| b.0))),
    entry!("storybook-check", |repo| pair(|x| crate::sealed_storybook::build_rom(repo, x))),
    entry!("kit-companion-check", crate::wait_companion::rom_digests),
    entry!("maker-wave19-check", crate::signal_watch::rom_digests),
    entry!("bell-below-check", |repo| single("bell-below", crate::bell_below::build_rom(repo))),
    entry!("animated-mystery-check", crate::animated_mystery::rom_digests),
    entry!("catalog-wave19-check", crate::catalog_wave19::rom_digests),
    entry!("low-water-check", |repo| single("low-water", crate::low_water::image(repo, false))),
    entry!("route-finder-check", crate::route_finder::rom_digests),
    entry!("idea-machine-check", |repo| single("idea-machine", crate::idea_machine::build_rom(repo))),
    entry!("bindery-check", |repo| pair(|x| crate::bindery::build_rom(repo, x))),
    entry!("cpu-audit-check", crate::cpu_audit::rom_digests),
];

fn lookup(verb: &str) -> Option<&'static Entry> {
    REGISTRY.iter().find(|e| e.verb == verb)
}

const DOC: &str = "docs/verification.md";

/// `rom-digests [--verb <name>] [--check-docs]`.
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    if args.iter().any(|a| a == "--check-docs") {
        return check_repo_docs(repo);
    }
    let entries: Vec<&Entry> = match crate::flag_value(args, "--verb") {
        Some(verb) => vec![lookup(&verb).ok_or_else(|| {
            format!("rom-digests: no cartridge builder is registered for verb '{verb}'")
        })?],
        None => REGISTRY.iter().collect(),
    };
    let mut lines = Vec::new();
    for entry in entries {
        for (label, sha) in (entry.build)(repo)? {
            lines.push(format!("{} {} {}", entry.verb, &sha[..12], label));
        }
        for (label, reason) in entry.unbuilt {
            lines.push(format!("{} skipped {label} ({reason})", entry.verb));
        }
    }
    Ok(lines.join("\n"))
}

fn check_repo_docs(repo: &Path) -> Result<String, String> {
    let text = String::from_utf8(crate::read_capped(&repo.join(DOC), 2 * 1024 * 1024)?)
        .map_err(|e| format!("decode {DOC}: {e}"))?;
    let known: Vec<(&str, usize)> = REGISTRY.iter().map(|e| (e.verb, e.unbuilt.len())).collect();
    let report = check_text(DOC, &text, &known, &mut |verb| {
        let entry = lookup(verb).ok_or_else(|| format!("unregistered verb {verb}"))?;
        (entry.build)(repo)
    })?;
    Ok(report.summary())
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Kind {
    Rom,
    Other,
    Historical,
}

#[derive(Debug)]
struct Quote {
    value: String,
    kind: Kind,
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_check_verb(word: &str) -> bool {
    word.ends_with("-check") || word.ends_with("-bench")
}

/// Classify one backtick span. `before` is the prose in front of it.
fn parse_quote(before: &str, span: &str) -> Option<Quote> {
    let last = span.split_whitespace().next_back()?;
    let head = span[..span.len() - last.len()].trim().to_ascii_lowercase();
    let value = match last.strip_suffix("...") {
        Some(hex) if hex.len() >= 12 && hex.len() <= 64 && is_hex(hex) => hex,
        Some(_) => return None,
        None => {
            let bare = span.len() == 12
                && is_hex(span)
                && span.bytes().any(|b| b.is_ascii_digit())
                && span.bytes().any(|b| b.is_ascii_alphabetic());
            if !bare {
                return None;
            }
            span
        }
    };
    let lead = before.trim_end().trim_end_matches('(').trim_end().to_ascii_lowercase();
    let kind = if head.starts_with("pkg") || head.contains("sha256 =") {
        Kind::Other
    } else if lead.ends_with("historical") || lead.ends_with("historical rom") {
        Kind::Historical
    } else if lead.ends_with("rom sha-256") || lead.ends_with("rom sha") {
        Kind::Rom
    } else if ["sha", "sha-256", "sha256", "sha-256 prefix", "crc"].iter().any(|m| lead.ends_with(m))
    {
        Kind::Other
    } else {
        Kind::Rom
    };
    Some(Quote { value: value.to_string(), kind })
}

/// The check verbs a line names in backticks and the digests it quotes.
fn parse_line(line: &str) -> (Vec<String>, Vec<Quote>) {
    let mut verbs = Vec::new();
    let mut quotes = Vec::new();
    let parts: Vec<&str> = line.split('`').collect();
    for i in (1..parts.len()).step_by(2) {
        // An unpaired backtick leaves a trailing span that is prose, not code.
        if i + 1 >= parts.len() {
            break;
        }
        let span = parts[i];
        if let Some(first) = span.split_whitespace().next()
            && is_check_verb(first)
            && !verbs.iter().any(|v| v == first)
        {
            verbs.push(first.to_string());
        }
        if let Some(quote) = parse_quote(parts[i - 1], span) {
            quotes.push(quote);
        }
    }
    (verbs, quotes)
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    matched: usize,
    verbs: usize,
    other: usize,
    historical: usize,
    unbuilt: Vec<String>,
    unbound: Vec<String>,
}

impl Report {
    fn summary(&self) -> String {
        let mut out = vec![format!(
            "rom-digests --check-docs OK ({} quoted ROM digests in {DOC} match the cartridges {} verbs build today; {} package, table or sealed-file digests and {} historical digests left alone; {} need a weight file and {} stand beside no registered verb)",
            self.matched,
            self.verbs,
            self.other,
            self.historical,
            self.unbuilt.len(),
            self.unbound.len()
        )];
        out.extend(self.unbuilt.iter().map(|s| format!("  not built: {s}")));
        out.extend(self.unbound.iter().map(|s| format!("  unbound: {s}")));
        out.join("\n")
    }
}

/// Compare every ROM digest quoted in `text` with today's builds.
///
/// `known` lists each registered verb with the number of its cartridges that
/// cannot be built here. `digests_for` builds one verb's cartridges and is
/// called at most once per verb, only for verbs a quote is bound to.
pub(crate) fn check_text(
    doc: &str,
    text: &str,
    known: &[(&str, usize)],
    digests_for: &mut dyn FnMut(&str) -> Result<Digests, String>,
) -> Result<Report, String> {
    let registered = |verb: &str| known.iter().any(|(k, _)| *k == verb);
    let lines: Vec<&str> = text.lines().collect();
    let parsed: Vec<(Vec<String>, Vec<Quote>)> = lines.iter().map(|l| parse_line(l)).collect();

    // Registered verbs named anywhere in each `###` (or shallower) section.
    let mut section_of = vec![0usize; lines.len()];
    let mut section_verbs: Vec<Vec<String>> = vec![Vec::new()];
    for (idx, line) in lines.iter().enumerate() {
        if line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### ") {
            section_verbs.push(Vec::new());
        }
        let section = section_verbs.len() - 1;
        section_of[idx] = section;
        for verb in &parsed[idx].0 {
            if registered(verb) && !section_verbs[section].contains(verb) {
                section_verbs[section].push(verb.clone());
            }
        }
    }

    let mut cache: BTreeMap<String, Digests> = BTreeMap::new();
    let mut allowance: BTreeMap<&str, usize> = known.iter().copied().collect();
    let mut report = Report::default();
    let mut failures = Vec::new();
    for (idx, (verbs, quotes)) in parsed.iter().enumerate() {
        if quotes.is_empty() {
            continue;
        }
        let at = format!("{doc}:{}", idx + 1);
        let on_line: Vec<&String> = verbs.iter().filter(|v| registered(v)).collect();
        let bound: Vec<&String> = if !on_line.is_empty() {
            on_line
        } else if verbs.is_empty() {
            section_verbs[section_of[idx]].iter().collect()
        } else {
            Vec::new()
        };
        for quote in quotes {
            match quote.kind {
                Kind::Other => {
                    report.other += 1;
                    continue;
                }
                Kind::Historical => {
                    report.historical += 1;
                    continue;
                }
                Kind::Rom => {}
            }
            if bound.is_empty() {
                report.unbound.push(format!("{at} `{}`", quote.value));
                continue;
            }
            for verb in &bound {
                if !cache.contains_key(verb.as_str()) {
                    let built = digests_for(verb).map_err(|e| format!("{verb}: {e}"))?;
                    cache.insert((*verb).clone(), built);
                }
            }
            let current: Vec<(&String, &String, &String)> = bound
                .iter()
                .flat_map(|verb| cache[verb.as_str()].iter().map(move |(label, sha)| (*verb, label, sha)))
                .collect();
            if current.iter().any(|(_, _, sha)| sha.starts_with(&quote.value)) {
                report.matched += 1;
                continue;
            }
            // A cartridge that needs a weight file may be quoted once per
            // unbuilt cartridge of the verb. Anything beyond that is stale.
            let spare = bound.iter().find(|v| allowance.get(v.as_str()).is_some_and(|n| *n > 0));
            if let Some(verb) = spare {
                if let Some(n) = allowance.get_mut(verb.as_str()) {
                    *n -= 1;
                }
                report.unbuilt.push(format!("{at} `{}` ({verb} needs a weight file)", quote.value));
                continue;
            }
            let names: Vec<&str> = bound.iter().map(|v| v.as_str()).collect();
            let today: Vec<String> = current
                .iter()
                .map(|(verb, label, sha)| format!("{} ({verb}: {label})", &sha[..12.min(sha.len())]))
                .collect();
            failures.push(format!(
                "{at}: quoted ROM digest `{}` beside {} matches no cartridge built today; current: {}",
                quote.value,
                names.join(", "),
                today.join(", ")
            ));
        }
    }
    report.verbs = cache.len();
    if !failures.is_empty() {
        return Err(format!(
            "{} stale ROM digest(s) in {doc}; refresh each from `rom-digests --verb <name>`, or put `historical ROM` in front of a digest that is kept as history:\n{}",
            failures.len(),
            failures.join("\n")
        ));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "aaaa11112222333344445555666677778888999900001111222233334444ffff";
    const SIX: &str = "bbbb11112222333344445555666677778888999900001111222233334444ffff";

    fn run(text: &str, known: &[(&str, usize)]) -> Result<Report, String> {
        check_text("notes.md", text, known, &mut |verb| match verb {
            "speech-fe-check" => Ok(vec![("bench".to_string(), TODAY.to_string())]),
            "quiz-check" => Ok(vec![
                ("4 MiB".to_string(), TODAY.to_string()),
                ("6 MiB".to_string(), SIX.to_string()),
            ]),
            other => Err(format!("unexpected build of {other}")),
        })
    }

    const KNOWN: &[(&str, usize)] = &[("speech-fe-check", 0), ("quiz-check", 0)];

    #[test]
    fn current_digests_pass_in_both_quote_forms() {
        let text = "intro\n- Run `speech-fe-check --core <libretro.so>` (ROM `aaaa11112222...`).\n- `quiz-check`: both `4 MiB` (`aaaa11112222`) and `6 MiB` (`bbbb111122223333...`).\n";
        let report = run(text, KNOWN).unwrap();
        assert_eq!(report.matched, 3);
        assert_eq!(report.verbs, 2);
        assert!(report.unbound.is_empty());
    }

    #[test]
    fn planted_stale_digest_fails_and_names_the_line() {
        let text = "# Notes\n\nprose\n- `speech-fe-check` replays `src/bench_speech_fe.s` (ROM `a574c9b1c4d6...`, 256 KiB).\n";
        let err = run(text, KNOWN).unwrap_err();
        assert!(err.contains("notes.md:4"), "{err}");
        assert!(err.contains("a574c9b1c4d6"), "{err}");
        assert!(err.contains("speech-fe-check"), "{err}");
        assert!(err.contains("aaaa11112222"), "{err}");
    }

    #[test]
    fn package_table_and_sealed_digests_are_not_rom_digests() {
        let text = "- `speech-fe-check` (ROM `aaaa11112222...`, family `4` (`pkg f95fdb7969f8...`), `manifest_sha256 = 2d6de343d034...`, table SHA `aa6cd6cf8f5a...`, sealed `x.tsv` SHA-256 `32b3b9e4d0b4...`, SHA-256 prefix `61608f630225`).\n";
        let report = run(text, KNOWN).unwrap();
        assert_eq!(report.matched, 1);
        assert_eq!(report.other, 5);
    }

    #[test]
    fn historical_marker_exempts_one_digest_only() {
        let text = "- `speech-fe-check` ROM `aaaa11112222...`; before the fix the historical ROM `0123456789ab...` failed.\n";
        let report = run(text, KNOWN).unwrap();
        assert_eq!((report.matched, report.historical), (1, 1));
        let stale = "- `speech-fe-check` ROM `0123456789ab...`; the historical ROM `aaaa11112222...`.\n";
        assert!(run(stale, KNOWN).is_err());
    }

    #[test]
    fn table_rows_bind_to_the_section_verb_and_stop_at_the_next_heading() {
        let text = "### One\n\nRun `quiz-check --core <libretro.so>`.\n\n| board | ROM SHA-256 |\n| --- | --- |\n| 4 MiB | `aaaa111122223333...` |\n| 6 MiB | `cccc111122223333...` |\n\n### Two\n\n| x | `dddd111122223333...` |\n";
        let err = run(text, KNOWN).unwrap_err();
        assert!(err.contains("notes.md:8"), "{err}");
        assert!(err.contains("1 stale"), "{err}");
        let fixed = text.replace("cccc1111", "bbbb1111");
        let report = run(&fixed, KNOWN).unwrap();
        assert_eq!(report.matched, 2);
        assert_eq!(report.unbound, vec!["notes.md:12 `dddd111122223333`".to_string()]);
    }

    #[test]
    fn a_line_naming_only_another_check_verb_is_unbound_not_borrowed() {
        let text = "### One\n\nRun `quiz-check`.\n- `decisions-check` scored router `bce1b2faad81...`.\n";
        let report = run(text, KNOWN).unwrap();
        assert_eq!(report.matched, 0);
        assert_eq!(report.unbound.len(), 1);
    }

    #[test]
    fn weight_file_allowance_covers_exactly_the_unbuilt_cartridges() {
        let known: &[(&str, usize)] = &[("speech-fe-check", 1)];
        let one = "- `speech-fe-check` ROM `aaaa11112222...`, stock replay (`0123456789ab...`).\n";
        let report = run(one, known).unwrap();
        assert_eq!((report.matched, report.unbuilt.len()), (1, 1));
        let two = "- `speech-fe-check` ROM `eeee11112222...`, stock replay (`0123456789ab...`).\n";
        let err = run(two, known).unwrap_err();
        assert!(err.contains("notes.md:1"), "{err}");
    }

    #[test]
    fn short_or_non_hex_spans_are_not_quotes() {
        let (verbs, quotes) = parse_line("`$52BF` `abcdef` `228,124..239,159` `cafe...` `GHIJ11112222...` `speech-fe-check`");
        assert_eq!(verbs, vec!["speech-fe-check".to_string()]);
        assert!(quotes.is_empty(), "{quotes:?}");
    }

    #[test]
    fn every_registered_verb_is_dispatched_once_and_named_once() {
        let main = include_str!("main.rs");
        for (idx, entry) in REGISTRY.iter().enumerate() {
            assert!(
                main.contains(&format!("\"{}\" =>", entry.verb)),
                "{} is not a verb main.rs dispatches",
                entry.verb
            );
            assert!(is_check_verb(entry.verb), "{} would not be seen in the notes", entry.verb);
            assert!(
                REGISTRY[..idx].iter().all(|e| e.verb != entry.verb),
                "{} is registered twice",
                entry.verb
            );
        }
        assert!(main.contains("\"rom-digests\" =>"));
    }
}
