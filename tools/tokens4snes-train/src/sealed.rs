//! Sealed evaluation set manifest verification and training-data leak guard (#88).
//!
//! `test/sealed-manifest.tsv` inventories every file under `test/` with its
//! split role (`sealed`, `sealed-showcase`, `regression`, `regression-no-train`,
//! `dev`, `retired`) and pinned SHA-256. `sealed-check` verifies every digest,
//! checks that no file under `test/` is unclassified, validates structural
//! invariants for each sealed set, and optionally scans training inputs for
//! leaks. `corpus` also invokes `SealedGuard` automatically so no training input
//! matching a sealed set can enter a prepared corpus.

use crate::ckpt::sha256_hex;
use crate::flag;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[path = "../../sealed_guard.rs"]
mod guard;
pub use guard::{DEFAULT_MANIFEST, SealedGuard};
pub(crate) use guard::{ManifestEntry, load_manifest, manifest_repo_root};
use guard::normalize_text;

const OWNER_PROMPTS_SHA256: &str =
    "2df5b54fc8471da39eca195a643da109b526fd606968725bbdca6700b09adb41";

pub(crate) fn discover_manifest_path_in(
    explicit: Option<&str>,
    cwd: &Path,
    workspace: &Path,
    require_manifest: bool,
) -> Result<(Option<PathBuf>, Option<String>), String> {
    if let Some(path) = explicit {
        let p = PathBuf::from(path);
        if !p.is_file() {
            return Err(format!("sealed manifest not found: {}", p.display()));
        }
        return Ok((Some(p), None));
    }
    let cwd_path = cwd.join(DEFAULT_MANIFEST);
    if cwd_path.is_file() {
        return Ok((Some(cwd_path), None));
    }
    let workspace_path = workspace.join(DEFAULT_MANIFEST);
    if workspace_path.is_file() {
        return Ok((Some(workspace_path), None));
    }
    if require_manifest {
        return Err(format!(
            "sealed manifest not found (checked {} and {}); pass --sealed-manifest <path> or --manifest <path>",
            cwd_path.display(),
            workspace_path.display()
        ));
    }
    let notice = format!(
        "WARNING: sealed manifest not found (checked {} and {}); proceeding without sealed-set leak guard (pass --sealed-manifest <path> or --require-sealed-manifest to fail closed)",
        cwd_path.display(),
        workspace_path.display()
    );
    Ok((None, Some(notice)))
}

pub(crate) fn discover_manifest_path(
    explicit: Option<&str>,
    require_manifest: bool,
) -> Result<(Option<PathBuf>, Option<String>), String> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    discover_manifest_path_in(explicit, &cwd, &workspace, require_manifest)
}

impl SealedGuard {
    /// Discovers `test/sealed-manifest.tsv` from `--sealed-manifest`, CWD, or
    /// the workspace root. Returns a clear warning notice when absent unless
    /// `require_manifest` is true, in which case it fails closed.
    pub fn discover_with_policy(
        explicit: Option<&str>,
        require_manifest: bool,
    ) -> Result<(Option<Self>, Option<String>), String> {
        let (path, notice) = discover_manifest_path(explicit, require_manifest)?;
        match path {
            Some(p) => Ok((Some(Self::load(&p)?), None)),
            None => Ok((None, notice)),
        }
    }

    /// Testable variant of `discover_with_policy` with explicit search roots.
    #[cfg(test)]
    pub(crate) fn discover_in(
        explicit: Option<&str>,
        cwd: &Path,
        workspace: &Path,
        require_manifest: bool,
    ) -> Result<(Option<Self>, Option<String>), String> {
        let (path, notice) =
            discover_manifest_path_in(explicit, cwd, workspace, require_manifest)?;
        match path {
            Some(p) => Ok((Some(Self::load(&p)?), None)),
            None => Ok((None, notice)),
        }
    }
}

fn collect_test_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("list {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.is_dir() {
            collect_test_files(&path, root, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if rel != DEFAULT_MANIFEST {
                out.insert(rel);
            }
        }
    }
    Ok(())
}

fn is_allowed_kana_char(ch: char) -> bool {
    let cp = ch as u32;
    let is_hiragana = (0x3041..=0x3096).contains(&cp);
    let is_katakana = (0x30A1..=0x30FA).contains(&cp);
    is_hiragana
        || is_katakana
        || matches!(
            ch,
            ' ' | 'ー' | '。' | '、' | '？' | '！' | '「' | '」' | '・' | '0'..='9'
        )
}

