//! Opt-in cartridge build for the pinned scratch-trained conversation model.

use crate::{convert, projection, rombuild, scratch::Scratch, sfc};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// Final scratch checkpoints in the order given in docs/models/chat-v1.md.
// Explicit digests select a replay. They never authorize unrelated weights.
const CHECKPOINTS: &[&str] = &[
    "08b258323fdadbf72b13541a520121ff2fd6c785b5b42d1d60c6237bec6a2b5d",
    "1d304ace27c31a5d134dbde1baefa26cbb502c7b9197072fe0444a0c3ede41ae",
    "c0466529e8d37fe09770116aa816cc68726df8537861782a82497ccfdb998d38",
    "aabd6ed55f61c8e86df15efd77bda24f337663f58f2dac65cfe3cde1b5ee7d66",
];
pub(crate) const DEFAULT_CHECKPOINT: &str = CHECKPOINTS[3];
const DEFAULT_POSITIONS: u16 = 64;
const DEFAULT_ROM: &str = "build/chat-v1.sfc";
const DEFAULT_MODEL: &str = "models/chat-v1.bin";

type ChatImage = (Vec<u8>, PathBuf, String, u16);

fn options(args: &[String]) -> Result<BTreeMap<&str, &str>, String> {
    let mode = match args.first().map(String::as_str) {
        Some(mode @ ("build" | "chat-check" | "chat-eval" | "quick-check" | "cast-check")) => mode,
        _ => {
            return Err(
                "expected build --target chat, chat-check, chat-eval, quick-check or cast-check"
                    .into(),
            );
        }
    };
    let mut opts = BTreeMap::new();
    let mut args = args.iter().skip(1).map(String::as_str);
    while let Some(flag) = args.next() {
        let value = match flag {
            "--slowrom" | "--json" => "",
            "--quick" if !matches!(mode, "quick-check" | "cast-check") => "",
            "--cast" if mode == "build" => "",
            "--prefix-miss" if mode == "chat-check" => "",
            "--force" if mode == "build" => "",
            "--show" if mode == "chat-eval" => "",
            "--probes" | "--core" if mode == "chat-eval" => value(&mut args, flag)?,
            "--core" | "--capture" if mode == "cast-check" => value(&mut args, flag)?,
            "--card-probes" if mode == "quick-check" => value(&mut args, flag)?,
            "--model" | "--model-sha256" | "--count" | "--repo-root" => value(&mut args, flag)?,
            "--core" | "--capture" | "--request"
                if matches!(mode, "chat-check" | "quick-check") =>
            {
                value(&mut args, flag)?
            }
            "--target" | "--out" if mode == "build" => value(&mut args, flag)?,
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
    if opts.contains_key("--card-probes")
        && (opts.contains_key("--request") || opts.contains_key("--capture"))
    {
        return Err("card probes cannot be combined with a single request or capture".into());
    }
    if opts.contains_key("--prefix-miss") && !opts.contains_key("--quick") {
        return Err("--prefix-miss requires chat-check --quick".into());
    }
    if (matches!(mode, "quick-check" | "cast-check")
        || opts.contains_key("--quick")
        || opts.contains_key("--cast"))
        && positions(opts.get("--count").copied())? < 40
    {
        return Err("quick mode requires 40 to 256 total positions for the full keyboard".into());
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

fn expected_digest(requested: Option<&str>) -> Result<&'static str, String> {
    let expected = requested.unwrap_or(DEFAULT_CHECKPOINT);
    CHECKPOINTS
        .iter()
        .copied()
        .find(|&sha| sha == expected)
        .ok_or_else(|| {
            "chat requires a pinned scratch checkpoint from docs/models/chat-v1.md".into()
        })
}

pub(crate) fn verify_image(
    repo: &Path,
    args: &[String],
    tables: &Path,
) -> Result<ChatImage, String> {
    let opts = options(args)?;
    let count = positions(opts.get("--count").copied())?;
    let digest = expected_digest(opts.get("--model-sha256").copied())?;
    let model = opts
        .get("--model")
        .map_or_else(|| repo.join(DEFAULT_MODEL), PathBuf::from);
    let tokenizer = repo.join("models/tok512.bin");
    let receipt = convert::convert_candidate(&model, &tokenizer, tables, digest)?;
    let fast = !opts.contains_key("--slowrom");
    let cast = opts.contains_key("--cast") || args[0] == "cast-check";
    let quick = cast || opts.contains_key("--quick") || args[0] == "quick-check";
    let rom = projection::chat_image(repo, tables, fast, count, quick, cast)?;
    sfc::preflight(&rom)?;
    Ok((rom, model, receipt.model_sha256, count))
}

pub(crate) fn image(repo: &Path, args: &[String]) -> Result<ChatImage, String> {
    let tables = Scratch::new("chat-v1-tables")?;
    verify_image(repo, args, tables.path())
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let (rom, model, digest, count) = image(repo, args)?;
    let default = if args.iter().any(|s| s == "--cast") {
        "build/chat-cast.sfc"
    } else if args.iter().any(|s| s == "--quick") {
        "build/chat-quick.sfc"
    } else {
        DEFAULT_ROM
    };
    let out = crate::flag_path(args, "--out").unwrap_or_else(|| repo.join(default));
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
    fn only_pinned_scratch_digests_are_valid() {
        for invalid in [
            "",
            "a123",
            &"A".repeat(64),
            &"g".repeat(64),
            &"2".repeat(64),
            sfc::EXPECTED_MODEL_SHA256,
        ] {
            assert!(expected_digest(Some(invalid)).is_err());
        }
        let mut seen = std::collections::HashSet::new();
        for &sha in CHECKPOINTS {
            assert!(seen.insert(sha));
            assert_eq!(sha.len(), 64);
            assert!(
                sha.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
            assert_eq!(expected_digest(Some(sha)).unwrap(), sha);
        }
        assert_eq!(expected_digest(None).unwrap(), DEFAULT_CHECKPOINT);
    }

    #[test]
    fn missing_or_substituted_chat_model_never_falls_back_or_writes_a_rom() {
        let scratch = Scratch::new("chat-reject").unwrap();
        let repo = scratch.path();
        std::fs::create_dir(repo.join("models")).unwrap();
        std::fs::write(repo.join("models/stories260K.bin"), b"unrelated").unwrap();
        std::fs::write(repo.join("models/tok512.bin"), b"tokenizer").unwrap();
        let cmd = args(&["build", "--target", "chat"]);
        let err = build(repo, &cmd).unwrap_err();
        assert!(err.contains("chat-v1.bin"), "{err}");
        assert!(!repo.join(DEFAULT_ROM).exists());
        let wrong = b"wrong checkpoint";
        std::fs::write(repo.join(DEFAULT_MODEL), wrong).unwrap();
        let err = build(repo, &cmd).unwrap_err();
        assert!(err.contains("model SHA-256 mismatch"), "{err}");
        let mut with_digest = cmd;
        with_digest.extend(["--model-sha256".to_owned(), sfc::sha256_hex(wrong)]);
        let err = build(repo, &with_digest).unwrap_err();
        assert!(err.contains("pinned scratch checkpoint"), "{err}");
        assert!(!repo.join(DEFAULT_ROM).exists());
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
            &["chat-check", "--show"],
            &["chat-check", "--prefix-miss"],
            &["chat-check", "--cast"],
            &["chat-eval", "--cast"],
            &["quick-check", "--cast"],
            &["cast-check", "--cast"],
            &["cast-check", "--quick"],
            &["cast-check", "--count", "39"],
            &["cast-check", "--request", "HEY"],
            &["cast-check", "--capture"],
            &["build", "--cast", "--count", "39"],
            &["build", "--cast", "--cast"],
            &["chat-eval", "--quick", "--prefix-miss"],
            &["build", "--quick", "--prefix-miss"],
            &["build", "--quick", "--count", "39"],
            &["quick-check", "--count", "18"],
            &["quick-check", "--quick"],
            &["quick-check", "--card-probes", "a", "--request", "HEY"],
            &["quick-check", "--card-probes", "a", "--capture", "shot.png"],
            &["chat-eval", "--card-probes", "a"],
            &["chat-eval", "--core"],
            &["chat-eval", "--request", "hey"],
            &["chat-eval", "--probes"],
            &["chat-eval", "--show", "--show"],
            &["chat-eval", "--model-sha256"],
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
        assert!(options(&args(&["chat-check", "--quick", "--prefix-miss"])).is_ok());
        assert!(options(&args(&["build", "--target", "chat", "--cast"])).is_ok());
        assert!(
            options(&args(&[
                "cast-check",
                "--core",
                "core.dll",
                "--capture",
                "cast.png"
            ]))
            .is_ok()
        );
        assert!(options(&args(&["quick-check", "--count", "40"])).is_ok());
        assert!(options(&args(&["chat-eval", "--core", "core.dll"])).is_ok());
        assert!(options(&args(&["chat-eval", "--show", "--probes", "my.tsv"])).is_ok());
    }
}
