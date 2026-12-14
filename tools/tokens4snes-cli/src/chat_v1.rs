//! Opt-in cartridge build for the pinned scratch-trained conversation model.

use crate::{convert, projection, rombuild, scratch::Scratch, sfc};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// Set to the release checkpoint digest once that checkpoint is frozen.
const CHAT_MODEL_SHA256: Option<&str> = None;
const DEFAULT_POSITIONS: u16 = 64;
const DEFAULT_ROM: &str = "build/chat-v1.sfc";
const DEFAULT_MODEL: &str = "models/chat-v1.bin";

type ChatImage = (Vec<u8>, PathBuf, String, u16);

fn options(args: &[String]) -> Result<BTreeMap<&str, &str>, String> {
    let checking = match args.first().map(String::as_str) {
        Some("build") => false,
        Some("chat-check") => true,
        _ => return Err("expected build --target chat or chat-check".into()),
    };
    let mut opts = BTreeMap::new();
    let mut args = args.iter().skip(1).map(String::as_str);
    while let Some(flag) = args.next() {
        let value = match flag {
            "--slowrom" | "--json" => "",
            "--force" if !checking => "",
            "--model" | "--model-sha256" | "--count" | "--repo-root" => value(&mut args, flag)?,
            "--core" | "--capture" | "--request" if checking => value(&mut args, flag)?,
            "--target" | "--out" if !checking => value(&mut args, flag)?,
            _ => return Err(format!("unexpected chat option {flag}")),
        };
        if opts.insert(flag, value).is_some() {
            return Err(format!("duplicate chat option {flag}"));
        }
    }
    if opts.get("--target").is_some_and(|&target| target != "chat") {
        return Err("--target must be chat".into());
    }
    if opts
        .get("--out")
        .is_some_and(|out| Path::new(out).extension().and_then(|s| s.to_str()) != Some("sfc"))
    {
        return Err("chat output must end in .sfc".into());
    }
    Ok(opts)
}

fn value<'a>(args: &mut impl Iterator<Item = &'a str>, flag: &str) -> Result<&'a str, String> {
    args.next()
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn positions(value: Option<&str>) -> Result<u16, String> {
    value.map_or(Ok(DEFAULT_POSITIONS), |s| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u16>().ok())
            .flatten()
            .filter(|n| (18..=256).contains(n))
            .ok_or_else(|| "--count expects an integer from 18 through 256".into())
    })
}

fn expected_digest(pinned: Option<&str>, requested: Option<&str>) -> Result<String, String> {
    let expected = pinned
        .or(requested)
        .ok_or("chat requires --model-sha256 until its checkpoint is pinned")?;
    if expected.len() != 64
        || !expected
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("chat requires a full lowercase SHA-256 digest".into());
    }
    if requested.is_some_and(|digest| digest != expected) {
        return Err("--model-sha256 differs from the pinned chat checkpoint".into());
    }
    if expected == sfc::EXPECTED_MODEL_SHA256 {
        return Err(
            "chat requires the conversation checkpoint and rejects the lineage checkpoint".into(),
        );
    }
    Ok(expected.to_owned())
}

pub(crate) fn verify_image(
    repo: &Path,
    args: &[String],
    tables: &Path,
) -> Result<ChatImage, String> {
    let opts = options(args)?;
    let count = positions(opts.get("--count").copied())?;
    let digest = expected_digest(CHAT_MODEL_SHA256, opts.get("--model-sha256").copied())?;
    let model = opts
        .get("--model")
        .map_or_else(|| repo.join(DEFAULT_MODEL), PathBuf::from);
    let tokenizer = repo.join("models/tok512.bin");
    let receipt = convert::convert_candidate(&model, &tokenizer, tables, &digest)?;
    let fast = !opts.contains_key("--slowrom");
    let rom = projection::chat_image(repo, tables, fast, count)?;
    sfc::preflight(&rom)?;
    Ok((rom, model, receipt.model_sha256, count))
}

pub(crate) fn image(repo: &Path, args: &[String]) -> Result<ChatImage, String> {
    let tables = Scratch::new("chat-v1-tables")?;
    verify_image(repo, args, tables.path())
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let (rom, model, digest, count) = image(repo, args)?;
    let out = crate::flag_path(args, "--out").unwrap_or_else(|| repo.join(DEFAULT_ROM));
    rombuild::publish_file(&out, &rom, args.iter().any(|arg| arg == "--force"))?;
    let mapping = if args.iter().any(|arg| arg == "--slowrom") {
        "SlowROM"
    } else {
        "FastROM"
    };
    Ok(format!(
        "{}: {} bytes, {mapping}, {count} positions, SHA-256 {}\nmodel {} SHA-256 {digest}\ntokenizer SHA-256 {}",
        out.display(),
        rom.len(),
        sfc::sha256_hex(&rom),
        model.display(),
        sfc::EXPECTED_TOK_SHA256,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn rejects_missing_truncated_wrong_and_lineage_digests() {
        let pin = "1".repeat(64);
        let other = "2".repeat(64);
        assert!(expected_digest(None, None).is_err());
        assert!(expected_digest(None, Some("a123")).is_err());
        assert!(expected_digest(None, Some(&"A".repeat(64))).is_err());
        assert!(expected_digest(None, Some(&"g".repeat(64))).is_err());
        assert!(expected_digest(None, Some(sfc::EXPECTED_MODEL_SHA256)).is_err());
        assert!(expected_digest(Some(&pin), Some(&other)).is_err());
        assert_eq!(expected_digest(None, Some(&other)).unwrap(), other);
        assert_eq!(expected_digest(Some(&pin), None).unwrap(), pin);
        assert_eq!(expected_digest(Some(&pin), Some(&pin)).unwrap(), pin);
    }

    #[test]
    fn positions_accept_only_the_native_budget() {
        assert_eq!(positions(None).unwrap(), 64);
        assert_eq!(positions(Some("18")).unwrap(), 18);
        assert_eq!(positions(Some("256")).unwrap(), 256);
        for invalid in ["", "17", "257", "1e2", "+64", "-18", "65536"] {
            assert!(positions(Some(invalid)).is_err(), "{invalid}");
        }
    }

    #[test]
    fn chat_check_and_build_have_separate_strict_flags() {
        let flags = args(&[
            "build",
            "--target",
            "chat",
            "--slowrom",
            "--out",
            "my chat.sfc",
        ]);
        let opts = options(&flags).unwrap();
        assert!(opts.contains_key("--slowrom"));
        assert_eq!(opts["--out"], "my chat.sfc");
        for malformed in [
            &["build", "--target", "terminal"][..],
            &["build", "--out", "file.bin"],
            &["build", "--model", "--slowrom"],
            &["build", "--model", "one", "--model", "two"],
            &["build", "--allow-custom-hashes"],
            &["build", "--tokenizer", "alternate"],
            &["build", "--core", "core.dll"],
            &["chat-check", "--out", "file.sfc"],
            &["chat-check", "--force"],
        ] {
            assert!(options(&args(malformed)).is_err(), "{malformed:?}");
        }
        let check = args(&[
            "chat-check",
            "--core",
            "core.dll",
            "--capture",
            "screen.png",
        ]);
        assert!(options(&check).is_ok());
    }
}
