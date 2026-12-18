//! Digest-verified asset rights inventory and release surface gate (#49).
//!
//! Enforces three distinct boundaries:
//! 1. Source-tree inventory: zero committed ROMs, weights, or firmware; exact
//!    SHA-256 coverage of `docs/screens/*.png`, `docs/audio/*.wav`, and every
//!    file under `test/` listed in `test/sealed-manifest.tsv` (hashing raw
//!    bytes only without ever inspecting or printing sealed item text).
//! 2. Independent-homebrew notice and trademark hygiene in `README.md` and
//!    `LICENSE` (no legacy `5a22lm` disclaimer, no Nintendo affiliation claim,
//!    source-only default release posture).
//! 3. Fail-closed license/teacher policy and release-surface validation,
//!    backed by planted negative-control self-tests in scratch space.

use crate::audit;
use crate::scratch::Scratch;
use crate::sfc;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Read;
use std::path::Path;

const TEXT_CAP: usize = 2 * 1024 * 1024;
const SEALED_MANIFEST: &str = "test/sealed-manifest.tsv";
const SCREEN_MANIFEST: &str = "docs/screenshot-sha256.txt";
const AUDIO_MANIFEST: &str = "docs/audio-sha256.txt";

pub(crate) const RIGHTS_TSV_HEADER: &str =
    "source\trevision\tsha256\tlicense\tteacher\tteacher_license\tteacher_rev\trole\trom_eligible\tshare_alike\tobligations\tattribution";

/// License classification under the repository #49 / #153 / #171 rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LicenseClass {
    /// Permissive or project-authored license cleared for ROM data and
    /// candidate release manifests (subject to recorded attribution/notices).
    PermissiveRomSafe,
    /// Share-alike or open-weight research mix (e.g. Wikipedia CC BY-SA / GFDL,
    /// CDLA-Sharing-1.0, OpenMDW-1.1). Never ships inside a ROM; weights
    /// trained on it remain host experiments blocked pending owner decision #171.
    ShareAlikeHostOnly,
    /// Disallowed for both ROMs and model publication (NC, ND, GPL/LGPL/AGPL,
    /// restricted research audio/models, proprietary, or unknown/unlisted).
    Forbidden,
}

/// One structured row in a `#49` rights manifest (`RIGHTS.tsv`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightsRow {
    pub source: String,
    pub revision: String,
    pub sha256: String,
    pub license: String,
    pub teacher: String,
    pub teacher_license: String,
    pub teacher_rev: String,
    pub role: String,
    pub rom_eligible: bool,
    pub share_alike: bool,
    pub obligations: String,
    pub attribution: String,
}

/// Classify a license identifier fail-closed.
pub(crate) fn classify_license(raw: &str) -> LicenseClass {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return LicenseClass::Forbidden;
    }
    let upper = trimmed.to_ascii_uppercase();
    // Explicit denylist takes precedence over any substring coincidence.
    for blocked in [
        "NC",
        "ND",
        "GPL",
        "LGPL",
        "AGPL",
        "SSPL",
        "JSUT",
        "ESPEAK",
        "MBROLA",
        "LLAMA",
        "GEMMA",
        "PROPRIETARY",
        "UNKNOWN",
        "ALL RIGHTS RESERVED",
        "COMMERCIAL-ONLY",
        "NONCOMMERCIAL",
    ] {
        if contains_token(&upper, blocked) {
            return LicenseClass::Forbidden;
        }
    }
    match upper.as_str() {
        "APACHE-2.0"
        | "CC0-1.0"
        | "CC0"
        | "MIT"
        | "BSD-2-CLAUSE"
        | "BSD-3-CLAUSE"
        | "ISC"
        | "UNLICENSE"
        | "CC-BY-4.0"
        | "PROJECT-AUTHORED-APACHE-2.0"
        | "CMUDICT-PERMISSIVE-NOTICE" => LicenseClass::PermissiveRomSafe,
        "CC-BY-SA-4.0"
        | "CC-BY-SA-3.0"
        | "GFDL"
        | "CC-BY-SA-4.0+GFDL"
        | "CC-BY-SA-4.0+GFDL+OPENMDW-1.1"
        | "CDLA-SHARING-1.0"
        | "OPENMDW-1.1" => LicenseClass::ShareAlikeHostOnly,
        _ => LicenseClass::Forbidden,
    }
}

