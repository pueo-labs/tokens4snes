//! Cross-document receipt freshness and duplicated-digest verification (#100).
use super::check_rom_row;
use crate::read_capped;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

struct GuideRomBinding {
    file: &'static str,
    marker: &'static str,
    scene: &'static str,
    core: &'static str,
}

struct GuideScreenBinding {
    file: &'static str,
    marker: &'static str,
    asset: &'static str,
}

const GUIDE_ROM_BINDINGS: &[GuideRomBinding] = &[
    GuideRomBinding {
        file: "docs/comet-dispatch.md",
        marker: "The authored ROM SHA-256 is",
        scene: "comet-dispatch",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/ferry-chest.md",
        marker: "Mesen-S and Snes9x passed the same stock ROM, SHA256 ",
        scene: "ferry-chest",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/turtle.md",
        marker: "The 32 KiB ROM has SHA-256",
        scene: "turtle-dive",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/watch-check.md",
        marker: "| TURTLE ROM | ",
        scene: "turtle-dive",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/watch-check.md",
        marker: "| A Good Measure ROM | ",
        scene: "measure-yard",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/good-measure.md",
        marker: "The cartridge is a 256 KiB (2 Mbit) SlowROM LoROM with no SRAM:",
        scene: "measure-yard",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/good-measure.md",
        marker: "The 32 KiB composition cartridge has SHA-256",
        scene: "measure-cadence",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/afterimage-sessions.md",
        marker: "Both cores replay ROM SHA-256 ",
        scene: "afterimage-sessions",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/pulse-deck.md",
        marker: "Both emulators executed ROM SHA256 ",
        scene: "pulse-deck",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/pulse-deck.md",
        marker: "on the 32 KiB cartridge with SHA-256 ",
        scene: "pulse-glass-echo",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/pulse-deck.md",
        marker: "the 590-field replay of ROM ",
        scene: "pulse-jam",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/voice-and-portrait.md",
        marker: "Snes9x and Mesen-S ran ROM SHA256 ",
        scene: "voice-workshop",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/model-lab.md",
        marker: "The Snes9x screenshot shows `lamp at the wharf` on ROM ",
        scene: "wharf-lantern",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/model-lab.md",
        marker: "The screenshot is from Snes9x on stock LoROM ",
        scene: "gatehouse",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/model-lab.md",
        marker: "The sailboat turntable ROM has SHA-256",
        scene: "picture-turntable",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/model-lab.md",
        marker: "The pictured cartridge has SHA-256 ",
        scene: "signal-flags",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/verification.md",
        marker: "The model-free 32 KiB LoROM (SHA-256 ",
        scene: "last-waltz",
        core: "Snes9x",
    },
    GuideRomBinding {
        file: "docs/models/chat-v1.md",
        marker: "| Quick | ",
        scene: "chat-quick",
        core: "Snes9x (local checkpoint)",
    },
    GuideRomBinding {
        file: "docs/models/chat-v1.md",
        marker: "| D (default) | `aabd6ed55f61c8e86df15efd77bda24f337663f58f2dac65cfe3cde1b5ee7d66` | ",
        scene: "chat-v1",
        core: "Snes9x (local checkpoint)",
    },
];

const GUIDE_SCREEN_BINDINGS: &[GuideScreenBinding] = &[
    GuideScreenBinding {
        file: "docs/ferry-chest.md",
        marker: "The Snes9x PNG above has SHA256 ",
        asset: "docs/screens/ferry-turntable.png",
    },
    GuideScreenBinding {
        file: "docs/ferry-chest.md",
        marker: "The Snes9x capture of the first live comparison has PNG SHA256 ",
        asset: "docs/screens/ferry-live-curator.png",
    },
    GuideScreenBinding {
        file: "docs/voice-and-portrait.md",
        marker: "20.3 ms on Mesen-S. The Snes9x screenshot above has SHA256 ",
        asset: "docs/screens/voice-workshop.png",
    },
    GuideScreenBinding {
        file: "docs/voice-and-portrait.md",
        marker: "below that threshold. The Snes9x screenshot above has SHA256 ",
        asset: "docs/screens/kana-timing.png",
    },
];

const PROVENANCE_HEADING: &str = "### Local checkpoint receipt provenance";
const PROVENANCE_HEADER: &str =
    "| Receipt | Status | Revision | Cartridge SHA256 | Watched sources | Replay command |";

// Every local checkpoint cartridge in this table links the projection engine.
// Track its common inputs even if a per-game list only mentions the caller.
const PROJECTION_SOURCES: &[&str] = &[
    "src/bench_projection.s",
    "src/projection_scale.inc",
    "src/embedding.inc",
    "src/rms64.inc",
    "src/rope64.inc",
    "src/bos_attention.inc",
    "src/bos_ff.inc",
    "src/sequence_attention.inc",
    "src/first_position.inc",
];