fn verify_sealed_invariants(root: &Path, entries: &[ManifestEntry]) -> Result<(), String> {
    let by_path: BTreeMap<&str, &ManifestEntry> =
        entries.iter().map(|e| (e.path.as_str(), e)).collect();

    // 1. Owner 22-prompt showcase.
    let owner = by_path
        .get("test/painter/held-out-prompts.txt")
        .ok_or("manifest missing test/painter/held-out-prompts.txt")?;
    if owner.sha256 != OWNER_PROMPTS_SHA256 || owner.role != "sealed-showcase" {
        return Err("owner 22-prompt showcase digest or role was altered".into());
    }
    let owner_text = fs::read_to_string(root.join(&owner.path)).map_err(|e| e.to_string())?;
    let owner_count = owner_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count();
    if owner_count != 22 {
        return Err(format!("expected 22 owner showcase prompts, found {owner_count}"));
    }

    // 2. Painter caption strata (>= 1,000 captions across 4 strata).
    let cap_text =
        fs::read_to_string(root.join("test/sealed/painter-captions-v1.tsv")).map_err(|e| e.to_string())?;
    let mut strata_counts = BTreeMap::<String, usize>::new();
    let mut cap_seen = BTreeSet::new();
    for line in cap_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 5 {
            return Err("painter-captions-v1.tsv: malformed row".into());
        }
        *strata_counts.entry(cols[1].to_string()).or_insert(0) += 1;
        if !cap_seen.insert(normalize_text(cols[4])) {
            return Err(format!("painter-captions-v1.tsv: duplicate caption {:?}", cols[4]));
        }
    }
    if cap_seen.len() < 1000 {
        return Err(format!("painter-captions-v1.tsv needs >= 1000 captions, found {}", cap_seen.len()));
    }
    for req in ["seen_combo", "novel_combo", "novel_concept", "recent_unknown"] {
        if strata_counts.get(req).copied().unwrap_or(0) < 200 {
            return Err(format!("painter-captions-v1.tsv stratum {req} has < 200 items"));
        }
    }

    // 3. Shape concepts (>= 200 out-of-library + recent Wikidata CC0 concepts, zero overlap with planner::NAMES).
    let lib_names: BTreeSet<String> = crate::planner::NAMES
        .iter()
        .map(|n| n.to_ascii_lowercase())
        .collect();
    let shape_text =
        fs::read_to_string(root.join("test/sealed/shape-concepts-v1.tsv")).map_err(|e| e.to_string())?;
    let (mut ool, mut recent) = (0usize, 0usize);
    let mut concept_seen = BTreeSet::new();
    for line in shape_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return Err("shape-concepts-v1.tsv: malformed row".into());
        }
        let concept = cols[3].to_ascii_lowercase();
        if lib_names.contains(&concept) {
            return Err(format!("shape-concepts-v1.tsv overlaps library concept {concept:?}"));
        }
        if !concept_seen.insert(concept) {
            return Err(format!("shape-concepts-v1.tsv duplicate concept {:?}", cols[3]));
        }
        match cols[1] {
            "out_of_library" => ool += 1,
            "recent_wikidata_cc0" => {
                if !cols[5].starts_with('Q') {
                    return Err(format!("shape-concepts-v1.tsv missing Wikidata QID for {:?}", cols[3]));
                }
                recent += 1;
            }
            other => return Err(format!("shape-concepts-v1.tsv unknown stratum {other:?}")),
        }
    }
    if ool < 200 || recent < 20 {
        return Err(format!("shape-concepts-v1.tsv counts too low: ool={ool}, recent={recent}"));
    }

    // 4. Harbor paired-fact families (>= 60 sealed families, 2 twins each with flipped answers).
    let fact_text = fs::read_to_string(root.join("test/sealed/harbor-fact-families-v1.tsv"))
        .map_err(|e| e.to_string())?;
    let mut fam_twins = BTreeMap::<String, Vec<(String, String, String)>>::new();
    for line in fact_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return Err("harbor-fact-families-v1.tsv: malformed row".into());
        }
        fam_twins
            .entry(cols[0].to_string())
            .or_default()
            .push((cols[1].to_string(), cols[4].to_string(), cols[5].to_string()));
    }
    if fam_twins.len() < 60 {
        return Err(format!("harbor-fact-families-v1.tsv needs >= 60 families, found {}", fam_twins.len()));
    }
    for (fam, twins) in &fam_twins {
        if twins.len() != 2 || twins[0].1 == twins[1].1 || twins[0].1 != twins[1].2 {
            return Err(format!("harbor-fact-families-v1.tsv family {fam} does not form a valid swapped pair"));
        }
    }

    // 5. Recall probe (>= 500 items across 5 distance bands).
    let recall_text =
        fs::read_to_string(root.join("test/sealed/recall-probe-500-v1.tsv")).map_err(|e| e.to_string())?;
    let mut recall_bands = BTreeSet::new();
    let mut recall_count = 0usize;
    for line in recall_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 || cols[4] == cols[5] {
            return Err("recall-probe-500-v1.tsv: malformed row".into());
        }
        recall_bands.insert(cols[2].to_string());
        recall_count += 1;
    }
    if recall_count < 500 || recall_bands.len() < 5 {
        return Err(format!(
            "recall-probe-500-v1.tsv needs >= 500 items and >= 5 distance bands, found {recall_count} / {}",
            recall_bands.len()
        ));
    }

    // 6. Sealed domain text (>= 20,000 bytes).
    let domain_bytes =
        fs::read(root.join("test/sealed/domain-text-v1.txt")).map_err(|e| e.to_string())?;
    if domain_bytes.len() < 20_000 {
        return Err(format!("domain-text-v1.txt needs >= 20,000 bytes, found {}", domain_bytes.len()));
    }

    // 7. Japanese kana line families (kana-only, zero kanji, family-split).
    let ja_text =
        fs::read_to_string(root.join("test/sealed/ja-kana-families-v1.tsv")).map_err(|e| e.to_string())?;
    let mut ja_fams = BTreeSet::new();
    for (i, line) in ja_text.lines().skip(1).enumerate() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return Err(format!("ja-kana-families-v1.tsv line {}: malformed row", i + 2));
        }
        if !cols[4].chars().all(is_allowed_kana_char) {
            return Err(format!(
                "ja-kana-families-v1.tsv line {}: non-kana character in {:?}",
                i + 2,
                cols[4]
            ));
        }
        ja_fams.insert(cols[1].to_string());
    }
    if ja_fams.len() < 20 {
        return Err(format!("ja-kana-families-v1.tsv needs >= 20 families, found {}", ja_fams.len()));
    }

    // 8. Speech eval (disjoint-seed text + second-speaker timing).
    let speech_text =
        fs::read_to_string(root.join("test/sealed/speech-eval-v1.tsv")).map_err(|e| e.to_string())?;
    let (mut sp_text, mut sp_timing) = (0usize, 0usize);
    for line in speech_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 5 {
            return Err("speech-eval-v1.tsv: malformed row".into());
        }
        match cols[1] {
            "disjoint_seed_text" => sp_text += 1,
            "second_speaker_timing" => sp_timing += 1,
            other => return Err(format!("speech-eval-v1.tsv unknown stratum {other:?}")),
        }
    }
    if sp_text < 50 || sp_timing < 15 {
        return Err(format!("speech-eval-v1.tsv counts too low: text={sp_text}, timing={sp_timing}"));
    }

    // 9. Decisions eval (station_desk + counterfactual probes across domains).
    let dec_text =
        fs::read_to_string(root.join("test/sealed/decisions-eval-v1.tsv")).map_err(|e| e.to_string())?;
    let mut desk_actions = BTreeSet::new();
    let mut domains = BTreeSet::new();
    let mut dec_count = 0usize;
    for line in dec_text.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 6 {
            return Err("decisions-eval-v1.tsv: malformed row".into());
        }
        domains.insert(cols[1].to_string());
        if cols[1] == "station_desk" {
            desk_actions.insert(cols[4].to_string());
        }
        dec_count += 1;
    }
    if dec_count < 70 || desk_actions.len() < 6 || domains.len() < 5 {
        return Err(format!(
            "decisions-eval-v1.tsv incomplete: count={dec_count}, desk_actions={}, domains={}",
            desk_actions.len(),
            domains.len()
        ));
    }
    Ok(())
}

