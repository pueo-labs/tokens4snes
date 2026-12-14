//! Published scene checks shared by local runs and both CI workflows.
use crate::{
    console_bench,
    midnight::{self, Language},
    notice, read_capped,
    scratch::Scratch,
};
use std::path::Path;

type Scene = (
    &'static str,
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
);
const MESEN: [(&str, Option<Language>); 3] = [
    ("notices", None),
    ("cape-orion", Some(Language::English)),
    ("cape-orion-ja", Some(Language::Japanese)),
];
const DIAGNOSTICS: [&str; 4] = ["boot.png", "pad.png", "title.png", "cursor.png"];
const SNES9X: &[Scene] = &[
    ("rune-chat", &["chat-display"], &[("--out-dir", "rune-chat.png"), ("--out-dir", "rune-keys.png")]),
    (
        "terminal-decoding",
        &["terminal-editor"],
        &[("--capture", "terminal-decoding.png"), ("--scribe-capture", "rune-terminal.png")],
    ),
    (
        "voice-workshop",
        &["voice-pronounce"],
        &[("--screenshot", "voice-workshop.png")],
    ),
    (
        "ferry-chest",
        &["museum-check"],
        &[
            ("--capture", "ferry-chest.png"),
            ("--turn-capture", "ferry-turntable.png"),
        ],
    ),
    (
        "measure-cadence",
        &["console-bench", "--suite", "measure", "--composition"],
        &[
            ("--capture", "measure-cadence.png"),
            ("--wav", "measure-bass-answer.wav"),
            ("--space-wav", "measure-leave-space.wav"),
        ],
    ),
    (
        "wharf-lantern",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--prints",
            "test/painter/wharf.txt",
            "--prompt",
            "lamp at the wharf",
        ],
        &[("--capture", "wharf-lantern.png")],
    ),
    (
        "picture-turntable",
        &["console-bench", "--suite", "picture", "--turntable"],
        &[("--turn-capture", "picture-turntable.png")],
    ),
    (
        "signal-flags",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--ordered-features",
            "--prints",
            "test/painter/signal-flags.txt",
            "--prompt",
            "the diamond flag over the bars flag",
        ],
        &[("--capture", "signal-flags.png")],
    ),
    (
        "gatehouse",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--prints",
            "test/painter/gatehouses.txt",
            "--prompt",
            "domed roof over barred door",
        ],
        &[("--capture", "gatehouse.png")],
    ),
    (
        "pulse-deck",
        &["pulse-check"],
        &[("--capture", "pulse-deck.png"), ("--wav", "pulse-deck.wav")],
    ),
    (
        "pulse-jam",
        &["pulse-check", "--jam"],
        &[("--capture", "pulse-jam.png"), ("--wav", "pulse-jam.wav")],
    ),
    (
        "pulse-glass-echo",
        &["pulse-check", "--echo"],
        &[("--wav", "pulse-glass-echo.wav")],
    ),
    (
        "night-bus",
        &["night-bus-check"],
        &[
            ("--out-dir", "night-bus.png"),
            ("--out-dir", "night-bus-cue.png"),
            ("--out-dir", "salt-air-break.wav"),
            ("--out-dir", "salt-air.wav"),
            ("--out-dir", "slipstream.wav"),
            ("--out-dir", "slipstream-fill.wav"),
            ("--out-dir", "blue-hour.wav"),
        ],
    ),
    (
        "afterimage-sessions",
        &["afterimage-check"],
        &[
            ("--capture", "afterimage-sessions.png"),
            ("--wav", "afterimage-return.wav"),
            ("--late-wav", "afterimage-late.wav"),
            ("--glass-capture", "glass-ferry.png"),
            ("--glass-wav", "glass-ferry.wav"),
            ("--quiz-capture", "afterimage-quiz.png"),
        ],
    ),
    (
        "last-waltz",
        &["ferry-check", "--night-crossing"],
        &[
            ("--capture", "last-waltz.png"),
            ("--finale", "last-waltz-dance.png"),
            ("--moon-capture", "moon-post.png"),
            ("--moon-wav", "moon-post.wav"),
            ("--wav", "last-waltz.wav"),
        ],
    ),
    (
        "postcard-harbor",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--prompt",
            "a little sailboat at dusk",
        ],
        &[("--capture", "postcard-harbor.png"), ("--scribe-capture", "rune-postcard.png")],
    ),
    (
        "picture-pair",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--prompt",
            "a sailboat and a pine tree at dusk",
        ],
        &[("--capture", "picture-pair.png")],
    ),
    (
        "vanishing-act",
        &["console-bench", "--suite", "stage"],
        &[("--capture", "vanishing-act.png")],
    ),
    (
        "intermission-matinee",
        &["console-bench", "--suite", "intermission"],
        &[
            ("--capture", "intermission-matinee.png"),
            ("--late-capture", "intermission-cabaret.png"),
            ("--wav", "intermission-matinee.wav"),
            ("--late-wav", "intermission-cabaret.wav"),
        ],
    ),
    (
        "turtle-dive",
        &["console-bench", "--suite", "turtle"],
        &[
            ("--capture", "turtle-spring.png"),
            ("--return-capture", "turtle-autumn.png"),
            ("--dive-capture", "turtle-dive.png"),
            ("--close-capture", "turtle-dive-close.png"),
            ("--wav", "turtle-walk.wav"),
        ],
    ),
    (
        "comet-dispatch",
        &["console-bench", "--suite", "comet"],
        &[("--capture", "comet-dispatch.png")],
    ),
    (
        "measure-yard",
        &["console-bench", "--suite", "measure"],
        &[
            ("--capture", "measure-studio.png"),
            ("--yard-capture", "measure-yard.png"),
            ("--rest-capture", "measure-rest.png"),
            ("--tape-capture", "measure-tape.png"),
            ("--word-capture", "measure-idea-word.png"),
            ("--lick-capture", "measure-idea-lick.png"),
            ("--wav", "measure-session.wav"),
        ],
    ),
];