#[derive(Debug)]
struct ProvenanceRow {
    name: String,
    status: String,
    revision: String,
    rom_sha256: String,
    sources: Vec<String>,
    command: String,
}

pub(super) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let force_git = args.iter().any(|a| a == "--check-git-freshness");
    let verification = read_text(&repo.join("docs/verification.md"))?;
    let screenshots = parse_manifest(&read_text(&repo.join("docs/screenshot-sha256.txt"))?)?;

    let mut cache: BTreeMap<&str, String> = BTreeMap::new();
    cache.insert("docs/verification.md", verification.clone());
    for binding in GUIDE_ROM_BINDINGS {
        if !cache.contains_key(binding.file) {
            cache.insert(binding.file, read_text(&repo.join(binding.file))?);
        }
        check_guide_rom_binding(&verification, binding, &cache[binding.file])?;
    }
    for binding in GUIDE_SCREEN_BINDINGS {
        if !cache.contains_key(binding.file) {
            cache.insert(binding.file, read_text(&repo.join(binding.file))?);
        }
        check_guide_screen_binding(&screenshots, binding, &cache[binding.file])?;
    }

    let check_git = force_git || is_full_git_clone(repo);
    let rows = check_provenance_table(repo, &verification, check_git)?;
    let current = rows.iter().filter(|r| r.status == "current").count();
    let historical = rows.len() - current;
    let git_note = if check_git {
        "git freshness checked"
    } else {
        "shallow clone; git ancestor check skipped"
    };
    Ok(format!(
        "ci receipts: {} guide ROM bindings, {} guide PNG bindings, {} provenance rows ({current} current, {historical} historical; {git_note})",
        GUIDE_ROM_BINDINGS.len(),
        GUIDE_SCREEN_BINDINGS.len(),
        rows.len()
    ))
}

fn read_text(path: &Path) -> Result<String, String> {
    String::from_utf8(read_capped(path, 2 * 1024 * 1024)?)
        .map_err(|e| format!("decode {}: {e}", path.display()))
}

fn parse_manifest(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for (idx, line) in text.lines().enumerate() {
        let Some((digest, path)) = line.split_once("  ") else {
            return Err(format!("screenshot manifest line {} is malformed", idx + 1));
        };
        if !is_hex(digest, 64) {
            return Err(format!("screenshot manifest line {} has bad digest", idx + 1));
        }
        if map.insert(path.to_string(), digest.to_string()).is_some() {
            return Err(format!("duplicate screenshot manifest entry {path}"));
        }
    }
    Ok(map)
}

fn extract_backtick_digest(file: &str, marker: &str, doc: &str) -> Result<String, String> {
    let mut matches = Vec::new();
    let mut rest = doc;
    while let Some(pos) = rest.find(marker) {
        let after = &rest[pos + marker.len()..];
        let trimmed = after.trim_start_matches([' ', '\t', '\r', '\n']);
        let digest = trimmed
            .strip_prefix('`')
            .and_then(|s| s.split_once('`'))
            .map(|(h, _)| h)
            .filter(|h| is_hex(h, 64))
            .ok_or_else(|| {
                format!("{file}: missing or malformed 64-hex SHA-256 after marker {marker:?}")
            })?;
        matches.push(digest.to_string());
        rest = after;
    }
    match matches.len() {
        0 => Err(format!("{file}: missing receipt marker {marker:?}")),
        1 => Ok(matches.remove(0)),
        n => Err(format!(
            "{file}: marker {marker:?} appeared {n} times (expected 1)"
        )),
    }
}

fn check_guide_rom_binding(
    verification: &str,
    binding: &GuideRomBinding,
    doc: &str,
) -> Result<(), String> {
    let digest = extract_backtick_digest(binding.file, binding.marker, doc)?;
    check_rom_row(verification, binding.scene, binding.core, &digest).map_err(|err| {
        format!(
            "{} ({} / {}) drifted from docs/verification.md: {err}",
            binding.file, binding.scene, binding.core
        )
    })
}

fn check_guide_screen_binding(
    screenshots: &BTreeMap<String, String>,
    binding: &GuideScreenBinding,
    doc: &str,
) -> Result<(), String> {
    let digest = extract_backtick_digest(binding.file, binding.marker, doc)?;
    let expected = screenshots
        .get(binding.asset)
        .ok_or_else(|| format!("docs/screenshot-sha256.txt missing {}", binding.asset))?;
    if &digest != expected {
        return Err(format!(
            "{} ({}) drifted from docs/screenshot-sha256.txt: doc has `{digest}`, manifest has `{expected}`",
            binding.file, binding.asset
        ));
    }
    Ok(())
}