/// Verifies `test/sealed-manifest.tsv`: all digests match, every file under
/// `test/` is classified, all sealed invariants hold, and no `dev` or
/// `regression` file overlaps any sealed item.
pub fn verify_manifest(manifest_path: &Path) -> Result<String, String> {
    let entries = load_manifest(manifest_path)?;
    let root = manifest_repo_root(manifest_path);
    let mut manifest_paths = BTreeSet::new();
    let (mut sealed_n, mut reg_n, mut dev_n) = (0usize, 0usize, 0usize);
    for entry in &entries {
        let full = root.join(&entry.path);
        let bytes = fs::read(&full)
            .map_err(|e| format!("missing or unreadable {}: {e}", entry.path))?;
        let actual = sha256_hex(&bytes);
        if actual != entry.sha256 {
            return Err(format!(
                "{}: SHA-256 mismatch (manifest {} != actual {actual})",
                entry.path, entry.sha256
            ));
        }
        manifest_paths.insert(entry.path.clone());
        match entry.role.as_str() {
            "sealed" | "sealed-showcase" => sealed_n += 1,
            "regression" | "regression-no-train" => reg_n += 1,
            "dev" => dev_n += 1,
            _ => {}
        }
    }

    let test_dir = root.join("test");
    let mut disk_paths = BTreeSet::new();
    collect_test_files(&test_dir, &root, &mut disk_paths)?;
    for rel in &disk_paths {
        if !manifest_paths.contains(rel) {
            return Err(format!("unclassified file under test/: {rel} (add to {DEFAULT_MANIFEST})"));
        }
    }

    verify_sealed_invariants(&root, &entries)?;

    // Cross-check that no dev or ordinary regression file overlaps a sealed set.
    let guard = SealedGuard::load(manifest_path)?;
    for entry in &entries {
        if entry.is_protected_from_training() {
            continue;
        }
        let full = root.join(&entry.path);
        let bytes = fs::read(&full).map_err(|e| e.to_string())?;
        guard.check_raw_file(&entry.path, &bytes)?;
        if let Ok(text) = std::str::from_utf8(&bytes) {
            guard.check_document(&entry.path, text)?;
        }
    }

    Ok(format!(
        "sealed-check passed: {} files verified ({sealed_n} sealed, {reg_n} regression, {dev_n} dev, 0 unclassified, 0 overlaps)",
        entries.len()
    ))
}

