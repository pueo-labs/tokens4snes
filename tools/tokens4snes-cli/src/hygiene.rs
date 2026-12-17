//! Repository policy checks. The scanner sees tracked files and untracked
//! files that git is not ignoring, so a failure shows up before the commit.

use std::path::Path;

use crate::audit::forbidden_tracked;

const TEXT_EXT: &[&str] = &[
    "md", "s", "inc", "spcasm", "cfg", "rs", "toml", "yml", "yaml", "txt", "json",
];
const TEXT_CAP: usize = 2 * 1024 * 1024;

pub fn run_hygiene(repo: &Path) -> Result<String, String> {
    let files = crate::audit::git_visible(repo)?;
    let mut errors = Vec::new();
    for (directory, extension, manifest) in [
        ("docs/screens/", "png", "docs/screenshot-sha256.txt"),
        ("docs/audio/", "wav", "docs/audio-sha256.txt"),
    ] {
        if let Err(reason) = check_media(repo, &files, directory, extension, manifest) {
            errors.push(reason);
        }
    }
    for rel in &files {
        let ext = crate::audit::extension_key(rel);
        if forbidden_tracked(rel) || ext == "py" {
            errors.push(format!("forbidden tracked file: {rel}"));
            continue;
        }
        if !TEXT_EXT.contains(&ext.as_str()) {
            continue;
        }
        let full = repo.join(rel);
        // Classify before opening. A symlink would be followed by the read,
        // a fifo would block, and an oversize file used to be skipped, which
        // hid an em dash or a cancel-in-progress line past the cap.
        if let Err(reason) = text_file_reason(&full) {
            errors.push(format!("{reason}: {rel}"));
            continue;
        }
        let bytes = match crate::sfc::read_capped(&full, TEXT_CAP) {
            Ok(bytes) => bytes,
            Err(err) => {
                errors.push(format!("read {rel}: {err}"));
                continue;
            }
        };
        let text = match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(_) => {
                errors.push(format!("text file is not UTF-8: {rel}"));
                continue;
            }
        };
        errors.extend(policy_hits(rel, &text));
    }
    if !errors.is_empty() {
        return Err(format!("hygiene failed:\n  {}", errors.join("\n  ")));
    }
    Ok(format!("hygiene passed ({} files)", files.len()))
}

/// Match the published inventory against every visible file in its directory.
fn check_media(repo: &Path, files: &[String], directory: &str, extension: &str, manifest: &str) -> Result<(), String> {
    let mut assets: Vec<_> = files
        .iter()
        .filter(|rel| rel.starts_with(directory))
        .collect();
    assets.sort_unstable();
    let mut actual = String::new();
    for rel in assets {
        let path = repo.join(rel);
        if path.extension().and_then(|ext| ext.to_str()) != Some(extension) {
            return Err(format!("unexpected {extension} asset: {rel}"));
        }
        let digest = if extension == "png" {
            text_file_reason(&path).map_err(|reason| format!("{rel}: {reason}"))?;
            crate::sfc::sha256_hex(&crate::sfc::read_capped(&path, TEXT_CAP)?)
        } else {
            // A recording can be longer than a text file. Hash it in bounded memory.
            use sha2::{Digest, Sha256};
            if std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?.is_symlink() {
                return Err(format!("published recording is a symlink: {rel}"));
            }
            let mut file = crate::sfc::open_regular(&path)?;
            let mut hash = Sha256::new();
            use std::io::Read;
            let mut buffer = [0u8; 16384];
            loop {
                let count = file.read(&mut buffer).map_err(|e| format!("read {rel}: {e}"))?;
                if count == 0 { break; }
                hash.update(&buffer[..count]);
            }
            crate::sfc::format_sha256(&hash.finalize().into())
        };
        use std::fmt::Write;
        writeln!(actual, "{digest}  {rel}").unwrap();
    }
    if actual.is_empty() && !files.iter().any(|rel| rel == manifest) {
        return Ok(());
    }
    let path = repo.join(manifest);
    text_file_reason(&path).map_err(|reason| format!("{manifest}: {reason}"))?;
    if actual.as_bytes() != crate::sfc::read_capped(&path, TEXT_CAP)? {
        return Err(format!(
            "published {extension} inventory differs from {manifest}"
        ));
    }
    Ok(())
}

pub fn policy_hits(rel: &str, content: &str) -> Vec<String> {
    let mut errors = Vec::new();
    if content.contains('\u{2014}') {
        errors.push(format!("em dash in {rel}"));
    }
    if content.contains('\u{2013}') {
        errors.push(format!("en dash in {rel}"));
    }
    if content.chars().any(is_emoji) {
        errors.push(format!("emoji in {rel}"));
    }
    if rel.starts_with(".github/workflows/") {
        if workflow_cancels(content) {
            errors.push(format!("cancel-in-progress in {rel}"));
        }
        if content.contains("self-hosted") {
            errors.push(format!("self-hosted runner in {rel}"));
        }
    }
    errors
}

