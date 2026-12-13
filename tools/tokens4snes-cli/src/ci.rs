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
const SNES9X: &[Scene] = &[
    (
        "picture-letters",
        &[
            "console-bench",
            "--suite",
            "picture",
            "--prompt",
            "a little sailboat at dusk",
        ],
        &[("--capture", "picture-letters.png")],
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

fn check_rom(guide: &str, name: &str, core: &str, report: &str) -> Result<(), String> {
    // Picture receipts also contain training and cell digests. Only accept the ROM field.
    let field = match name {
        "cape-orion" | "cape-orion-ja" => "Midnight Signal ",
        "notices" => "Notice Board ",
        "intermission-matinee" => "Intermission Club ",
        "turtle-dive" => "Super TURTLE ",
        "comet-dispatch" => "Stock authored dispatch ",
        "measure-yard" => "A Good Measure ",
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
    let prefix = format!("| [{name}](screens/{name}.png) | ");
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
        Some("gallery-mesen") => {
            for (name, language) in [
                ("notices", None),
                ("cape-orion", Some(Language::English)),
                ("cape-orion-ja", Some(Language::Japanese)),
            ] {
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
            for &(name, command, outputs) in SNES9X {
                let mut argv: Vec<String> = command.iter().map(|s| s.to_string()).collect();
                argv.extend(["--core".into(), core.display().to_string()]);
                for &(flag, file) in outputs {
                    argv.extend([flag.into(), out.join(file).display().to_string()]);
                }
                let report = console_bench::run(repo, &argv)?;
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
        assert_eq!(rows.len(), SNES9X.len() + 3);
        for name in ["notices", "cape-orion", "cape-orion-ja"]
            .into_iter()
            .chain(SNES9X.iter().map(|scene| scene.0))
        {
            assert!(
                rows.iter()
                    .any(|row| row.starts_with(&format!("| [{name}](screens/{name}.png) | "))),
                "{name}"
            );
        }
        for link in readme.split("](docs/screens/").skip(1) {
            let (file, _) = link.split_once(')').unwrap();
            assert!(
                table.contains(&format!("](screens/{file})")),
                "unverified README image {file}"
            );
        }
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
        assert!(check(&row.replace("picture-pair", "picture-letters"), &report).is_err());
        assert!(
            check(
                &row,
                &format!("training SHA-256 {hash}; ROM {}", "b".repeat(64))
            )
            .is_err()
        );
    }
}