fn contains_token(haystack_upper: &str, token_upper: &str) -> bool {
    if token_upper.contains(' ') || token_upper.contains('-') {
        return haystack_upper.contains(token_upper);
    }
    haystack_upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token_upper)
}

/// Validate a teacher specification under #153 / model-program section 11:
/// either no external teacher (`none` / project-owned rule rubric) or an
/// Apache-2.0 open-weight teacher pinned to an exact non-empty revision.
pub(crate) fn validate_teacher(
    teacher: &str,
    teacher_license: &str,
    teacher_rev: &str,
) -> Result<(), String> {
    let t = teacher.trim();
    let tl = teacher_license.trim();
    let tr = teacher_rev.trim();
    if t.is_empty() || tl.is_empty() || tr.is_empty() {
        return Err("teacher, teacher_license, and teacher_rev must be non-empty".into());
    }
    let t_upper = t.to_ascii_uppercase();
    for blocked in ["LLAMA", "GEMMA", "OPENAI", "ANTHROPIC", "CLAUDE", "GPT-4", "GEMINI-API"] {
        if t_upper.contains(blocked) {
            return Err(format!("disallowed teacher source {t:?} (matched {blocked})"));
        }
    }
    if t.eq_ignore_ascii_case("none") {
        if !matches!(tl.to_ascii_lowercase().as_str(), "n/a" | "none") {
            return Err(format!("teacher=none requires teacher_license=n/a, got {tl:?}"));
        }
        return Ok(());
    }
    if t.starts_with("owned-") || t.starts_with("project-") {
        if !tl.eq_ignore_ascii_case("Apache-2.0") {
            return Err(format!(
                "project-owned teacher {t:?} must carry Apache-2.0 license, got {tl:?}"
            ));
        }
        return Ok(());
    }
    if !tl.eq_ignore_ascii_case("Apache-2.0") {
        return Err(format!(
            "external teacher {t:?} must be Apache-2.0 at an exact revision, got license {tl:?}"
        ));
    }
    if matches!(tr.to_ascii_lowercase().as_str(), "latest" | "main" | "unknown" | "n/a" | "-") {
        return Err(format!(
            "external teacher {t:?} requires a pinned revision, got {tr:?}"
        ));
    }
    Ok(())
}

/// Render rights rows to canonical TSV (`RIGHTS.tsv`).
pub(crate) fn format_rights_tsv(rows: &[RightsRow]) -> String {
    let mut out = String::from(RIGHTS_TSV_HEADER);
    out.push('\n');
    for r in rows {
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.source,
            r.revision,
            r.sha256,
            r.license,
            r.teacher,
            r.teacher_license,
            r.teacher_rev,
            r.role,
            if r.rom_eligible { "yes" } else { "no" },
            if r.share_alike { "yes" } else { "no" },
            r.obligations,
            r.attribution,
        )
        .unwrap();
    }
    out
}