/// Why this path must not be opened. `Ok(())` means it is a regular file
/// inside the read cap.
fn text_file_reason(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("tracked text file is missing ({e})"))?;
    if meta.file_type().is_symlink() {
        return Err("tracked text file is a symlink".to_string());
    }
    if !meta.file_type().is_file() {
        return Err("tracked text file is not a regular file".to_string());
    }
    if meta.len() > TEXT_CAP as u64 {
        return Err(format!("tracked text file is over the {TEXT_CAP} byte cap"));
    }
    Ok(())
}

/// YAML 1.1 reads yes, on, y, and true as booleans. Any of those turns
/// `cancel-in-progress` on, with or without a space after the colon.
fn workflow_cancels(content: &str) -> bool {
    content.lines().any(line_cancels)
}

fn line_cancels(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let Some(idx) = lower.find("cancel-in-progress") else {
        return false;
    };
    let after = lower[idx + "cancel-in-progress".len()..].trim_start();
    let Some(rest) = after.strip_prefix(':') else {
        return false;
    };
    let token = rest
        .trim()
        .trim_start_matches(['"', '\''])
        .split_whitespace()
        .next()
        .unwrap_or("");
    let token = token.trim_end_matches([',', '"', '\'']);
    matches!(token, "y" | "yes" | "true" | "on")
}