pub fn run(args: &[String]) -> Result<String, String> {
    let manifest_path = PathBuf::from(
        flag(args, "--manifest").unwrap_or_else(|| DEFAULT_MANIFEST.to_string()),
    );
    let mut report = verify_manifest(&manifest_path)?;
    if let Some(pos) = args.iter().position(|a| a == "--check-input") {
        let guard = SealedGuard::load(&manifest_path)?;
        let inputs: Vec<&String> = args[pos + 1..]
            .iter()
            .take_while(|a| !a.starts_with("--"))
            .collect();
        if inputs.is_empty() {
            return Err("--check-input requires at least one file path".into());
        }
        for input in &inputs {
            let bytes = fs::read(input).map_err(|e| format!("read {input}: {e}"))?;
            guard.check_raw_file(input, &bytes)?;
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| format!("{input}: expected UTF-8 text input"))?;
            for doc in text.split("<|endoftext|>") {
                guard.check_document(input, doc)?;
            }
        }
        report.push_str(&format!("; checked {} training input(s), 0 leaks", inputs.len()));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn repo_manifest() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(DEFAULT_MANIFEST)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-sealed-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn repo_sealed_manifest_and_sets_verify_cleanly() {
        let manifest = repo_manifest();
        let report = verify_manifest(&manifest).unwrap();
        assert!(report.contains("sealed-check passed"), "{report}");
        assert!(report.contains("9 sealed"), "{report}");
        assert!(report.contains("0 unclassified"), "{report}");
        assert!(report.contains("0 overlaps"), "{report}");
    }

    #[test]
    fn leak_guard_blocks_direct_files_and_embedded_sealed_items() {
        let manifest = repo_manifest();
        let root = manifest_repo_root(&manifest);
        let guard = SealedGuard::load(&manifest).unwrap();

        // Direct sealed file bytes fail closed.
        let owner_bytes = fs::read(root.join("test/painter/held-out-prompts.txt")).unwrap();
        let err = guard
            .check_raw_file("planted-owner.txt", &owner_bytes)
            .unwrap_err();
        assert!(err.contains("sealed leak") && err.contains("held-out-prompts.txt"), "{err}");

        // Embedded owner prompt inside a training story fails closed.
        let err = guard
            .check_document("train.txt", "Once upon a time: robot breakdancing on a New York street.")
            .unwrap_err();
        assert!(err.contains("sealed leak") && err.contains("held-out-prompts.txt"), "{err}");

        // Embedded sealed caption fails closed.
        let cap_line = fs::read_to_string(root.join("test/sealed/painter-captions-v1.tsv"))
            .unwrap()
            .lines()
            .nth(1)
            .unwrap()
            .split('\t')
            .nth(4)
            .unwrap()
            .to_string();
        let err = guard.check_document("train.txt", &cap_line).unwrap_err();
        assert!(err.contains("painter-captions-v1.tsv"), "{err}");

        // Embedded sealed paired-fact passage fails closed.
        let fact_passage = fs::read_to_string(root.join("test/sealed/harbor-fact-families-v1.tsv"))
            .unwrap()
            .lines()
            .nth(1)
            .unwrap()
            .split('\t')
            .nth(2)
            .unwrap()
            .to_string();
        let err = guard
            .check_document("train.txt", &format!("Prefix text. {fact_passage} Suffix text."))
            .unwrap_err();
        assert!(err.contains("harbor-fact-families-v1.tsv"), "{err}");

        // Embedded probe from probes.tsv fails closed.
        let err = guard
            .check_document("train.txt", "User: What is the capital of France?\nBot: Paris.")
            .unwrap_err();
        assert!(err.contains("probes.tsv"), "{err}");

        // Clean original training text passes cleanly.
        assert!(
            guard
                .check_document(
                    "train.txt",
                    "A wooden skiff bobbed beside the sandstone pier while morning gulls circled high."
                )
                .is_ok()
        );

        // End-to-end CLI `--check-input` catches planted leak in a temp file.
        let tmp = temp_dir("cli-check");
        let clean_file = tmp.join("clean.txt");
        let leaked_file = tmp.join("leaked.txt");
        fs::write(&clean_file, "A gentle wind brushed the maple leaves at noon.\n<|endoftext|>\n").unwrap();
        fs::write(&leaked_file, format!("Intro.\n{fact_passage}\n<|endoftext|>\n")).unwrap();
        let ok = run(&[
            "sealed-check".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--check-input".into(),
            clean_file.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(ok.contains("0 leaks"), "{ok}");
        let bad = run(&[
            "sealed-check".into(),
            "--manifest".into(),
            manifest.to_string_lossy().into_owned(),
            "--check-input".into(),
            leaked_file.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(bad.contains("sealed leak"), "{bad}");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn discover_warns_or_fails_closed_when_sealed_manifest_is_missing() {
        let empty_cwd = temp_dir("missing-cwd");
        let empty_ws = temp_dir("missing-ws");

        // Without require_manifest: returns None with an explicit warning notice.
        let (guard, notice) =
            SealedGuard::discover_in(None, &empty_cwd, &empty_ws, false).unwrap();
        assert!(guard.is_none());
        let notice = notice.expect("expected missing-manifest warning notice");
        assert!(notice.contains("WARNING: sealed manifest not found"), "{notice}");
        assert!(notice.contains("--require-sealed-manifest"), "{notice}");

        // With require_manifest: fails closed.
        let err = match SealedGuard::discover_in(None, &empty_cwd, &empty_ws, true) {
            Ok(_) => panic!("expected fail-closed error when manifest is required"),
            Err(e) => e,
        };
        assert!(err.contains("sealed manifest not found"), "{err}");

        // Explicit missing path always fails closed even when require_manifest is false.
        let missing_explicit = empty_cwd.join("nope.tsv");
        let err = match SealedGuard::discover_in(
            Some(&missing_explicit.to_string_lossy()),
            &empty_cwd,
            &empty_ws,
            false,
        ) {
            Ok(_) => panic!("expected error on missing explicit manifest"),
            Err(e) => e,
        };
        assert!(err.contains("sealed manifest not found"), "{err}");

        // Explicit valid path succeeds with no warning notice.
        let manifest = repo_manifest();
        let (guard, notice) = SealedGuard::discover_in(
            Some(&manifest.to_string_lossy()),
            &empty_cwd,
            &empty_ws,
            true,
        )
        .unwrap();
        assert!(guard.is_some());
        assert!(notice.is_none());

        let _ = fs::remove_dir_all(&empty_cwd);
        let _ = fs::remove_dir_all(&empty_ws);
    }
}