/// Parse and validate a `RIGHTS.tsv` document fail-closed.
///
/// When `allow_share_alike_host` is `false` (the public release gate), any row
/// with `LicenseClass::ShareAlikeHostOnly` or `share_alike=yes` is rejected as
/// blocked pending owner decision `#171`.
pub(crate) fn parse_and_validate_rights_tsv(
    text: &str,
    allow_share_alike_host: bool,
) -> Result<Vec<RightsRow>, String> {
    let mut lines = text.lines();
    let header = lines.next().ok_or("empty RIGHTS.tsv")?;
    if header != RIGHTS_TSV_HEADER {
        return Err(format!(
            "RIGHTS.tsv header mismatch: expected {RIGHTS_TSV_HEADER:?}, got {header:?}"
        ));
    }
    let mut rows = Vec::new();
    for (idx, line) in lines.enumerate() {
        let lineno = idx + 2;
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 12 {
            return Err(format!(
                "RIGHTS.tsv line {lineno}: expected 12 tab-separated columns, got {}",
                cols.len()
            ));
        }
        let source = cols[0].trim();
        let revision = cols[1].trim();
        let sha256 = cols[2].trim();
        let license = cols[3].trim();
        let teacher = cols[4].trim();
        let teacher_license = cols[5].trim();
        let teacher_rev = cols[6].trim();
        let role = cols[7].trim();
        let rom_eligible = parse_yes_no(cols[8], "rom_eligible", lineno)?;
        let share_alike = parse_yes_no(cols[9], "share_alike", lineno)?;
        let obligations = cols[10].trim();
        let attribution = cols[11].trim();

        if source.is_empty() || revision.is_empty() || role.is_empty() {
            return Err(format!("RIGHTS.tsv line {lineno}: empty source, revision, or role"));
        }
        if !is_sha256_hex(sha256) {
            return Err(format!(
                "RIGHTS.tsv line {lineno}: invalid sha256 {sha256:?} for source {source:?}"
            ));
        }
        let class = classify_license(license);
        match class {
            LicenseClass::Forbidden => {
                return Err(format!(
                    "RIGHTS.tsv line {lineno}: forbidden or unrecognized license {license:?} for {source:?}"
                ));
            }
            LicenseClass::ShareAlikeHostOnly => {
                if rom_eligible {
                    return Err(format!(
                        "RIGHTS.tsv line {lineno}: share-alike source {source:?} ({license}) cannot be rom_eligible=yes"
                    ));
                }
                if !share_alike {
                    return Err(format!(
                        "RIGHTS.tsv line {lineno}: share-alike source {source:?} ({license}) must set share_alike=yes"
                    ));
                }
                if !allow_share_alike_host {
                    return Err(format!(
                        "RIGHTS.tsv line {lineno}: share-alike source {source:?} ({license}) is blocked from public release pending owner decision #171"
                    ));
                }
            }
            LicenseClass::PermissiveRomSafe => {
                if share_alike && !allow_share_alike_host {
                    return Err(format!(
                        "RIGHTS.tsv line {lineno}: source {source:?} flagged share_alike=yes is blocked pending owner decision #171"
                    ));
                }
            }
        }
        validate_teacher(teacher, teacher_license, teacher_rev)
            .map_err(|e| format!("RIGHTS.tsv line {lineno}: {e}"))?;
        if obligations.is_empty() || attribution.is_empty() {
            return Err(format!(
                "RIGHTS.tsv line {lineno}: obligations and attribution must be explicitly recorded for {source:?}"
            ));
        }

        rows.push(RightsRow {
            source: source.to_string(),
            revision: revision.to_string(),
            sha256: sha256.to_string(),
            license: license.to_string(),
            teacher: teacher.to_string(),
            teacher_license: teacher_license.to_string(),
            teacher_rev: teacher_rev.to_string(),
            role: role.to_string(),
            rom_eligible,
            share_alike,
            obligations: obligations.to_string(),
            attribution: attribution.to_string(),
        });
    }
    if rows.is_empty() {
        return Err("RIGHTS.tsv contains zero source entries".into());
    }
    Ok(rows)
}

fn parse_yes_no(val: &str, name: &str, lineno: usize) -> Result<bool, String> {
    match val.trim() {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => Err(format!(
            "RIGHTS.tsv line {lineno}: {name} must be 'yes' or 'no', got {other:?}"
        )),
    }
}

