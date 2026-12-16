//! Pinned toolchain and libretro core fetch, build and SHA-256 verification.
use crate::scratch::Scratch;
use crate::sfc;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const CC65_REPO: &str = "https://github.com/cc65/cc65.git";
pub(crate) const CC65_COMMIT: &str = "555282497c3ecf8b313d87d5973093af19c35bd5";
pub(crate) const SNES9X_REPO: &str = "https://github.com/snes9xgit/snes9x.git";
pub(crate) const SNES9X_COMMIT: &str = "921f9f7b83660eb44ad263022a57a4a029057c37";
pub(crate) const SNES9X_REF: &str = "1.63";
pub(crate) const MESEN_REPO: &str = "https://github.com/libretro/Mesen-S.git";
pub(crate) const MESEN_COMMIT: &str = "9e4fdeb9b336470bc96beb8765b2e79c86a2da1e";

pub(super) fn run(args: &[String]) -> Result<String, String> {
    let cc65_dir = crate::flag_path(args, "--cc65-dir");
    let snes9x = crate::flag_path(args, "--snes9x");
    let mesen_s = crate::flag_path(args, "--mesen-s");
    if cc65_dir.is_none() && snes9x.is_none() && mesen_s.is_none() {
        return Err(
            "ci fetch requires at least one of --cc65-dir <dir>, --snes9x <path>, --mesen-s <path>"
                .into(),
        );
    }
    let jobs = super::runner::parse_jobs(args)?;
    let ca65_sha = crate::flag_value(args, "--ca65-sha256");
    let ld65_sha = crate::flag_value(args, "--ld65-sha256");
    let snes9x_sha = crate::flag_value(args, "--snes9x-sha256");
    let mesen_sha = crate::flag_value(args, "--mesen-s-sha256");

    let mut lines = Vec::new();
    if let Some(dir) = cc65_dir {
        lines.extend(ensure_cc65(
            &dir,
            jobs,
            ca65_sha.as_deref(),
            ld65_sha.as_deref(),
        )?);
    }
    if let Some(path) = snes9x {
        lines.push(ensure_libretro(
            "snes9x",
            SNES9X_REPO,
            SNES9X_COMMIT,
            Some(SNES9X_REF),
            "libretro",
            "snes9x_libretro.so",
            &path,
            jobs,
            snes9x_sha.as_deref(),
        )?);
    }
    if let Some(path) = mesen_s {
        lines.push(ensure_libretro(
            "mesen-s",
            MESEN_REPO,
            MESEN_COMMIT,
            None,
            "Libretro",
            "mesen-s_libretro.so",
            &path,
            jobs,
            mesen_sha.as_deref(),
        )?);
    }
    Ok(lines.join("\n"))
}

fn ensure_cc65(
    dir: &Path,
    jobs: usize,
    ca65_expected: Option<&str>,
    ld65_expected: Option<&str>,
) -> Result<Vec<String>, String> {
    let ca65_dst = dir.join(format!("ca65{}", std::env::consts::EXE_SUFFIX));
    let ld65_dst = dir.join(format!("ld65{}", std::env::consts::EXE_SUFFIX));
    let status = if ca65_dst.is_file() && ld65_dst.is_file() {
        "cached".to_string()
    } else if !cfg!(target_os = "linux") {
        return Err(format!(
            "ci fetch builds ca65 and ld65 with GNU make on Linux. Install cc65 V2.19 on PATH, or place the executables in {}. Pin {CC65_COMMIT}.",
            dir.display()
        ));
    } else {
        let scratch = Scratch::new("fetch-cc65")?;
        let src = scratch.path().join("cc65");
        fetch_pinned_git(CC65_REPO, CC65_COMMIT, None, &src)?;
        run_make(&src, jobs, &["ca65", "ld65"])?;
        install_binary(&src.join("bin/ca65"), &ca65_dst)?;
        install_binary(&src.join("bin/ld65"), &ld65_dst)?;
        format!("built {CC65_COMMIT}")
    };
    let ca65_hash = hash_and_verify("ca65", &ca65_dst, ca65_expected)?;
    let ld65_hash = hash_and_verify("ld65", &ld65_dst, ld65_expected)?;
    Ok(vec![
        format!("ca65 {} sha256={ca65_hash} ({status})", ca65_dst.display()),
        format!("ld65 {} sha256={ld65_hash} ({status})", ld65_dst.display()),
    ])
}

#[allow(clippy::too_many_arguments)]
fn ensure_libretro(
    label: &str,
    repo_url: &str,
    commit: &str,
    ref_hint: Option<&str>,
    make_subdir: &str,
    built_name: &str,
    dst: &Path,
    jobs: usize,
    expected_sha: Option<&str>,
) -> Result<String, String> {
    let status = if dst.is_file() {
        "cached".to_string()
    } else if !cfg!(target_os = "linux") {
        return Err(format!(
            "ci fetch builds the {label} libretro core with GNU make on Linux. Pass an existing library at {}. Pin {commit}.",
            dst.display()
        ));
    } else {
        let scratch = Scratch::new(&format!("fetch-{label}"))?;
        let src = scratch.path().join(label);
        fetch_pinned_git(repo_url, commit, ref_hint, &src)?;
        let build_dir = src.join(make_subdir);
        run_make(&build_dir, jobs, &[])?;
        install_binary(&build_dir.join(built_name), dst)?;
        format!("built {commit}")
    };
    let hash = hash_and_verify(label, dst, expected_sha)?;
    Ok(format!("{label} {} sha256={hash} ({status})", dst.display()))
}

