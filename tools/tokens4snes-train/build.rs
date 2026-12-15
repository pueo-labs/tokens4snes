use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=T4S_TRAINER_REVISION");
    let git_head = Path::new("../../.git/HEAD");
    if git_head.is_file() {
        println!("cargo:rerun-if-changed=../../.git/HEAD");
        if let Ok(head) = std::fs::read_to_string(git_head)
            && let Some(ref_path) = head.trim().strip_prefix("ref: ")
        {
            let target = Path::new("../../.git").join(ref_path);
            if target.is_file() {
                println!("cargo:rerun-if-changed={}", target.display());
            }
        }
    }
    let rev = std::env::var("T4S_TRAINER_REVISION")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(git_revision)
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=T4S_TRAINER_REVISION={rev}");
}

fn git_revision() -> Option<String> {
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let dirty = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .is_some_and(|o| o.status.success() && !o.stdout.is_empty());
    Some(if dirty { format!("{sha}-dirty") } else { sha })
}