pub(crate) fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Stream-hash any regular non-symlink file in bounded memory without reading
/// or displaying its text contents (required for `test/sealed/*`).
pub(crate) fn sha256_stream_file(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("stat {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("symlink rejected in rights audit: {}", path.display()));
    }
    if !meta.file_type().is_file() {
        return Err(format!("non-regular file rejected in rights audit: {}", path.display()));
    }
    let mut file = sfc::open_regular(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(sfc::format_sha256(&hash.finalize().into()))
}

/// Verify the independent-homebrew notice and trademark posture in README text.
pub(crate) fn check_homebrew_notice(readme: &str) -> Result<(), String> {
    let lower = readme.to_ascii_lowercase();
    if lower.contains("5a22lm") {
        return Err("README disclaimer still contains stale '5a22lm' name".into());
    }
    for required in [
        "tokens4snes",
        "independent homebrew",
        "not affiliated with, sponsored by, endorsed by",
        "licensed by nintendo",
        "source only",
        "snes and super famicom",
    ] {
        if !lower.contains(required) {
            return Err(format!(
                "README missing required independent-homebrew notice phrase: {required:?}"
            ));
        }
    }
    Ok(())
}

/// Audit `test/sealed-manifest.tsv` against every tracked file under `test/`.
/// Raw bytes of sealed files are streamed only into SHA-256 and never inspected.
fn check_test_manifest(repo: &Path, visible_files: &[String]) -> Result<usize, String> {
    let manifest_path = repo.join(SEALED_MANIFEST);
    let raw = sfc::read_capped(&manifest_path, TEXT_CAP)?;
    let text = String::from_utf8(raw)
        .map_err(|_| format!("{SEALED_MANIFEST} is not valid UTF-8"))?;

    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| format!("{SEALED_MANIFEST} is empty"))?;
    if header != "path\trole\tmodel_family\tsplit_rule\titems\tsha256\tlicense\tnotes" {
        return Err(format!("{SEALED_MANIFEST} unexpected header: {header:?}"));
    }

    let mut listed: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (idx, line) in lines.enumerate() {
        let lineno = idx + 2;
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 8 {
            return Err(format!(
                "{SEALED_MANIFEST} line {lineno}: expected 8 columns, got {}",
                cols.len()
            ));
        }
        let rel = cols[0].trim();
        let digest = cols[5].trim();
        let license = cols[6].trim();
        if !rel.starts_with("test/") || rel.contains("..") {
            return Err(format!("{SEALED_MANIFEST} line {lineno}: invalid path {rel:?}"));
        }
        if !is_sha256_hex(digest) {
            return Err(format!(
                "{SEALED_MANIFEST} line {lineno}: invalid sha256 {digest:?} for {rel}"
            ));
        }
        if classify_license(license) != LicenseClass::PermissiveRomSafe {
            return Err(format!(
                "{SEALED_MANIFEST} line {lineno}: disallowed test fixture license {license:?} for {rel}"
            ));
        }
        if listed
            .insert(rel.to_string(), (digest.to_string(), license.to_string()))
            .is_some()
        {
            return Err(format!("{SEALED_MANIFEST} line {lineno}: duplicate entry {rel}"));
        }
    }

    let mut disk_test_files: BTreeSet<String> = BTreeSet::new();
    for rel in visible_files {
        if rel.starts_with("test/") && rel != SEALED_MANIFEST {
            disk_test_files.insert(rel.clone());
        }
    }

    for rel in &disk_test_files {
        if !listed.contains_key(rel) {
            return Err(format!(
                "unlisted test dataset/fixture outside {SEALED_MANIFEST}: {rel}"
            ));
        }
    }
    for (rel, (expected_sha, _lic)) in &listed {
        if !disk_test_files.contains(rel) {
            return Err(format!(
                "missing file referenced by {SEALED_MANIFEST}: {rel}"
            ));
        }
        let actual = sha256_stream_file(&repo.join(rel))?;
        if actual != *expected_sha {
            return Err(format!(
                "SHA-256 mismatch for {rel} against {SEALED_MANIFEST}: expected {expected_sha}, got {actual}"
            ));
        }
    }
    Ok(listed.len())
}

/// Audit a published media directory (`docs/screens/` or `docs/audio/`) against
/// its SHA-256 inventory file.
fn check_media_inventory(
    repo: &Path,
    visible_files: &[String],
    dir_prefix: &str,
    ext: &str,
    manifest_rel: &str,
) -> Result<usize, String> {
    let mut assets: Vec<&String> = visible_files
        .iter()
        .filter(|rel| rel.starts_with(dir_prefix))
        .collect();
    assets.sort_unstable();
    let mut expected_map = BTreeMap::new();
    let raw = sfc::read_capped(&repo.join(manifest_rel), TEXT_CAP)?;
    let text = String::from_utf8(raw)
        .map_err(|_| format!("{manifest_rel} is not valid UTF-8"))?;
    for (idx, line) in text.lines().enumerate() {
        let lineno = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let Some((digest, rel)) = line.split_once("  ") else {
            return Err(format!("{manifest_rel} line {lineno}: expected '<sha256>  <path>'"));
        };
        if !is_sha256_hex(digest) {
            return Err(format!("{manifest_rel} line {lineno}: invalid digest {digest:?}"));
        }
        if expected_map.insert(rel.to_string(), digest.to_string()).is_some() {
            return Err(format!("{manifest_rel} line {lineno}: duplicate entry {rel}"));
        }
    }
    for rel in &assets {
        let path = repo.join(rel);
        if path.extension().and_then(|e| e.to_str()) != Some(ext) {
            return Err(format!("unexpected non-.{ext} asset in {dir_prefix}: {rel}"));
        }
        let Some(expected_sha) = expected_map.get(*rel) else {
            return Err(format!("unlisted media asset outside {manifest_rel}: {rel}"));
        };
        let actual = sha256_stream_file(&path)?;
        if actual != *expected_sha {
            return Err(format!(
                "SHA-256 mismatch for {rel}: expected {expected_sha}, got {actual}"
            ));
        }
    }
    for rel in expected_map.keys() {
        if !assets.contains(&rel) {
            return Err(format!("missing media asset listed in {manifest_rel}: {rel}"));
        }
    }
    Ok(assets.len())
}