fn compare(file: &str, expected: &[u8], actual: &[u8]) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    let offset = expected
        .iter()
        .zip(actual)
        .position(|(a, b)| a != b)
        .unwrap_or(expected.len().min(actual.len()));
    Err(format!(
        "{file} differs at byte {offset}: expected {:?}, got {:?} (lengths {} and {})",
        expected.get(offset),
        actual.get(offset),
        expected.len(),
        actual.len()
    ))
}

fn published(repo: &Path, out: &Path, file: &str) -> Result<(), String> {
    let folder = if file.ends_with(".wav") {
        "docs/audio"
    } else {
        "docs/screens"
    };
    let read = |path: &Path| read_capped(&path.join(file), 8 * 1024 * 1024);
    compare(file, &read(&repo.join(folder))?, &read(out)?)
}

fn row_prefix(name: &str) -> String {
    if name == "pulse-glass-echo" {
        format!("| [{name}](audio/{name}.wav) | ")
    } else {
        format!("| [{name}](screens/{name}.png) | ")
    }
}

fn check_rom(guide: &str, name: &str, core: &str, report: &str) -> Result<(), String> {
    // Picture receipts also contain training and cell digests. Only accept the ROM field.
    let field = match name {
        "rune-chat" => "Chat display ",
        "terminal-decoding" => "Terminal editor ",
        "voice-workshop" => "Voice Workshop ",
        "cape-orion" | "cape-orion-ja" => "Midnight Signal ",
        "notices" => "Notice Board ",
        "intermission-matinee" => "Intermission Club ",
        "turtle-dive" => "Super TURTLE ",
        "comet-dispatch" => "Stock authored dispatch ",
        "measure-yard" => "A Good Measure ",
        "measure-cadence" => "Cadence ",
        "ferry-chest" => "Stock ROM ",
        "pulse-deck" => "Super Pulse Deck ",
        "pulse-jam" => "Pulse Deck Jam ",
        "pulse-glass-echo" => "Pulse Deck glass echo ",
        "night-bus" => "Night Bus ",
        "afterimage-sessions" => "Afterimage Sessions ",
        "last-waltz" => "The Last Waltz ",
        _ => "; ROM ",
    };
    let digest = report
        .rsplit_once(field)
        .map(|(_, s)| {
            s.split(|c: char| !c.is_ascii_hexdigit())
                .next()
                .unwrap_or_default()
        })
        .filter(|s| s.len() == 64)
        .ok_or_else(|| format!("{name}: missing ROM digest in {report}"))?;
    check_rom_row(guide, name, core, digest)
}