fn fetch_pinned_git(
    repo_url: &str,
    commit: &str,
    ref_hint: Option<&str>,
    dest: &Path,
) -> Result<(), String> {
    run_cmd("git", None, &["init", "-q", &dest.display().to_string()])?;
    let fetch_ref = ref_hint.unwrap_or(commit);
    let fetched = run_cmd(
        "git",
        Some(dest),
        &["fetch", "--depth", "1", repo_url, fetch_ref],
    );
    if fetched.is_err() && ref_hint.is_some() {
        run_cmd("git", Some(dest), &["fetch", "--depth", "1", repo_url, commit])?;
    } else {
        fetched?;
    }
    run_cmd("git", Some(dest), &["checkout", "--detach", "FETCH_HEAD"])?;
    let actual = run_cmd("git", Some(dest), &["rev-parse", "HEAD"])?;
    verify_commit(repo_url, commit, actual.trim())
}

fn verify_commit(label: &str, expected: &str, actual: &str) -> Result<(), String> {
    if actual != expected {
        return Err(format!(
            "{label}: pinned commit mismatch (expected {expected}, got {actual})"
        ));
    }
    Ok(())
}

fn run_make(dir: &Path, jobs: usize, targets: &[&str]) -> Result<(), String> {
    let mut args = vec![
        "-C".to_string(),
        dir.display().to_string(),
        format!("-j{jobs}"),
    ];
    for target in targets {
        args.push((*target).to_string());
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_cmd("make", None, &arg_refs)?;
    Ok(())
}

fn install_binary(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let staged = staged_path(dst);
    fs::copy(src, &staged)
        .map_err(|e| format!("copy {} to {}: {e}", src.display(), staged.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", staged.display()))?;
    }
    fs::rename(&staged, dst)
        .map_err(|e| format!("install {}: {e}", dst.display()))?;
    Ok(())
}

fn staged_path(dst: &Path) -> PathBuf {
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "binary".into());
    dst.with_file_name(format!(".{name}.staging-{}", std::process::id()))
}

pub(crate) fn sha256_file(path: &Path) -> Result<String, String> {
    if fs::symlink_metadata(path)
        .map_err(|e| format!("stat {}: {e}", path.display()))?
        .is_symlink()
    {
        return Err(format!("refusing to hash symlink: {}", path.display()));
    }
    let mut file = sfc::open_regular(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16384];
    loop {
        let count = file
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if count == 0 {
            break;
        }
        hasher.update(&buf[..count]);
    }
    Ok(sfc::format_sha256(&hasher.finalize().into()))
}

fn hash_and_verify(label: &str, path: &Path, expected: Option<&str>) -> Result<String, String> {
    let actual = sha256_file(path)?;
    if let Some(want) = expected {
        verify_sha256(label, path, want, &actual)?;
    }
    Ok(actual)
}

fn verify_sha256(label: &str, path: &Path, expected: &str, actual: &str) -> Result<(), String> {
    if !expected.eq_ignore_ascii_case(actual) {
        return Err(format!(
            "{label} SHA-256 mismatch for {}\n  expected: {expected}\n  actual:   {actual}",
            path.display()
        ));
    }
    Ok(())
}

fn run_cmd(program: &str, cwd: Option<&Path>, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(args);
    let output = cmd
        .output()
        .map_err(|e| format!("run {program} {:?}: {e}", args))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(format!(
            "{program} {} failed ({})\nstdout: {stdout}\nstderr: {stderr}",
            args.join(" "),
            output.status
        ));
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_and_digest_checks_fail_closed() {
        verify_commit("cc65", CC65_COMMIT, CC65_COMMIT).unwrap();
        let err = verify_commit("cc65", CC65_COMMIT, "0".repeat(40).as_str()).unwrap_err();
        assert!(err.contains("pinned commit mismatch"), "{err}");

        let tmp = Scratch::new("fetch-hash").unwrap();
        let file = tmp.path().join("core.bin");
        fs::write(&file, b"pinned-core").unwrap();
        let digest = sha256_file(&file).unwrap();
        hash_and_verify("core", &file, Some(&digest)).unwrap();
        let mut wrong = digest.clone();
        let flip = if wrong.starts_with('0') { "1" } else { "0" };
        wrong.replace_range(0..1, flip);
        let err = hash_and_verify("core", &file, Some(&wrong)).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
    }

    #[test]
    fn fetch_requires_at_least_one_target() {
        let args = vec!["ci".into(), "fetch".into()];
        let err = run(&args).unwrap_err();
        assert!(err.contains("--cc65-dir"), "{err}");
    }
}