/// Validate a candidate source-only release directory fail-closed:
/// rejects any ROM, weight, binary, symlink, missing file, or unlisted extra.
pub(crate) fn validate_source_release_dir(
    dir: &Path,
    expected_files: &BTreeSet<String>,
) -> Result<usize, String> {
    let mut found = BTreeSet::new();
    walk_rel(dir, dir, &mut found)?;
    for rel in &found {
        let ext = audit::extension_key(rel);
        if audit::forbidden_tracked(rel) || matches!(ext.as_str(), "py" | "t4spkg" | "srm") {
            return Err(format!(
                "source-only release surface forbids binary/ROM/weight attachment: {rel}"
            ));
        }
        if !expected_files.contains(rel) {
            return Err(format!(
                "unlisted extra asset blocked from release surface: {rel}"
            ));
        }
    }
    for rel in expected_files {
        if !found.contains(rel) {
            return Err(format!("missing expected release file: {rel}"));
        }
    }
    Ok(found.len())
}

pub(crate) fn walk_rel(root: &Path, cur: &Path, out: &mut BTreeSet<String>) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(cur)
        .map_err(|e| format!("read_dir {}: {e}", cur.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", cur.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("stat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("symlink forbidden in release surface: {}", path.display()));
        }
        if meta.is_dir() {
            walk_rel(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel);
        } else {
            return Err(format!("non-regular file forbidden: {}", path.display()));
        }
    }
    Ok(())
}