fn check_comet_guide(verification: &str, comet: &str) -> Result<(), String> {
    let marker = "The authored ROM SHA-256 is";
    let mut digests = comet.lines().zip(comet.lines().skip(1)).filter_map(|(heading, value)| {
        (heading == marker).then_some(value)
    });
    let digest = digests
        .next()
        .and_then(|line| line.strip_prefix('`')?.strip_suffix("`."))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("docs/comet-dispatch.md: missing or malformed authored ROM SHA-256")?;
    if digests.next().is_some() {
        return Err("docs/comet-dispatch.md: duplicate authored ROM SHA-256".into());
    }
    check_rom_row(verification, "comet-dispatch", "Snes9x", digest)
        .map_err(|err| format!("docs/comet-dispatch.md authored ROM SHA-256: {err}"))
}

fn check_rom_row(guide: &str, name: &str, core: &str, digest: &str) -> Result<(), String> {
    let prefix = row_prefix(name);
    let expected = format!("{prefix}{core} | `{digest}` |");
    let mut rows = guide.lines().filter(|l| l.starts_with(&prefix));
    let row = rows.next();
    if row != Some(expected.as_str()) || rows.next().is_some() {
        return Err(format!(
            "docs/verification.md: expected exactly one row {expected}, first match {row:?}"
        ));
    }
    Ok(())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = crate::flag_path(args, "--core").ok_or("ci requires --core")?;
    let scratch = Scratch::new("gallery")?;
    let out = scratch.path();
    let guide = String::from_utf8(read_capped(
        &repo.join("docs/verification.md"),
        1024 * 1024,
    )?)
    .map_err(|e| e.to_string())?;
    let mut reports = Vec::new();
    match args.get(1).map(String::as_str) {
        Some("chat-display") => return crate::projection::chat_check::display_replay(repo,&core,&crate::flag_path(args,"--out-dir").ok_or("missing --out-dir")?),
        Some("gallery-mesen") => {
            let keep = crate::flag_path(args, "--diagnostic-dir");
            if let Some(path) = &keep {
                std::fs::create_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            let shots = keep.as_deref().unwrap_or(out);
            crate::emu::diagnostic_shots(repo, &core, shots)?;
            for file in DIAGNOSTICS {
                published(repo, shots, file)?;
            }
            reports.push("Mesen-S boot, title, pad and cursor match the published PNGs".into());
            for (name, language) in MESEN {
                let file = format!("{name}.png");
                let capture = out.join(&file);
                let report = match language {
                    Some(lang) => midnight::verify(repo, &core, lang, Some(&capture))?,
                    None => notice::verify(repo, &core, Some(&capture))?,
                };
                check_rom(&guide, name, "Mesen-S", &report)?;
                published(repo, out, &file)?;
                reports.push(report);
            }
        }
        Some("gallery-snes9x") => {
            let comet_guide = read_capped(&repo.join("docs/comet-dispatch.md"), 1024 * 1024)?;
            check_comet_guide(&guide, std::str::from_utf8(&comet_guide).map_err(|e| e.to_string())?)?;
            for &(name, command, outputs) in SNES9X {
                let mut argv: Vec<String> = command.iter().map(|s| s.to_string()).collect();
                if let Some(i) = command.iter().position(|&flag| flag == "--prints") {
                    argv[i + 1] = repo.join(command[i + 1]).display().to_string();
                }
                argv.extend(["--core".into(), core.display().to_string()]);
                for &(flag, file) in outputs {
                    if flag == "--out-dir" {
                        if !argv.iter().any(|v| v == flag) {
                            argv.extend([flag.into(), out.display().to_string()]);
                        }
                    } else {
                        argv.extend([flag.into(), out.join(file).display().to_string()]);
                    }
                }
                let report = match command[0] {
                    "chat-display" => crate::projection::chat_check::display_replay(repo, &core, out),
                    "terminal-editor" => crate::projection::synthetic_editor_capture(
                        repo,
                        &core,
                        &crate::flag_path(&argv, "--capture").ok_or("terminal editor capture path")?,
                        &crate::flag_path(&argv, "--scribe-capture").ok_or("terminal writing capture path")?,
                    ),
                    "voice-pronounce" => crate::voice::pronounce(repo, &argv),
                    "console-bench" => console_bench::run(repo, &argv),
                    "museum-check" => crate::museum::check(repo, &argv),
                    "pulse-check" => crate::pulse::run(repo, &argv, true),
                    "night-bus-check" => crate::night_bus::run(repo, &argv, true),
                    "afterimage-check" => crate::afterimage::run(repo, &argv, true),
                    "ferry-check" => crate::projection::ferry_post::run(repo, &argv, true),
                    other => Err(format!("unknown gallery route {other}")),
                }?;
                check_rom(&guide, name, "Snes9x", &report)?;
                for &(_, file) in outputs {
                    published(repo, out, file)?;
                }
                reports.push(report);
            }
        }
        _ => return Err("choose gallery-mesen or gallery-snes9x".into()),
    }
    Ok(reports.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gallery_covers_readme_and_has_no_unplayed_rows() {
        let guide = include_str!("../../../docs/verification.md");
        let readme = include_str!("../../../README.md");
        let table = guide
            .split_once("| Capture | Core | Cartridge SHA256 |")
            .unwrap()
            .1
            .split_once("\n\n")
            .unwrap()
            .0;
        let rows: Vec<_> = table.lines().skip(2).collect();
        // Three Mesen-S routes plus four local checkpoint screens.
        // All four have offline pixel tests in previews.
        assert_eq!(rows.len(), SNES9X.len() + 3 + 4);
        assert!(
            rows.iter()
                .any(|row| row.starts_with(&row_prefix("chat-cast"))
                    && row.contains("Snes9x (local checkpoint)"))
        );
        assert!(
            rows.iter()
                .any(|row| row.starts_with(&row_prefix("chat-quick"))
                    && row.contains("Snes9x (local checkpoint)"))
        );
        assert!(
            rows.iter()
                .any(|row| row.starts_with(&row_prefix("chat-v1"))
                    && row.contains("Snes9x (local checkpoint)"))
        );
        assert!(
            rows.iter()
                .any(|row| row.starts_with(&row_prefix("terminal-reply"))
                    && row.contains("Snes9x (local checkpoint)"))
        );
        for name in ["notices", "cape-orion", "cape-orion-ja"]
            .into_iter()
            .chain(SNES9X.iter().map(|scene| scene.0))
        {
            assert!(
                rows.iter().any(|row| row.starts_with(&row_prefix(name))),
                "{name}"
            );
        }
        let previews = readme
            .split("](docs/previews/")
            .skip(1)
            .filter(|link| !link.starts_with(')')); // The directory link has no filename.
        assert_eq!(previews.clone().count(), 4);
        for link in readme.split("](docs/screens/").skip(1).chain(previews) {
            let (file, _) = link.split_once(')').unwrap();
            assert!(
                table.contains(&format!("](screens/{file})")),
                "unverified README image {file}"
            );
        }
        for link in readme.split("](docs/audio/").skip(1) {
            let (file, _) = link.split_once(')').unwrap();
            assert!(
                SNES9X
                    .iter()
                    .any(|scene| scene.2.iter().any(|(_, output)| *output == file)),
                "unverified README recording {file}"
            );
        }
    }

    #[test]
    fn comet_guide_matches_the_authored_replay_row() {
        let verification = include_str!("../../../docs/verification.md");
        let comet = include_str!("../../../docs/comet-dispatch.md");
        check_comet_guide(verification, comet).unwrap();

        let start = comet.find("The authored ROM SHA-256 is\n`").unwrap()
            + "The authored ROM SHA-256 is\n`".len();
        let mut stale = comet.to_string();
        let wrong = if &stale[start..start + 1] == "0" { "1" } else { "0" };
        stale.replace_range(start..start + 1, wrong);
        let err = check_comet_guide(verification, &stale).unwrap_err();
        assert!(err.contains("docs/comet-dispatch.md") && err.contains("docs/verification.md"));
    }

    #[test]
    fn every_recording_has_a_capture_route() {
        use std::collections::BTreeSet;
        let mut outputs = BTreeSet::new();
        for &(name, _, files) in SNES9X {
            for &(_, file) in files {
                assert!(outputs.insert(file), "duplicate capture {file} in {name}");
            }
        }
        // The workshop auditions several clips and publishes just clip two.
        // CI runs this separate suite once, outside the power-on sweep.
        let workflow = include_str!("../../../.github/workflows/ci.yml");
        assert!(workflow.contains(
            "cmp \"$RUNNER_TEMP/voice-listening/clip-2.wav\" docs/audio/workshop-moo-pap.wav"
        ));
        let mut recordings: BTreeSet<_> = outputs
            .into_iter()
            .filter(|file| file.ends_with(".wav"))
            .collect();
        assert!(recordings.insert("workshop-moo-pap.wav"));
        let inventory: BTreeSet<_> = include_str!("../../../docs/audio-sha256.txt")
            .lines()
            .map(|line| line.rsplit_once('/').unwrap().1)
            .collect();
        assert_eq!(recordings, inventory);
    }

    #[test]
    fn published_screens_have_replays_or_explicit_checkpoint_dependencies() {
        use std::collections::BTreeSet;
        let mut pending: BTreeSet<_> = include_str!("../../../docs/screenshot-sha256.txt")
            .lines()
            .map(|line| line.rsplit_once('/').unwrap().1)
            .collect();
        let mut checked = |file: &str| {
            assert!(pending.remove(file), "missing or duplicate capture {file}");
        };
        for file in DIAGNOSTICS {
            checked(file);
        }
        for (name, _) in MESEN {
            checked(&format!("{name}.png"));
        }
        for (_, _, outputs) in SNES9X {
            for (_, file) in *outputs {
                if file.ends_with(".png") {
                    checked(file);
                }
            }
        }
        // This capture must also be compared with the separate audio audition.
        let mut workshop_audition = false;
        for workflow in [
            include_str!("../../../.github/workflows/ci.yml"),
            include_str!("../../../.github/workflows/mesen-s.yml"),
        ] {
            for line in workflow
                .lines()
                .map(str::trim)
                .filter(|s| s.starts_with("cmp "))
            {
                if let Some((_, file)) = line.trim_end_matches('"').split_once("docs/screens/") {
                    if file == "voice-workshop.png" {
                        assert!(!workshop_audition, "duplicate workshop audition");
                        workshop_audition = true;
                    } else {
                        checked(file);
                    }
                }
            }
        }
        assert!(workshop_audition, "missing workshop audition capture");
        // These scenes require the pinned weights and run locally.
        let local = BTreeSet::from([
            "chat-cast.png",
            "chat-quick.png",
            "chat-v1.png",
            "comet-signoff.png",
            "ferry-live-curator.png",
            "ferry-post.png",
            "ferry-radio.png",
            "intermission-live-cabaret.png",
            "intermission-live.png",
            "intermission-long-clock.png",
            "intermission-long-wait.png",
            "notice-rumor.png",
            "station-shift.png",
            "terminal-inspector.png",
            "terminal-phrase.png",
            "terminal-reply.png",
            "terminal-starters.png",
            "turtle-return-thought.png",
            "turtle-thought.png",
        ]);
        assert_eq!(pending, local, "classify each new screenshot by its replay");
    }

    #[test]
    fn rejects_changed_byte_and_short_file() {
        for actual in [b"ax".as_slice(), b"a", b"abc"] {
            let offset = if actual.len() == 3 { 2 } else { 1 };
            assert!(
                compare("scene", b"ab", actual)
                    .unwrap_err()
                    .contains(&format!("byte {offset}"))
            );
        }
    }
    #[test]
    fn binds_rom_to_scene_once() {
        let hash = "a".repeat(64);
        let row = format!("| [picture-pair](screens/picture-pair.png) | Snes9x | `{hash}` |");
        let check = |doc: &str, report: &str| check_rom(doc, "picture-pair", "Snes9x", report);
        let report = format!("training SHA-256 {hash}; ROM {hash}");
        check(&row, &report).unwrap();
        assert!(check(&format!("{row}\n{row}"), &report).is_err());
        assert!(check(&row.replace("picture-pair", "postcard-harbor"), &report).is_err());
        assert!(
            check(
                &row,
                &format!("training SHA-256 {hash}; ROM {}", "b".repeat(64))
            )
            .is_err()
        );
    }
}
