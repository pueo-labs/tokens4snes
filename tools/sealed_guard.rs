//! Manifest and training leak checks shared by the CLI and trainer.
use super::sha256_hex;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_MANIFEST: &str = "test/sealed-manifest.tsv";
const MANIFEST_HEADER: &str = "path\trole\tmodel_family\tsplit_rule\titems\tsha256\tlicense\tnotes";

#[derive(Clone, Debug)]
pub struct ManifestEntry {
    pub path: String,
    pub role: String,
    pub model_family: String,
    pub split_rule: String,
    pub items: usize,
    pub sha256: String,
    pub license: String,
    pub notes: String,
}

impl ManifestEntry {
    pub fn is_protected_from_training(&self) -> bool {
        matches!(
            self.role.as_str(),
            "sealed" | "sealed-showcase" | "regression-no-train"
        )
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn normalize_text(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_fixture(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    const CAP: u64 = 16 * 1024 * 1024;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > CAP {
        return Err(format!("invalid fixture type or size: {}", path.display()));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(CAP + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() as u64 > CAP {
        return Err(format!("oversize fixture: {}", path.display()));
    }
    Ok(bytes)
}

pub fn load_manifest(path: &Path) -> Result<Vec<ManifestEntry>, String> {
    let raw =
        String::from_utf8(read_fixture(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = raw.lines();
    let Some(header) = lines.next() else {
        return Err(format!("{}: empty manifest", path.display()));
    };
    if header != MANIFEST_HEADER {
        return Err(format!(
            "{}: expected header {MANIFEST_HEADER:?}, found {header:?}",
            path.display()
        ));
    }
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for (idx, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 8 {
            return Err(format!(
                "{} line {}: expected 8 columns, found {}",
                path.display(),
                idx + 2,
                cols.len()
            ));
        }
        let rel = cols[0].to_string();
        if !rel.starts_with("test/")
            || rel.contains(['\\', ':'])
            || rel.split('/').any(|c| matches!(c, "" | "." | ".."))
        {
            return Err(format!("invalid test path {rel:?}"));
        }
        if !seen.insert(rel.clone()) {
            return Err(format!("{}: duplicate entry {rel}", path.display()));
        }
        let role = cols[1].to_string();
        if rel.starts_with("test/sealed/") && role != "sealed" {
            return Err(format!("sealed fixture reclassified: {rel}"));
        }
        if !matches!(
            role.as_str(),
            "sealed" | "sealed-showcase" | "regression" | "regression-no-train" | "dev" | "retired"
        ) {
            return Err(format!(
                "{} line {}: unsupported role {role:?}",
                path.display(),
                idx + 2
            ));
        }
        let items: usize = cols[4].parse().map_err(|_| {
            format!(
                "{} line {}: invalid item count {:?}",
                path.display(),
                idx + 2,
                cols[4]
            )
        })?;
        let sha256 = cols[5].to_string();
        if !is_sha256(&sha256) {
            return Err(format!(
                "{} line {}: invalid SHA-256 {:?}",
                path.display(),
                idx + 2,
                sha256
            ));
        }
        let entry = ManifestEntry {
            path: rel,
            role,
            model_family: cols[2].to_string(),
            split_rule: cols[3].to_string(),
            items,
            sha256,
            license: cols[6].to_string(),
            notes: cols[7].to_string(),
        };
        if entry.model_family.trim().is_empty()
            || entry.split_rule.trim().is_empty()
            || entry.license.trim().is_empty()
            || entry.notes.trim().is_empty()
            || entry.items == 0
        {
            return Err(format!(
                "{}: manifest metadata must be complete and nonzero",
                entry.path
            ));
        }
        entries.push(entry);
    }
    Ok(entries)
}

pub(crate) fn manifest_repo_root(manifest_path: &Path) -> PathBuf {
    // Expect `<repo>/test/sealed-manifest.tsv`; fall back to parent directory.
    if let Some(test_dir) = manifest_path.parent()
        && test_dir.file_name().and_then(|n| n.to_str()) == Some("test")
        && let Some(root) = test_dir.parent()
    {
        return if root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            root.to_path_buf()
        };
    }
    manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Extracts normalized protected strings from one sealed/no-train file.
fn extract_protected_items(rel: &str, text: &str) -> Vec<String> {
    let mut items = Vec::new();
    if rel.ends_with("held-out-prompts.txt") {
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                items.push(normalize_text(trimmed));
            }
        }
    } else if rel.ends_with("domain-text-v1.txt") {
        for doc in text.split("<|endoftext|>") {
            let norm = normalize_text(doc);
            if !norm.is_empty() {
                items.push(norm);
            }
        }
    } else if rel.ends_with("probes.tsv") {
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 2 {
                let prompt = cols[1].replace("\\n", "\n");
                let norm = normalize_text(&prompt);
                if norm.len() >= 12 {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("painter-captions-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 5 {
                let norm = normalize_text(cols[4]);
                if norm.len() >= 12 {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("harbor-fact-families-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                let norm = normalize_text(cols[2]);
                if norm.len() >= 20 {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("recall-probe-500-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                let norm = normalize_text(cols[3]);
                if norm.len() >= 20 {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("ja-kana-families-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 5 {
                let norm = normalize_text(cols[4]);
                if !norm.is_empty() {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("speech-eval-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 5 {
                let norm = normalize_text(cols[4]);
                if norm.len() >= 12 {
                    items.push(norm);
                }
            }
        }
    } else if rel.ends_with("decisions-eval-v1.tsv") {
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                let norm = normalize_text(cols[3]);
                if norm.len() >= 16 {
                    items.push(norm);
                }
            }
        }
    }
    // Note: `shape-concepts-v1.tsv` holds single concept nouns (like "oak")
    // that are protected at the whole-file digest and TSV-row level rather than
    // forbidding ordinary English nouns inside unrelated stories.
    items
}

/// Fail-closed leak guard loaded from `test/sealed-manifest.tsv`.
pub struct SealedGuard {
    file_hashes: BTreeMap<String, String>,
    exact_items: HashMap<String, String>,
    substring_items: Vec<(String, String)>,
}

impl SealedGuard {
    pub fn load(manifest_path: &Path) -> Result<Self, String> {
        let entries = load_manifest(manifest_path)?;
        let root = manifest_repo_root(manifest_path);
        let mut file_hashes = BTreeMap::new();
        let mut exact_items = HashMap::new();
        let mut substring_items = Vec::new();
        for entry in &entries {
            if !entry.is_protected_from_training() {
                continue;
            }
            let full = root.join(&entry.path);
            let bytes = read_fixture(&full)?;
            let actual = sha256_hex(&bytes);
            if actual != entry.sha256 {
                return Err(format!(
                    "sealed set {} SHA-256 mismatch: manifest {} != actual {actual}",
                    entry.path, entry.sha256
                ));
            }
            file_hashes.insert(actual, entry.path.clone());
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| format!("sealed set {} is not UTF-8", entry.path))?;
            for item in extract_protected_items(&entry.path, text) {
                if item.len() >= 28 {
                    substring_items.push((item.clone(), entry.path.clone()));
                }
                exact_items
                    .entry(item)
                    .or_insert_with(|| entry.path.clone());
            }
        }
        if !entries.iter().any(|e| e.role == "sealed") || exact_items.is_empty() {
            return Err("manifest has no usable sealed fixtures".into());
        }
        Ok(Self {
            file_hashes,
            exact_items,
            substring_items,
        })
    }

    pub fn check_raw_file(&self, label: &str, bytes: &[u8]) -> Result<(), String> {
        let digest = sha256_hex(bytes);
        if let Some(sealed_path) = self.file_hashes.get(&digest) {
            return Err(format!(
                "sealed leak: training input {label} matches sealed set {sealed_path} (SHA-256 {digest})"
            ));
        }
        Ok(())
    }

    pub fn check_document(&self, label: &str, text: &str) -> Result<(), String> {
        let norm = normalize_text(text);
        if norm.is_empty() {
            return Ok(());
        }
        if let Some(sealed_path) = self.exact_items.get(&norm) {
            return Err(format!(
                "sealed leak: training document in {label} exactly matches a protected item in {sealed_path}"
            ));
        }
        for line in text.lines() {
            let line_norm = normalize_text(line);
            if let Some(sealed_path) = self.exact_items.get(&line_norm) {
                return Err(format!(
                    "sealed leak: line in {label} matches a protected item in {sealed_path}"
                ));
            }
        }
        for (needle, sealed_path) in &self.substring_items {
            if norm.contains(needle.as_str()) {
                return Err(format!(
                    "sealed leak: training document in {label} contains protected text from {sealed_path}"
                ));
            }
        }
        Ok(())
    }
}