/// Run planted negative-control self-tests proving the #49 gate fails closed.
fn run_planted_self_tests() -> Result<usize, String> {
    let scratch = Scratch::new("rights-gate-planted")?;
    let base = scratch.path();

    // 1. Clean source-only candidate passes.
    let clean = base.join("clean-src");
    fs::create_dir_all(clean.join("src")).map_err(|e| e.to_string())?;
    let clean_readme = "Tokens4SNES is independent homebrew and is not affiliated with, sponsored by, endorsed by or licensed by Nintendo. Releases are source only. SNES and Super Famicom name the compatibility targets.";
    fs::write(clean.join("README.md"), clean_readme).map_err(|e| e.to_string())?;
    fs::write(clean.join("LICENSE"), "Apache License\nVersion 2.0").map_err(|e| e.to_string())?;
    fs::write(clean.join("src/boot.s"), "; original 65816\n").map_err(|e| e.to_string())?;
    let expected: BTreeSet<String> = ["LICENSE", "README.md", "src/boot.s"]
        .into_iter()
        .map(str::to_string)
        .collect();
    validate_source_release_dir(&clean, &expected)?;
    check_homebrew_notice(clean_readme)?;

    // 2. Planted unlisted dummy asset is rejected.
    let unlisted = base.join("unlisted-dummy");
    fs::create_dir_all(unlisted.join("src")).map_err(|e| e.to_string())?;
    fs::write(unlisted.join("README.md"), clean_readme).map_err(|e| e.to_string())?;
    fs::write(unlisted.join("LICENSE"), "Apache License\nVersion 2.0").map_err(|e| e.to_string())?;
    fs::write(unlisted.join("src/boot.s"), "; original\n").map_err(|e| e.to_string())?;
    fs::write(unlisted.join("dummy-unlisted.txt"), "surprise").map_err(|e| e.to_string())?;
    if validate_source_release_dir(&unlisted, &expected).is_ok() {
        return Err("planted unlisted dummy asset was accepted".into());
    }

    // 3. Planted stray .sfc ROM and .bin weight attachments are rejected.
    let stray_rom = base.join("stray-rom");
    fs::create_dir_all(&stray_rom).map_err(|e| e.to_string())?;
    fs::write(stray_rom.join("game.sfc"), b"FAKE-ROM").map_err(|e| e.to_string())?;
    let mut with_rom = BTreeSet::new();
    with_rom.insert("game.sfc".to_string());
    if validate_source_release_dir(&stray_rom, &with_rom).is_ok() {
        return Err("planted .sfc ROM attachment was accepted in source-only release".into());
    }
    let stray_bin = base.join("stray-bin");
    fs::create_dir_all(&stray_bin).map_err(|e| e.to_string())?;
    fs::write(stray_bin.join("weights.bin"), b"WEIGHTS").map_err(|e| e.to_string())?;
    let mut with_bin = BTreeSet::new();
    with_bin.insert("weights.bin".to_string());
    if validate_source_release_dir(&stray_bin, &with_bin).is_ok() {
        return Err("planted .bin weight attachment was accepted in source-only release".into());
    }

    // 4. Planted forbidden licenses (NC, ND, GPL, JSUT, Llama, unknown) are rejected.
    for bad_lic in [
        "CC-BY-NC-4.0",
        "CC-BY-ND-4.0",
        "GPL-3.0-only",
        "LGPL-2.1",
        "AGPL-3.0",
        "JSUT-Research-NC",
        "Llama-3-Community",
        "Gemma-Terms",
        "Unknown",
        "",
    ] {
        if classify_license(bad_lic) != LicenseClass::Forbidden {
            return Err(format!("planted forbidden license {bad_lic:?} was not rejected"));
        }
    }

    // 5. Planted share-alike source is blocked from public release until #171.
    let sa_row = RightsRow {
        source: "pre-mix1-wikipedia".into(),
        revision: "2026-12-01".into(),
        sha256: sfc::sha256_hex(b"pre-mix1-sample"),
        license: "CC-BY-SA-4.0+GFDL".into(),
        teacher: "none".into(),
        teacher_license: "n/a".into(),
        teacher_rev: "n/a".into(),
        role: "pretrain-host-experiment".into(),
        rom_eligible: false,
        share_alike: true,
        obligations: "attribution; share-alike decision #171".into(),
        attribution: "Wikipedia contributors".into(),
    };
    let sa_tsv = format_rights_tsv(&[sa_row]);
    if parse_and_validate_rights_tsv(&sa_tsv, false).is_ok() {
        return Err("planted share-alike source passed public release gate without #171".into());
    }
    parse_and_validate_rights_tsv(&sa_tsv, true)?;

    // 6. Planted stale 5a22lm disclaimer and missing homebrew notice are rejected.
    let stale_readme = "5a22lm is independent homebrew and is not affiliated with, sponsored by, endorsed by or licensed by Nintendo. Releases are source only. SNES and Super Famicom name the compatibility targets.";
    if check_homebrew_notice(stale_readme).is_ok() {
        return Err("planted stale 5a22lm README disclaimer was accepted".into());
    }
    if check_homebrew_notice("Tokens4SNES ROM pack").is_ok() {
        return Err("planted README missing independent-homebrew notice was accepted".into());
    }

    Ok(6)
}

// Screens, enlarged derivatives and audio have separate review paths. A
// second copy elsewhere in the tree must not silently bypass the inventory.
fn media_path_checked(rel: &str) -> bool {
    let allowed = match audit::extension_key(rel).as_str() {
        "png" => &["docs/screens/", "docs/previews/"][..],
        "wav" => &["docs/audio/"][..],
        "jpg" | "jpeg" | "gif" | "webp" | "avif" | "mp3" | "ogg" | "flac" | "mp4" | "webm" => return false,
        _ => return true,
    };
    allowed.iter().any(|base| rel.strip_prefix(base)
        .is_some_and(|file| !file.contains(['/', '\\']) && !file.is_empty()))
}