fn check_provenance_table(
    repo: &Path,
    verification: &str,
    check_git_freshness: bool,
) -> Result<Vec<ProvenanceRow>, String> {
    let section = verification
        .split_once(PROVENANCE_HEADING)
        .ok_or_else(|| format!("docs/verification.md missing {PROVENANCE_HEADING:?}"))?
        .1;
    let table = section
        .split_once(PROVENANCE_HEADER)
        .ok_or("docs/verification.md missing provenance table header")?
        .1
        .split_once("\n\n")
        .map_or(section, |(body, _)| body);

    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for line in table.lines().skip(2) {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            break;
        }
        let cols: Vec<&str> = trimmed
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if cols.len() != 6 {
            return Err(format!(
                "provenance row has {} columns (expected 6): {trimmed}",
                cols.len()
            ));
        }
        let name = cols[0].to_string();
        if name.is_empty() || !seen.insert(name.clone()) {
            return Err(format!("empty or duplicate provenance receipt {name:?}"));
        }
        let status = cols[1].to_string();
        if !matches!(status.as_str(), "current" | "pre-attention-revision") {
            return Err(format!(
                "provenance receipt {name}: invalid status {status:?}"
            ));
        }
        let revision = strip_code(cols[2])
            .filter(|r| (7..=40).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| format!("provenance receipt {name}: invalid revision {:?}", cols[2]))?
            .to_string();
        let rom_sha256 = strip_code(cols[3])
            .filter(|h| is_hex(h, 64))
            .ok_or_else(|| format!("provenance receipt {name}: invalid SHA-256 {:?}", cols[3]))?
            .to_string();
        let mut sources = Vec::new();
        for item in cols[4].split(',') {
            let path = strip_code(item.trim())
                .filter(|p| !p.is_empty() && !p.starts_with('/') && !p.contains(".."))
                .ok_or_else(|| {
                    format!("provenance receipt {name}: malformed source entry {item:?}")
                })?;
            if !repo.join(path).is_file() {
                return Err(format!(
                    "provenance receipt {name}: watched source does not exist: {path}"
                ));
            }
            sources.push(path.to_string());
        }
        if sources.is_empty() {
            return Err(format!("provenance receipt {name}: empty watched sources"));
        }
        if status == "current" {
            for &path in PROJECTION_SOURCES {
                if !repo.join(path).is_file() {
                    return Err(format!("provenance receipt {name}: missing shared input {path}"));
                }
                if !sources.iter().any(|source| source == path) {
                    sources.push(path.to_string());
                }
            }
        }
        let command = strip_code(cols[5])
            .filter(|c| !c.is_empty())
            .ok_or_else(|| format!("provenance receipt {name}: missing replay command"))?
            .to_string();
        rows.push(ProvenanceRow {
            name,
            status,
            revision,
            rom_sha256,
            sources,
            command,
        });
    }
    if rows.is_empty() {
        return Err("provenance table has zero rows".into());
    }
    if check_git_freshness {
        for row in &rows {
            if row.status == "current" {
                verify_git_freshness(repo, row)?;
            }
        }
    }
    Ok(rows)
}

fn verify_git_freshness(repo: &Path, row: &ProvenanceRow) -> Result<(), String> {
    let commit_spec = format!("{}^{{commit}}", row.revision);
    let rev = run_git(repo, &["rev-parse", "--verify", &commit_spec])
        .map_err(|e| format!("provenance receipt {}: unknown commit {}: {e}", row.name, row.revision))?;
    let mut args = vec!["log", "-n", "1", "--format=%H", "--"];
    let source_refs: Vec<&str> = row.sources.iter().map(String::as_str).collect();
    args.extend(&source_refs);
    let latest = run_git(repo, &args)?;
    if latest.is_empty() {
        return Err(format!(
            "provenance receipt {}: no git history found for watched sources {:?}",
            row.name, row.sources
        ));
    }
    let status = Command::new("git")
        .current_dir(repo)
        .args(["merge-base", "--is-ancestor", latest.trim(), rev.trim()])
        .status()
        .map_err(|e| format!("run git merge-base: {e}"))?;
    if !status.success() {
        return Err(format!(
            "local checkpoint receipt '{}' (ROM {}, command `{}`) is stale: recorded at {}, but watched sources changed in newer commit {}",
            row.name,
            &row.rom_sha256[..12],
            row.command,
            row.revision,
            latest.trim()
        ));
    }
    Ok(())
}