fn is_emoji(ch: char) -> bool {
    let cp = ch as u32;
    (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0xFE00..=0xFE0F).contains(&cp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_screens_require_an_exact_inventory() {
        let root = crate::scratch::Scratch::new("screen-inventory").unwrap();
        let root = root.path();
        std::fs::create_dir_all(root.join("docs/screens")).unwrap();
        let first = "docs/screens/first.png".to_owned();
        let list = "docs/screenshot-sha256.txt".to_owned();
        std::fs::write(root.join(&first), b"frame").unwrap();
        let line = format!("{}  {first}\n", crate::sfc::sha256_hex(b"frame"));
        std::fs::write(root.join(&list), line).unwrap();
        let check_screens = |root: &Path, files: &[String]| check_media(root, files, "docs/screens/", "png", "docs/screenshot-sha256.txt");
        let mut files = vec![first.clone(), list];
        assert!(check_screens(root, &files).is_ok());
        std::fs::write(root.join(&first), b"changed").unwrap();
        assert!(check_screens(root, &files).is_err());
        std::fs::write(root.join(&first), b"frame").unwrap();
        let second = "docs/screens/unlisted.png".to_owned();
        std::fs::write(root.join(&second), b"extra").unwrap();
        files.push(second);
        assert!(check_screens(root, &files).is_err());
        files.remove(0);
        files.pop();
        assert!(check_screens(root, &files).is_err());
    }

    #[test]
    fn audio_inventory_hashes_the_whole_recording() {
        let temp = crate::scratch::Scratch::new("audio-inventory").unwrap();
        let root = temp.path();
        let path = "docs/audio/willow.wav";
        let manifest = "docs/audio-sha256.txt";
        std::fs::create_dir_all(root.join("docs/audio")).unwrap();
        let mut samples = vec![0u8; TEXT_CAP + 5];
        std::fs::write(root.join(path), &samples).unwrap();
        std::fs::write(root.join(manifest), format!("{}  {path}\n", crate::sfc::sha256_hex(&samples))).unwrap();
        let files = vec![path.to_string(), manifest.to_string()];
        let verify = || check_media(root, &files, "docs/audio/", "wav", manifest);
        verify().unwrap();
        *samples.last_mut().unwrap() = 1;
        std::fs::write(root.join(path), samples).unwrap();
        assert!(verify().unwrap_err().contains("inventory differs"));
    }

    #[test]
    fn policy_catches_the_writing_rules_and_the_runner_rules() {
        assert!(policy_hits("docs/a.md", "fine prose").is_empty());
        assert!(!policy_hits("docs/a.md", "a \u{2014} b").is_empty());
        assert!(!policy_hits("docs/a.md", "a \u{2013} b").is_empty());
        assert!(!policy_hits("README.md", "ship it \u{1F680}").is_empty());
        assert!(!policy_hits(".github/workflows/ci.yml", "cancel-in-progress: true").is_empty());
        assert!(!policy_hits(".github/workflows/ci.yml", "runs-on: self-hosted").is_empty());
        assert!(policy_hits("docs/a.md", "self-hosted is a word here").is_empty());
    }

    #[test]
    fn a_yaml_true_cannot_hide_cancel_in_progress() {
        let wf = ".github/workflows/ci.yml";
        for line in [
            "cancel-in-progress: true",
            "cancel-in-progress:true",
            "cancel-in-progress: True",
            "cancel-in-progress: yes",
            "cancel-in-progress: YES",
            "cancel-in-progress: on",
            "cancel-in-progress: y",
            "cancel-in-progress: \"true\"",
            "  cancel-in-progress: true",
        ] {
            assert!(!policy_hits(wf, line).is_empty(), "{line}");
        }
        assert!(policy_hits(wf, "cancel-in-progress: false").is_empty());
        assert!(policy_hits(wf, "cancel-in-progress: off").is_empty());
        assert!(policy_hits("docs/a.md", "cancel-in-progress: yes").is_empty());
    }

    #[test]
    fn an_oversize_text_file_is_rejected_and_a_small_dash_still_fails() {
        let scratch_dir = crate::scratch::Scratch::new("hyg").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let init = std::process::Command::new("git")
            .arg("init")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(init.status.success());
        let big = dir.join("big.md");
        {
            let mut file = std::fs::File::create(&big).unwrap();
            use std::io::Write;
            file.write_all("\u{2014}".as_bytes()).unwrap();
            file.set_len((TEXT_CAP as u64) + 1).unwrap();
        }
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("byte cap"), "{err}");
        assert!(!err.contains("em dash"), "{err}");
        std::fs::remove_file(&big).unwrap();
        std::fs::write(dir.join("note.md"), "a \u{2014} b").unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("em dash"), "{err}");
        std::fs::remove_file(dir.join("note.md")).unwrap();
        assert!(run_hygiene(&dir).is_ok());
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn a_text_symlink_or_fifo_is_rejected_without_opening() {
        let scratch_dir = crate::scratch::Scratch::new("hyg-link").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let init = std::process::Command::new("git")
            .arg("init")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(init.status.success());
        let link = dir.join("note.md");
        std::os::unix::fs::symlink("/no/such/tokens4snes-hygiene-target", &link).unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        assert!(!err.contains("No such file"), "{err}");
        std::fs::remove_file(&link).unwrap();
        // Git does not list an untracked fifo. A cached path whose worktree
        // inode was replaced with one is still listed, and opening it blocks.
        let tracked = dir.join("pipe.md");
        std::fs::write(&tracked, b"plain\n").unwrap();
        let added = std::process::Command::new("git")
            .args(["add", "pipe.md"])
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(added.success());
        std::fs::remove_file(&tracked).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&tracked)
            .status()
            .unwrap();
        assert!(made.success());
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
        std::fs::remove_file(&tracked).unwrap();
        let removed = std::process::Command::new("git")
            .args(["rm", "-f", "--cached", "-q", "pipe.md"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            removed.status.success(),
            "{}",
            String::from_utf8_lossy(&removed.stderr)
        );
        assert!(run_hygiene(&dir).is_ok());
    }

    #[test]
    fn a_trailing_space_cannot_hide_a_weight_or_a_dash() {
        let scratch_dir = crate::scratch::Scratch::new("hyg-sp").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let init = std::process::Command::new("git")
            .arg("init")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(init.status.success());
        std::fs::write(dir.join("weights.bin "), [0_u8, 1, 2]).unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("forbidden"), "{err}");
        std::fs::remove_file(dir.join("weights.bin ")).unwrap();
        std::fs::write(dir.join("note.md "), "a \u{2014} b").unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("em dash"), "{err}");
        std::fs::remove_file(dir.join("note.md ")).unwrap();
        assert!(run_hygiene(&dir).is_ok());
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn a_newline_in_the_name_cannot_hide_a_dash_or_a_weight() {
        let scratch_dir = crate::scratch::Scratch::new("hyg-nl").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let init = std::process::Command::new("git")
            .arg("init")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(init.status.success());
        let dash_name = "part\nnote.md";
        std::fs::write(dir.join(dash_name), "a \u{2014} b").unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("em dash"), "{err}");
        std::fs::remove_file(dir.join(dash_name)).unwrap();
        // A newline after the suffix must still count as that suffix.
        let weight_name = "weights.bin\n";
        std::fs::write(dir.join(weight_name), [0_u8, 1, 2]).unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("forbidden"), "{err}");
        std::fs::remove_file(dir.join(weight_name)).unwrap();
        let py_name = "script.py\n";
        std::fs::write(dir.join(py_name), b"print(1)\n").unwrap();
        let err = run_hygiene(&dir).unwrap_err();
        assert!(err.contains("forbidden"), "{err}");
        std::fs::remove_file(dir.join(py_name)).unwrap();
        use std::os::unix::ffi::OsStrExt;
        let odd = std::ffi::OsStr::from_bytes(b"bad\xff.md");
        match std::fs::write(dir.join(odd), b"x") {
            Ok(()) => {
                let err = run_hygiene(&dir).unwrap_err();
                assert!(err.contains("not UTF-8"), "{err}");
                std::fs::remove_file(dir.join(odd)).unwrap();
            }
            // Darwin EILSEQ. APFS refuses a non-UTF-8 name, so the file cannot hide anything.
            Err(err) if err.raw_os_error() == Some(92) => {}
            Err(err) => panic!("create non-UTF-8 name: {err}"),
        }
        assert!(run_hygiene(&dir).is_ok());
    }
}