/// Entry point for `tokens4snes-cli rights-check` (wired into `ci host`).
pub(crate) fn check_repo(repo: &Path) -> Result<String, String> {
    let files = audit::git_visible(repo)?;
    let mut forbidden = Vec::new();
    for rel in &files {
        let ext = audit::extension_key(rel);
        if audit::forbidden_tracked(rel) || ext == "py" {
            forbidden.push(rel.clone());
        }
        if !media_path_checked(rel) {
            return Err(format!("media outside the reviewed inventory: {rel}"));
        }
    }
    if !forbidden.is_empty() {
        return Err(format!(
            "rights-check found forbidden tracked binaries/files: {}",
            forbidden.join(", ")
        ));
    }

    let license_bytes = sfc::read_capped(&repo.join("LICENSE"), TEXT_CAP)?;
    let license_text = String::from_utf8(license_bytes)
        .map_err(|_| "LICENSE is not valid UTF-8".to_string())?;
    if !license_text.contains("Apache License") || !license_text.contains("Version 2.0") {
        return Err("LICENSE file does not contain Apache License Version 2.0".into());
    }

    let readme_bytes = sfc::read_capped(&repo.join("README.md"), TEXT_CAP)?;
    let readme_text = String::from_utf8(readme_bytes)
        .map_err(|_| "README.md is not valid UTF-8".to_string())?;
    check_homebrew_notice(&readme_text)?;

    let screens = check_media_inventory(repo, &files, "docs/screens/", "png", SCREEN_MANIFEST)?;
    let previews = crate::previews::run(repo, &[])?;
    let audio = check_media_inventory(repo, &files, "docs/audio/", "wav", AUDIO_MANIFEST)?;
    let tests = check_test_manifest(repo, &files)?;
    let planted = run_planted_self_tests()?;

    Ok(format!(
        "rights-check OK: {} visible files (0 forbidden binaries), {} screens, {} wavs, {} test/sealed manifest digests verified, Apache-2.0 + independent-homebrew notice verified, {}/{} planted violation controls rejected. {previews}",
        files.len(),
        screens,
        audio,
        tests,
        planted,
        planted
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misplaced_media_cannot_bypass_review_by_changing_case_or_folder() {
        for allowed in ["docs/screens/menu.png", "docs/previews/menu.png", "docs/audio/note.wav", "docs/notes.md"] {
            assert!(media_path_checked(allowed));
        }
        for blocked in ["docs/menu.PNG", "docs/screens/extra/menu.png", "test/note.WAV", "docs/screens/clip.mp4", "docs/audio/card.png", "art/a.GiF", "art/song.ogg"] {
            assert!(!media_path_checked(blocked), "{blocked}");
        }
    }

    #[test]
    fn license_allowlist_and_denylist_are_fail_closed() {
        assert_eq!(classify_license("Apache-2.0"), LicenseClass::PermissiveRomSafe);
        assert_eq!(classify_license("CC0-1.0"), LicenseClass::PermissiveRomSafe);
        assert_eq!(classify_license("MIT"), LicenseClass::PermissiveRomSafe);
        assert_eq!(classify_license("CC-BY-4.0"), LicenseClass::PermissiveRomSafe);
        assert_eq!(
            classify_license("CC-BY-SA-4.0+GFDL"),
            LicenseClass::ShareAlikeHostOnly
        );
        assert_eq!(classify_license("CDLA-Sharing-1.0"), LicenseClass::ShareAlikeHostOnly);
        assert_eq!(classify_license("CC-BY-NC-4.0"), LicenseClass::Forbidden);
        assert_eq!(classify_license("GPL-3.0"), LicenseClass::Forbidden);
        assert_eq!(classify_license("JSUT"), LicenseClass::Forbidden);
        assert_eq!(classify_license("Custom-Unreviewed"), LicenseClass::Forbidden);
    }

    #[test]
    fn teacher_validation_requires_apache2_pinned_or_owned() {
        assert!(validate_teacher("none", "n/a", "n/a").is_ok());
        assert!(validate_teacher("owned-witness-rubric-v1", "Apache-2.0", "v1").is_ok());
        assert!(validate_teacher("Qwen3-30B-A3B", "Apache-2.0", "rev-2026-04-01").is_ok());
        assert!(validate_teacher("Qwen3-30B-A3B", "Apache-2.0", "latest").is_err());
        assert!(validate_teacher("Llama-3-8B", "Apache-2.0", "rev-1").is_err());
        assert!(validate_teacher("OpenModel-X", "CC-BY-NC-4.0", "rev-1").is_err());
    }

    #[test]
    fn planted_self_tests_pass() {
        assert_eq!(run_planted_self_tests().unwrap(), 6);
    }
}