fn is_full_git_clone(repo: &Path) -> bool {
    run_git(repo, &["rev-parse", "--is-shallow-repository"])
        .map(|s| s.trim() == "false")
        .unwrap_or(false)
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .map_err(|e| format!("git {:?}: {e}", args))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn strip_code(s: &str) -> Option<&str> {
    s.strip_prefix('`')?.strip_suffix('`')
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::fs;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn flip_first_nibble_after(doc: &str, marker: &str) -> String {
        let pos = doc.find(marker).unwrap() + marker.len();
        let tick = doc[pos..].find('`').unwrap() + pos + 1;
        let mut out = doc.to_string();
        let next = if &out[tick..tick + 1] == "0" { "1" } else { "0" };
        out.replace_range(tick..tick + 1, next);
        out
    }

    #[test]
    fn all_guide_rom_and_screen_digests_match_and_reject_one_nibble_drift() {
        let repo = repo_root();
        let verification = read_text(&repo.join("docs/verification.md")).unwrap();
        let screenshots =
            parse_manifest(&read_text(&repo.join("docs/screenshot-sha256.txt")).unwrap()).unwrap();

        for binding in GUIDE_ROM_BINDINGS {
            let doc = read_text(&repo.join(binding.file)).unwrap();
            check_guide_rom_binding(&verification, binding, &doc).unwrap();
            let stale = flip_first_nibble_after(&doc, binding.marker);
            let err = check_guide_rom_binding(&verification, binding, &stale).unwrap_err();
            assert!(
                err.contains(binding.file) && err.contains(binding.scene),
                "{err}"
            );
        }

        for binding in GUIDE_SCREEN_BINDINGS {
            let doc = read_text(&repo.join(binding.file)).unwrap();
            check_guide_screen_binding(&screenshots, binding, &doc).unwrap();
            let stale = flip_first_nibble_after(&doc, binding.marker);
            let err = check_guide_screen_binding(&screenshots, binding, &stale).unwrap_err();
            assert!(
                err.contains(binding.file) && err.contains(binding.asset),
                "{err}"
            );
        }
    }

    #[test]
    fn provenance_table_passes_on_repo_and_rejects_stale_source_commits() {
        let repo = repo_root();
        let verification = read_text(&repo.join("docs/verification.md")).unwrap();
        let rows = check_provenance_table(&repo, &verification, is_full_git_clone(&repo)).unwrap();
        assert!(rows.len() >= 9);

        // Synthetic git repo: commit watched file at C1, verify fresh, modify at C2, verify stale.
        let scratch = Scratch::new("receipt-git").unwrap();
        let dir = scratch.path();
        run_git(dir, &["init", "-q"]).unwrap();
        run_git(dir, &["config", "user.email", "ci@example.invalid"]).unwrap();
        run_git(dir, &["config", "user.name", "CI"]).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/model.inc"), "; v1\n").unwrap();
        for path in PROJECTION_SOURCES {
            fs::write(dir.join(path), "; shared v1\n").unwrap();
        }
        run_git(dir, &["add", "src"]).unwrap();
        run_git(dir, &["commit", "-q", "-m", "initial"]).unwrap();
        let c1 = run_git(dir, &["rev-parse", "HEAD"]).unwrap();

        let rom = "a".repeat(64);
        let doc = format!(
            "{PROVENANCE_HEADING}\n\n{PROVENANCE_HEADER}\n| --- | --- | --- | --- | --- | --- |\n| synth | current | `{c1}` | `{rom}` | `src/model.inc` | `chat-check` |\n\n"
        );
        check_provenance_table(dir, &doc, true).unwrap();

        // Missing watched source must fail closed.
        let missing_doc = doc.replace("src/model.inc", "src/missing.inc");
        assert!(
            check_provenance_table(dir, &missing_doc, true)
                .unwrap_err()
                .contains("does not exist")
        );

        // Newer commit on watched source must flag receipt as stale.
        fs::write(dir.join("src/model.inc"), "; v2\n").unwrap();
        run_git(dir, &["add", "src/model.inc"]).unwrap();
        run_git(dir, &["commit", "-q", "-m", "update model"]).unwrap();
        let c2 = run_git(dir, &["rev-parse", "HEAD"]).unwrap();
        let err = check_provenance_table(dir, &doc, true).unwrap_err();
        assert!(
            err.contains("is stale") && err.contains(&c1) && err.contains(&c2),
            "{err}"
        );

        // A change to the shared RMS routine invalidates a new receipt even
        // when the game source and its explicit watch list stay unchanged.
        let updated = doc.replace(c1.trim(), c2.trim());
        check_provenance_table(dir, &updated, true).unwrap();
        fs::write(dir.join("src/rms64.inc"), "; shared v2\n").unwrap();
        run_git(dir, &["add", "src/rms64.inc"]).unwrap();
        run_git(dir, &["commit", "-q", "-m", "change shared math"]).unwrap();
        let err = check_provenance_table(dir, &updated, true).unwrap_err();
        assert!(err.contains("is stale") && err.contains(&c2), "{err}");
    }
}
