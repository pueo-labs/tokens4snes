//! Deterministic evidence from a trainer directory. The training log is the
//! source of metric claims, while the checkpoint bytes verify model identity.
use crate::{
    ckpt::{Shape, sha256_hex},
    tok::EXPECTED_SHA256,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

const SCHEMA: &str = "t4s-run-v1";
const HEADER: &str =
    "step\tlr\ttrain_nats\tdev_nats\tdev_bpb\ttokens\tseconds\ttokens_per_s\tcheckpoint";
const REPLY_COLUMNS: &str = "\tdev_reply_nats\tdev_reply_bpb";
const RUN_JSON: &str = "run.json";
const SEGMENTS_TSV: &str = "segments.tsv";
const SEGMENTS_HEADER: &str = "segment\tstart_step\tend_step\tsegment_tokens\telapsed_seconds\tbackend\ttrainer_revision\texecutable_sha256\tgpu_model\tdriver_version\tparent_sha256\toutcome";
const RECEIPT_CAP: u64 = 32 * 1024 * 1024;
const TRAINER_REVISION: &str = env!("T4S_TRAINER_REVISION");

fn open(path: &Path) -> Result<Option<File>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("read {}: {error}", path.display())),
    };
    if !metadata.is_file() {
        return Err(format!("expected regular file {}", path.display()));
    }
    File::open(path)
        .map(Some)
        .map_err(|e| format!("open {}: {e}", path.display()))
}

fn read(path: &Path, cap: u64) -> Result<Option<Vec<u8>>, String> {
    let Some(file) = open(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() as u64 > cap {
        return Err(format!("file exceeds {cap} bytes: {}", path.display()));
    }
    Ok(Some(bytes))
}

fn text(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|_| "expected UTF-8 evidence".to_owned())
}

fn hash_stream(mut input: impl Read, prefix: &[u8]) -> Result<(String, u64), String> {
    let mut sha = Sha256::new();
    sha.update(prefix);
    let mut buffer = [0; 32 * 1024];
    let mut size = prefix.len() as u64;
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|e| format!("hash input: {e}"))?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        size += n as u64;
    }
    let hex = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((hex, size))
}

fn is_sha(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn field<T: std::str::FromStr>(value: &str, name: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("invalid {name}"))
}

fn metric(value: &str, name: &str) -> Result<f64, String> {
    let n: f64 = field(value, name)?;
    if !n.is_finite() || n < 0.0 {
        return Err(format!("invalid {name}"));
    }
    Ok(n)
}

// Bound tensor products before calling Shape::from_header, whose callers
// normally supply modest shapes. Malformed dimensions must not panic here.
fn shape(header: [i32; 7]) -> Result<Shape, String> {
    if header.iter().any(|&value| value <= 0) {
        return Err("nonpositive checkpoint shape field".into());
    }
    let [d, h, l, _, _, v, c] = header.map(|value| value as u128);
    let upper = v * d + l * (2 * d + 4 * d * d + 3 * d * h) + d + c * d;
    if 28 + 4 * upper > usize::MAX as u128 {
        return Err("checkpoint shape cannot fit address space".into());
    }
    Shape::from_header(header)
}

struct Config<'a> {
    line: &'a str,
    fields: BTreeMap<&'a str, &'a str>,
    shape: Shape,
    steps: usize,
    every: usize,
    replies: bool,
}

impl<'a> Config<'a> {
    fn parse(raw: &'a [u8]) -> Result<Self, String> {
        let original = text(raw)?;
        let line = original.lines().next().ok_or("missing config line")?;
        if original.lines().count() != 1 {
            return Err("expected exactly one config line".into());
        }
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("T4SADAMW1") {
            return Err("unsupported config version".into());
        }
        let mut fields = BTreeMap::new();
        for word in words {
            let (name, value) = word.split_once('=').ok_or("expected config key=value")?;
            if name.is_empty() || value.is_empty() || fields.insert(name, value).is_some() {
                return Err(format!("invalid or duplicated config field {name}"));
            }
        }
        let get = |name: &str| {
            fields
                .get(name)
                .copied()
                .ok_or_else(|| format!("missing config {name}"))
        };
        if !is_sha(get("corpus")?) || !matches!(get("init")?, "scratch" | "parent") {
            return Err("invalid corpus digest or initialization".into());
        }
        let shape = match fields.get("shape") {
            None => Shape::STOCK, // T4SADAMW1 omits the stock shape by contract.
            Some(label) => {
                let header: [i32; 7] = label
                    .split(',')
                    .map(|n| field(n, "shape"))
                    .collect::<Result<Vec<_>, _>>()?
                    .try_into()
                    .map_err(|_| "config shape needs seven fields")?;
                shape(header)?
            }
        };
        let steps = field(get("steps")?, "steps")?;
        let every = field(get("eval_every")?, "eval_every")?;
        let seq = field(get("seq")?, "seq")?;
        let batch = field::<usize>(get("batch")?, "batch")?;
        let _: u64 = field(get("seed")?, "seed")?;
        if steps == 0
            || every == 0
            || !(2..=shape.context).contains(&seq)
            || batch == 0
            || field::<usize>(get("eval_docs")?, "eval_docs")? == 0
            || metric(get("lr")?, "lr")? == 0.0
        {
            return Err("invalid training budget or learning rate".into());
        }
        for name in ["wd", "beta1", "beta2", "eps", "clip", "warmup", "floor"] {
            metric(get(name)?, name)?;
        }
        let replies = match fields.get("loss") {
            None => false,
            Some(&"replies") => true,
            _ => return Err("invalid training loss".into()),
        };
        if let Some(weight) = fields.get("prompt_weight")
            && (!replies || metric(weight, "prompt_weight")? > 1.0)
        {
            return Err("invalid prompt loss weight".into());
        }
        match (
            fields.get("replay_v1"),
            fields.get("replay_rows"),
            fields.get("replay_template"),
        ) {
            (None, None, None) => {}
            (Some(digest), Some(rows), Some(template))
                if is_sha(digest)
                    && is_sha(template)
                    && (1..batch).contains(&field::<usize>(rows, "replay_rows")?) => {}
            _ => return Err("invalid or incomplete replay identity".into()),
        }
        if let Some(sampler) = fields.get("sampler")
            && !matches!(*sampler, "legacy" | "feistel")
        {
            return Err("invalid sampler".into());
        }
        if let Some(schedule) = fields.get("schedule") {
            if *schedule != "wsd" {
                return Err("invalid schedule".into());
            }
            let frac = metric(get("decay_frac")?, "decay_frac")?;
            let b2 = metric(get("decay_beta2")?, "decay_beta2")?;
            if !(0.0..=1.0).contains(&frac) || !(0.0..1.0).contains(&b2) {
                return Err("invalid WSD decay parameters".into());
            }
        }
        if let Some(decay_from) = fields.get("decay_from")
            && !is_sha(decay_from)
        {
            return Err("invalid decay_from state digest".into());
        }
        match (fields.get("cooldown_corpus"), fields.get("cooldown_ratio")) {
            (None, None) => {}
            (Some(digest), Some(ratio))
                if is_sha(digest) && (0.0..=1.0).contains(&metric(ratio, "cooldown_ratio")?) => {}
            _ => return Err("invalid cooldown mixture configuration".into()),
        }
        match (fields.get("kd_teacher"), fields.get("kd_cache")) {
            (None, None) => {}
            (Some(t), None) | (None, Some(t)) if is_sha(t) => {
                let alpha = metric(get("kd_alpha")?, "kd_alpha")?;
                let temp = metric(get("kd_temp")?, "kd_temp")?;
                if !(0.0..=1.0).contains(&alpha) || temp <= 0.0 {
                    return Err("invalid distillation parameters".into());
                }
                if let Some(gate) = fields.get("kd_entropy_gate") {
                    let g = metric(gate, "kd_entropy_gate")?;
                    if g <= 0.0 {
                        return Err("invalid kd_entropy_gate".into());
                    }
                }
            }
            _ => return Err("invalid distillation identity".into()),
        }
        Ok(Self {
            line,
            fields,
            shape,
            steps,
            every,
            replies,
        })
    }
}

fn step_name(step: usize) -> String {
    format!("step{step:07}.bin")
}

fn inspect_checkpoint(path: &Path, expected: Shape) -> Result<Option<String>, String> {
    let Some(mut file) = open(path)? else {
        return Ok(None);
    };
    let mut header = [0; 28];
    file.read_exact(&mut header)
        .map_err(|e| format!("checkpoint {}: {e}", path.display()))?;
    let words = header.as_chunks::<4>().0;
    let model_shape = shape(std::array::from_fn(|i| i32::from_le_bytes(words[i])))?;
    if model_shape != expected {
        return Err(format!(
            "checkpoint {} shape differs from config",
            path.display()
        ));
    }
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len != expected.file_bytes() as u64 {
        return Err(format!("checkpoint {} has wrong length", path.display()));
    }
    let (digest, got) = hash_stream(&mut file, &header)?;
    if got != len {
        return Err(format!(
            "checkpoint {} length changed during read",
            path.display()
        ));
    }
    Ok(Some(digest))
}

fn logged_rows(raw: &[u8], config: &Config<'_>) -> Result<(Vec<Value>, bool), String> {
    let complete = raw.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let truncated = complete != raw.len();
    let mut lines = text(&raw[..complete])?.lines();
    if let Some(header) = lines.next() {
        let expected = if config.replies {
            format!("{HEADER}{REPLY_COLUMNS}")
        } else {
            HEADER.to_owned()
        };
        if header != expected {
            return Err("log.tsv header disagrees with configuration".into());
        }
    }
    let mut rows = Vec::new();
    let mut last = 0;
    for (i, line) in lines.enumerate() {
        let columns = line.split('\t').collect::<Vec<_>>();
        if columns.len() != if config.replies { 11 } else { 9 } {
            return Err(format!("invalid log.tsv row {}", i + 2));
        }
        let step: usize = field(columns[0], "log step")?;
        if step <= last
            || step > config.steps
            || (step != config.steps && !step.is_multiple_of(config.every))
        {
            return Err(format!("invalid or out-of-order logged step {step}"));
        }
        last = step;
        let (name, digest) = columns[8]
            .split_once(' ')
            .ok_or("missing logged checkpoint digest")?;
        if name != step_name(step) || !is_sha(digest) {
            return Err(format!("invalid checkpoint identity at step {step}"));
        }
        rows.push(json!({
            "step": step, "checkpoint": name, "checkpoint_sha256": digest,
            "lr": metric(columns[1], "log lr")?,
            "train_nats": metric(columns[2], "train nats")?,
            "dev_float_nats": metric(columns[3], "dev nats")?,
            "dev_float_bpb": metric(columns[4], "dev BPB")?,
            "tokens_as_logged": field::<u64>(columns[5], "log tokens")?,
            "interval_seconds_as_logged": metric(columns[6], "log seconds")?,
            "interval_tokens_per_second_as_logged": metric(columns[7], "log rate")?,
            "dev_reply_nats": if config.replies { Some(metric(columns[9], "reply nats")?) } else { None },
            "dev_reply_bpb": if config.replies { Some(metric(columns[10], "reply BPB")?) } else { None },
        }));
    }
    Ok((rows, truncated))
}

fn collect(dir: &Path) -> Result<Value, String> {
    if open(&dir.join("eval.pending"))?.is_some() {
        return Err("pending evaluation, resume the original train command before inspecting or backfilling".into());
    }
    let raw = read(&dir.join("config.txt"), 16 * 1024)?.ok_or("missing config.txt")?;
    let config = Config::parse(&raw)?;
    let logfile = read(&dir.join("log.tsv"), 16 * 1024 * 1024)?;
    let (mut rows, truncated) = logged_rows(logfile.as_deref().unwrap_or_default(), &config)?;
    let mut known = BTreeSet::new();
    let mut missing = 0;
    for row in &mut rows {
        let name = row["checkpoint"].as_str().unwrap();
        known.insert(name.to_owned());
        let found = inspect_checkpoint(&dir.join(name), config.shape)?;
        if let Some(digest) = found {
            if row["checkpoint_sha256"] != digest {
                return Err(format!("checkpoint SHA-256 mismatch for {name}"));
            }
            row["checkpoint_verified"] = json!(true);
        } else {
            row["checkpoint_verified"] = json!(false);
            missing += 1;
        }
    }
    let mut unlogged = BTreeMap::new();
    for file in fs::read_dir(dir).map_err(|e| format!("list {}: {e}", dir.display()))? {
        let file = file.map_err(|e| e.to_string())?;
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(step) = name
            .strip_prefix("step")
            .and_then(|s| s.strip_suffix(".bin"))
        else {
            continue;
        };
        let step: usize = field(step, "checkpoint filename step")?;
        if name != step_name(step) || step == 0 || step > config.steps {
            return Err(format!("unexpected checkpoint {name}"));
        }
        if !known.contains(name) {
            let digest =
                inspect_checkpoint(&file.path(), config.shape)?.ok_or("checkpoint disappeared")?;
            unlogged.insert(name.to_owned(), digest);
        }
    }
    let last_step = rows
        .last()
        .and_then(|row| row["step"].as_u64())
        .unwrap_or(0);
    let expected_rows = config.steps.div_ceil(config.every);
    let status = if !truncated
        && missing == 0
        && unlogged.is_empty()
        && rows.len() == expected_rows
        && last_step == config.steps as u64
    {
        "complete"
    } else {
        "partial"
    };
    Ok(json!({
        "schema": SCHEMA,
        "status": status,
        "config_sha256": sha256_hex(&raw),
        "config_line": config.line,
        "config_fields": config.fields,
        "shape": config.shape.header(),
        "loss_on": if config.replies { "replies" } else { "all" },
        "tokenizer_contract_sha256": EXPECTED_SHA256,
        "log_sha256": logfile.map(|bytes| sha256_hex(&bytes)),
        "partial_final_log_line": truncated,
        "last_logged_step": last_step,
        "expected_log_rows": expected_rows,
        "missing_logged_checkpoints": missing,
        "rows": rows,
        "unlogged_checkpoint_sha256": unlogged,
    }))
}

fn optional_run_lock(dir: &Path, create: bool) -> Result<Option<File>, String> {
    let path = dir.join("train.lock");
    if !create && open(&path)?.is_none() {
        return Ok(None);
    }
    if create {
        // Reject links to avoid opening a lock outside the run directory.
        open(&path)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    file.try_lock()
        .map_err(|e| format!("run lock unavailable {}: {e}", dir.display()))?;
    Ok(Some(file))
}

fn valid_backend(value: &str) -> bool {
    matches!(value, "cpu" | "cuda" | "vulkan" | "rocm" | "metal")
}

fn non_empty_printable(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn current_executable_sha256() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (binary, _) = hash_stream(
        File::open(&exe).map_err(|e| format!("read trainer executable: {e}"))?,
        &[],
    )?;
    Ok(binary)
}

fn observed_revision() -> Option<String> {
    let rev = TRAINER_REVISION.trim();
    if rev.is_empty() || rev == "unknown" {
        None
    } else {
        Some(rev.to_string())
    }
}

fn observed_gpu(backend: &str) -> (Option<String>, Option<String>) {
    if backend == "cuda" {
        match crate::queue::preflight::gpu_identity(0) {
            Some((name, driver)) => (Some(name), Some(driver)),
            None => (None, None),
        }
    } else {
        (None, None)
    }
}

fn license_rom_eligible(license: &str) -> bool {
    let lower = license.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "unknown" || lower == "none" {
        return false;
    }
    let blocked = [
        "by-sa",
        "share-alike",
        "sharealike",
        "cdla-sharing",
        "gpl",
        "lgpl",
        "agpl",
        "gfdl",
        "-nc",
        "non-commercial",
        "noncommercial",
        "-nd",
        "no-derivatives",
    ];
    !blocked.iter().any(|pat| lower.contains(pat))
}

fn teacher_license_eligible(teacher: &str, teacher_license: &str) -> bool {
    let t = teacher.trim().to_ascii_lowercase();
    let tl = teacher_license.trim().to_ascii_lowercase();
    if matches!(t.as_str(), "" | "none" | "n/a") {
        return true;
    }
    matches!(
        tl.as_str(),
        "apache-2.0" | "mit" | "bsd-2-clause" | "bsd-3-clause" | "cc0-1.0" | "cc0" | "unlicense" | "n/a"
    )
}

/// Builds structured `#49` rights manifest entries from an embedded corpus `manifest.tsv`.
/// Engineering diligence only; final release clearance belongs to the owner (#49, #171).
pub(crate) fn rights_manifest_entries(corpus_manifest: &str) -> Vec<Value> {
    let mut kv = BTreeMap::<String, String>::new();
    let mut files = Vec::<(String, String)>::new();
    let mut in_files = false;
    for line in corpus_manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_files = false;
            continue;
        }
        if trimmed.starts_with("file\tsha256\t") {
            in_files = true;
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if in_files && cols.len() >= 2 && is_sha(cols[1]) {
            files.push((cols[0].to_string(), cols[1].to_string()));
        } else if cols.len() == 2 {
            kv.insert(cols[0].to_string(), cols[1].to_string());
        }
    }
    let source = kv.get("source").cloned().unwrap_or_else(|| "unknown".into());
    let revision = kv.get("revision").cloned().unwrap_or_else(|| "unknown".into());
    let license = kv.get("license").cloned().unwrap_or_else(|| "unknown".into());
    let teacher = kv.get("teacher").cloned().unwrap_or_else(|| "none".into());
    let teacher_license = kv.get("teacher_license").cloned().unwrap_or_else(|| "n/a".into());
    let role = kv.get("role").cloned().unwrap_or_else(|| "unknown".into());
    let manifest_sha = sha256_hex(corpus_manifest.as_bytes());
    let rom_eligible = license_rom_eligible(&license) && teacher_license_eligible(&teacher, &teacher_license);
    let obligations = if !rom_eligible {
        "host-only pending #171 rights decision or replacement with eligible source"
    } else if license.to_ascii_lowercase().contains("cc-by") || license.to_ascii_lowercase().contains("cc by") {
        "keep attribution notice and license link in release credits (#49)"
    } else {
        "record source digest and verify license before release (#49)"
    };
    let attribution = if teacher != "none" && teacher != "n/a" {
        format!("{source} ({revision}); teacher {teacher} ({teacher_license})")
    } else {
        format!("{source} ({revision})")
    };
    if files.is_empty() {
        vec![json!({
            "source": source,
            "revision": revision,
            "sha256": manifest_sha,
            "license": license,
            "teacher": teacher,
            "teacher_license": teacher_license,
            "role": role,
            "obligations": obligations,
            "attribution": attribution,
            "rom_eligible": rom_eligible,
        })]
    } else {
        files
            .into_iter()
            .map(|(file, digest)| {
                json!({
                    "source": format!("{source} ({file})"),
                    "revision": revision,
                    "sha256": digest,
                    "license": license,
                    "teacher": teacher,
                    "teacher_license": teacher_license,
                    "role": role,
                    "obligations": obligations,
                    "attribution": attribution,
                    "rom_eligible": rom_eligible,
                })
            })
            .collect()
    }
}

/// Appends one completed or paused training invocation segment to `segments.tsv`
/// while the caller owns `train.lock`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_segment(
    dir: &Path,
    start_step: usize,
    end_step: usize,
    segment_tokens: u64,
    elapsed_seconds: f64,
    backend: &str,
    parent_sha256: Option<&str>,
    outcome: &str,
) -> Result<(), String> {
    if !valid_backend(backend) || !matches!(outcome, "paused" | "completed") {
        return Err("invalid segment backend or outcome".into());
    }
    let path = dir.join(SEGMENTS_TSV);
    let existing = read(&path, RECEIPT_CAP)?;
    let next_id = match &existing {
        None => 1usize,
        Some(bytes) => {
            let content = text(bytes)?;
            let mut lines = content.lines();
            if lines.next() != Some(SEGMENTS_HEADER) {
                return Err("segments.tsv header mismatch".into());
            }
            lines.count() + 1
        }
    };
    let exe_sha = current_executable_sha256()?;
    let rev = observed_revision().unwrap_or_else(|| "-".into());
    let (gpu, driver) = observed_gpu(backend);
    let gpu = gpu.unwrap_or_else(|| "-".into());
    let driver = driver.unwrap_or_else(|| "-".into());
    let parent = parent_sha256.unwrap_or("-");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    if existing.is_none() {
        writeln!(file, "{SEGMENTS_HEADER}").map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    writeln!(
        file,
        "{next_id}\t{start_step}\t{end_step}\t{segment_tokens}\t{elapsed_seconds:.3}\t{backend}\t{rev}\t{exe_sha}\t{gpu}\t{driver}\t{parent}\t{outcome}"
    )
    .and_then(|()| file.sync_all())
    .map_err(|e| format!("write {}: {e}", path.display()))
}

fn load_segments(dir: &Path) -> Result<Option<Vec<Value>>, String> {
    let Some(bytes) = read(&dir.join(SEGMENTS_TSV), RECEIPT_CAP)? else {
        return Ok(None);
    };
    let content = text(&bytes)?;
    let mut lines = content.lines();
    if lines.next() != Some(SEGMENTS_HEADER) {
        return Err("segments.tsv header mismatch".into());
    }
    let mut segments = Vec::new();
    let mut expected_start = 0usize;
    for (idx, line) in lines.enumerate() {
        let expected_id = idx + 1;
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 12 {
            return Err(format!("segments.tsv line {}: expected 12 columns", idx + 2));
        }
        let seg_id: usize = field(cols[0], "segment id")?;
        let start_step: usize = field(cols[1], "segment start_step")?;
        let end_step: usize = field(cols[2], "segment end_step")?;
        let seg_tokens: u64 = field(cols[3], "segment_tokens")?;
        let elapsed = metric(cols[4], "segment elapsed_seconds")?;
        if seg_id != expected_id || start_step > end_step || start_step != expected_start {
            return Err(format!("segments.tsv line {}: non-contiguous segment steps", idx + 2));
        }
        if !valid_backend(cols[5]) || !is_sha(cols[7]) || !matches!(cols[11], "paused" | "completed") {
            return Err(format!("segments.tsv line {}: invalid backend, executable digest, or outcome", idx + 2));
        }
        let opt_str = |s: &str| if s == "-" { Value::Null } else { json!(s) };
        let parent = if cols[10] == "-" {
            Value::Null
        } else if is_sha(cols[10]) {
            json!(cols[10])
        } else {
            return Err(format!("segments.tsv line {}: invalid parent digest", idx + 2));
        };
        segments.push(json!({
            "segment": seg_id,
            "start_step": start_step,
            "end_step": end_step,
            "segment_tokens": seg_tokens,
            "elapsed_seconds": elapsed,
            "backend": cols[5],
            "trainer_revision": opt_str(cols[6]),
            "executable_sha256": cols[7],
            "gpu_model": opt_str(cols[8]),
            "driver_version": opt_str(cols[9]),
            "parent_checkpoint_sha256": parent,
            "outcome": cols[11],
        }));
        expected_start = end_step;
    }
    Ok(Some(segments))
}

fn evidence(corpus: Option<&[u8]>, observed: Option<(&str, String)>) -> Result<Value, String> {
    let (backend, binary) = observed.map_or((None, None), |(b, sha)| (Some(b), Some(sha)));
    Ok(json!({
        "corpus_manifest_utf8": corpus.map(text).transpose()?,
        "final_invocation_backend": backend,
        "final_invocation_executable_sha256": binary,
        "trainer_revision": null, "driver_version": null, "gpu_model": null,
        "parent_checkpoint_sha256": null,
    }))
}

#[allow(clippy::too_many_arguments)]
fn rich_evidence(
    receipt: &Value,
    corpus: Option<&[u8]>,
    observed: Option<(&str, String)>,
    trainer_revision: Option<String>,
    gpu_model: Option<String>,
    driver_version: Option<String>,
    parent_sha256: Option<String>,
    segments: Option<Vec<Value>>,
) -> Result<Value, String> {
    let mut proof = evidence(corpus, observed)?;
    let obj = proof.as_object_mut().unwrap();
    if let Some(rev) = trainer_revision {
        obj.insert("trainer_revision".into(), json!(rev));
    }
    if let Some(gpu) = gpu_model {
        obj.insert("gpu_model".into(), json!(gpu));
    }
    if let Some(driver) = driver_version {
        obj.insert("driver_version".into(), json!(driver));
    }
    if let Some(parent) = parent_sha256 {
        obj.insert("parent_checkpoint_sha256".into(), json!(parent));
    }
    if let Some(segs) = segments {
        let total_tokens: u64 = segs
            .iter()
            .filter_map(|s| s["segment_tokens"].as_u64())
            .sum();
        let wall_seconds: f64 = segs
            .iter()
            .filter_map(|s| s["elapsed_seconds"].as_f64())
            .sum();
        obj.insert("segments".into(), json!(segs));
        obj.insert("actual_tokens_seen".into(), json!(total_tokens));
        obj.insert("wall_seconds".into(), json!((wall_seconds * 1000.0).round() / 1000.0));
    }
    if let (Some(steps), Some(every), Some(expected_rows)) = (
        receipt["config_fields"]["steps"].as_str().and_then(|s| s.parse::<u64>().ok()),
        receipt["config_fields"]["eval_every"].as_str().and_then(|s| s.parse::<u64>().ok()),
        receipt["expected_log_rows"].as_u64(),
    ) {
        obj.insert(
            "checkpoint_schedule".into(),
            json!({ "steps": steps, "eval_every": every, "expected_rows": expected_rows }),
        );
    }
    if let Some(raw) = corpus {
        let manifest_utf8 = text(raw)?;
        obj.insert(
            "rights_manifest".into(),
            json!(rights_manifest_entries(manifest_utf8)),
        );
    }
    Ok(proof)
}

fn validate_evidence(receipt: &Value, proof: &Value) -> Result<(), String> {
    let obj = proof.as_object().ok_or("evidence must be a JSON object")?;
    const ALLOWED_KEYS: &[&str] = &[
        "corpus_manifest_utf8",
        "final_invocation_backend",
        "final_invocation_executable_sha256",
        "trainer_revision",
        "driver_version",
        "gpu_model",
        "parent_checkpoint_sha256",
        "segments",
        "actual_tokens_seen",
        "wall_seconds",
        "checkpoint_schedule",
        "rights_manifest",
    ];
    for key in obj.keys() {
        if !ALLOWED_KEYS.contains(&key.as_str()) {
            return Err(format!("unexpected run evidence field {key:?}"));
        }
    }
    for required in &ALLOWED_KEYS[..7] {
        if !obj.contains_key(*required) {
            return Err(format!("missing run evidence field {required:?}"));
        }
    }
    if let Some(corpus) = proof["corpus_manifest_utf8"].as_str() {
        if receipt["config_fields"]["corpus"] != sha256_hex(corpus.as_bytes()) {
            return Err("supplied corpus manifest differs from logged digest".into());
        }
    } else if !proof["corpus_manifest_utf8"].is_null() {
        return Err("invalid corpus_manifest_utf8 field".into());
    }
    match (
        &proof["final_invocation_backend"],
        &proof["final_invocation_executable_sha256"],
    ) {
        (Value::Null, Value::Null) => {}
        (Value::String(backend), Value::String(sha)) if valid_backend(backend) && is_sha(sha) => {}
        _ => return Err("invalid final invocation evidence".into()),
    }
    for field_name in ["trainer_revision", "driver_version", "gpu_model"] {
        match &proof[field_name] {
            Value::Null => {}
            Value::String(s) if non_empty_printable(s) => {}
            _ => return Err(format!("invalid run evidence field {field_name}")),
        }
    }
    match &proof["parent_checkpoint_sha256"] {
        Value::Null => {}
        Value::String(sha) if is_sha(sha) => {}
        _ => return Err("invalid parent_checkpoint_sha256 evidence".into()),
    }
    if let Some(segs) = obj.get("segments") {
        let arr = segs.as_array().ok_or("segments must be an array")?;
        let mut expected_start = 0u64;
        let mut sum_tokens = 0u64;
        let mut sum_seconds = 0.0f64;
        for (i, seg) in arr.iter().enumerate() {
            let start = seg["start_step"].as_u64().ok_or("invalid segment start_step")?;
            let end = seg["end_step"].as_u64().ok_or("invalid segment end_step")?;
            let toks = seg["segment_tokens"].as_u64().ok_or("invalid segment_tokens")?;
            let secs = seg["elapsed_seconds"].as_f64().ok_or("invalid segment elapsed_seconds")?;
            let backend = seg["backend"].as_str().ok_or("invalid segment backend")?;
            let exe = seg["executable_sha256"].as_str().ok_or("invalid segment executable_sha256")?;
            if seg["segment"].as_u64() != Some((i + 1) as u64)
                || start > end
                || start != expected_start
                || !secs.is_finite()
                || secs < 0.0
                || !valid_backend(backend)
                || !is_sha(exe)
            {
                return Err(format!("invalid segment entry {}", i + 1));
            }
            expected_start = end;
            sum_tokens = sum_tokens.saturating_add(toks);
            sum_seconds += secs;
        }
        if let Some(actual) = obj.get("actual_tokens_seen")
            && actual.as_u64() != Some(sum_tokens)
        {
            return Err("actual_tokens_seen disagrees with segment sum".into());
        }
        if let Some(wall) = obj.get("wall_seconds") {
            let Some(w) = wall.as_f64() else {
                return Err("invalid wall_seconds".into());
            };
            if !w.is_finite() || (w - sum_seconds).abs() > 0.01 {
                return Err("wall_seconds disagrees with segment sum".into());
            }
        }
    }
    if let Some(rights) = obj.get("rights_manifest") {
        let Some(corpus) = proof["corpus_manifest_utf8"].as_str() else {
            return Err("rights_manifest requires corpus_manifest_utf8".into());
        };
        if *rights != json!(rights_manifest_entries(corpus)) {
            return Err("rights_manifest differs from embedded corpus manifest".into());
        }
    }
    Ok(())
}

fn verify(dir: &Path, current: &Value) -> Result<Value, String> {
    let bytes = read(&dir.join(RUN_JSON), RECEIPT_CAP)?.ok_or("missing run.json")?;
    let mut saved: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid run.json: {e}"))?;
    let evidence = saved
        .as_object_mut()
        .and_then(|object| object.remove("evidence"))
        .ok_or("missing run evidence")?;
    // Normalize parsed decimal floats through the same JSON parser on both
    // sides. The log SHA still pins the original decimal text exactly.
    let normalized: Value = serde_json::from_str(&pretty(current)?).map_err(|e| e.to_string())?;
    if saved != normalized || saved["status"] != "complete" {
        return Err("run.json differs from the current training artifacts".into());
    }
    validate_evidence(current, &evidence)?;
    let mut verified = current.clone();
    verified["evidence"] = evidence;
    Ok(verified)
}

fn pretty(value: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())
}

fn publish(dir: &Path, mut receipt: Value, proof: Value) -> Result<Value, String> {
    validate_evidence(&receipt, &proof)?;
    if receipt["status"] != "complete" {
        return Err("partial run cannot publish run.json; use runs --dir for its status".into());
    }
    if open(&dir.join(RUN_JSON))?.is_some() {
        let saved = verify(dir, &receipt)?;
        if !proof["corpus_manifest_utf8"].is_null()
            && saved["evidence"]["corpus_manifest_utf8"] != proof["corpus_manifest_utf8"]
        {
            return Err("existing run.json has different corpus evidence".into());
        }
        return Ok(saved);
    }
    receipt["evidence"] = proof;
    let encoded = pretty(&receipt)?;
    if encoded.len() as u64 >= RECEIPT_CAP {
        return Err("run.json would exceed its read limit".into());
    }
    let path = dir.join(RUN_JSON);
    let staged = dir.join(format!(".run-json-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)
        .map_err(|e| format!("create {}: {e}", staged.display()))?;
    let result = (|| {
        writeln!(file, "{encoded}")
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("write {}: {e}", staged.display()))?;
        fs::hard_link(&staged, &path).map_err(|e| format!("publish {}: {e}", path.display()))
    })();
    drop(file);
    let removed = fs::remove_file(&staged).map_err(|e| format!("remove {}: {e}", staged.display()));
    result?;
    removed?;
    Ok(receipt)
}

/// A retry of an already complete state cannot attest to the original process.
pub(crate) fn confirm_complete(dir: &Path) -> Result<(), String> {
    let current = collect(dir)?;
    if open(&dir.join(RUN_JSON))?.is_none() {
        return Err("completed state lacks run.json, inspect with runs --dir and use runs --backfill for complete artifacts".into());
    }
    verify(dir, &current).map(|_| ())
}

/// Called after the final log append while the trainer still owns train.lock.
pub(crate) fn finish(
    dir: &Path,
    backend: &str,
    corpus_manifest: &[u8],
    parent_sha256: Option<&str>,
) -> Result<(), String> {
    let binary = current_executable_sha256()?;
    let receipt = collect(dir)?;
    let (gpu_model, driver_version) = observed_gpu(backend);
    let segments = load_segments(dir)?;
    let proof = rich_evidence(
        &receipt,
        Some(corpus_manifest),
        Some((backend, binary)),
        observed_revision(),
        gpu_model,
        driver_version,
        parent_sha256.map(str::to_owned),
        segments,
    )?;
    publish(dir, receipt, proof)?;
    Ok(())
}

fn summary(root: &Path, json_output: bool) -> Result<String, String> {
    let mut paths = fs::read_dir(root)
        .map_err(|e| format!("list {}: {e}", root.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    paths.sort_by_key(|entry| entry.file_name());
    let mut out = String::from(
        "run\tstatus\treceipt\tshape\tlogged_step\ttokens_as_logged\tactual_tokens\twall_s\tdev_float_bpb\tdev_reply_bpb\trom_eligible\tdetails\n",
    );
    let mut entries = Vec::new();
    for entry in paths {
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let dir = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let scanned = (|| {
            let _lock = optional_run_lock(&dir, false)?;
            let receipt = collect(&dir)?;
            let (manifest, verified) = if open(&dir.join(RUN_JSON))?.is_some() {
                ("verified", Some(verify(&dir, &receipt)?))
            } else {
                ("missing", None)
            };
            Ok::<_, String>((receipt, manifest, verified))
        })();
        match scanned {
            Ok((receipt, manifest, verified)) => {
                let last = receipt["rows"]
                    .as_array()
                    .and_then(|rows| rows.last())
                    .unwrap_or(&Value::Null);
                let evidence = verified.as_ref().map(|v| &v["evidence"]);
                let actual_tokens = evidence
                    .and_then(|e| e.get("actual_tokens_seen"))
                    .unwrap_or(&Value::Null);
                let wall_s = evidence
                    .and_then(|e| e.get("wall_seconds"))
                    .unwrap_or(&Value::Null);
                let rom_eligible = evidence
                    .and_then(|e| e.get("rights_manifest"))
                    .and_then(Value::as_array)
                    .map(|entries| {
                        if entries.iter().all(|e| e["rom_eligible"].as_bool() == Some(true)) {
                            "yes"
                        } else {
                            "no"
                        }
                    })
                    .unwrap_or("unknown");
                writeln!(
                    out,
                    "{}\t{}\t{manifest}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{rom_eligible}\t",
                    json!(name),
                    receipt["status"].as_str().unwrap(),
                    receipt["shape"],
                    receipt["last_logged_step"],
                    last["tokens_as_logged"],
                    actual_tokens,
                    wall_s,
                    last["dev_float_bpb"],
                    last["dev_reply_bpb"]
                )
                .unwrap();
                entries.push(json!({
                    "run": name,
                    "run_json": manifest,
                    "artifacts": verified.unwrap_or(receipt)
                }));
            }
            Err(error) => {
                writeln!(
                    out,
                    "{}\tunavailable\tunknown\tnull\tnull\tnull\tnull\tnull\tnull\tnull\tunknown\t{}",
                    json!(name),
                    json!(error)
                )
                .unwrap();
                entries.push(json!({"run": name, "error": error}));
            }
        }
    }
    if json_output {
        pretty(&json!(entries))
    } else {
        Ok(out.trim_end_matches('\n').to_owned())
    }
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    match args {
        [verb, path] if verb == "--dir" => summary(Path::new(path), false),
        [verb, path, mode] if verb == "--dir" && mode == "--json" => summary(Path::new(path), true),
        [verb, path] if verb == "--verify" => {
            let dir = Path::new(path);
            let _lock = optional_run_lock(dir, false)?;
            pretty(&verify(dir, &collect(dir)?)?)
        }
        [verb, path, rest @ ..] if verb == "--backfill" => {
            let corpus = match rest {
                [] => None,
                [flag, path] if flag == "--corpus-manifest" => Some(
                    read(Path::new(path), 2 * 1024 * 1024)?.ok_or("missing corpus manifest")?
                ),
                _ => return Err("usage: runs --backfill RUN [--corpus-manifest FILE]".into()),
            };
            let dir = Path::new(path);
            let _lock = optional_run_lock(dir, true)?;
            pretty(&publish(dir, collect(dir)?, evidence(corpus.as_deref(), None)?)?)
        }
        _ => Err("usage: runs --dir DIR [--json] | --verify RUN | --backfill RUN [--corpus-manifest FILE]".into()),
    }
}

fn linked_receipt_line(label: &str, path: Option<&str>) -> Result<String, String> {
    let Some(path) = path else {
        return Ok(format!("- {label}: pending"));
    };
    let bytes = read(Path::new(path), RECEIPT_CAP)?
        .ok_or_else(|| format!("missing {label} receipt file {path}"))?;
    Ok(format!("- {label}: `{path}` (SHA-256 `{}`)", sha256_hex(&bytes)))
}

fn format_rights_tsv(entries: &[Value]) -> String {
    let mut out = String::from(
        "source\trevision\tsha256\tlicense\tteacher\tteacher_license\trole\trom_eligible\tobligations\tattribution\n",
    );
    for e in entries {
        writeln!(
            out,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            e["source"].as_str().unwrap_or("unknown"),
            e["revision"].as_str().unwrap_or("unknown"),
            e["sha256"].as_str().unwrap_or("unknown"),
            e["license"].as_str().unwrap_or("unknown"),
            e["teacher"].as_str().unwrap_or("none"),
            e["teacher_license"].as_str().unwrap_or("n/a"),
            e["role"].as_str().unwrap_or("unknown"),
            if e["rom_eligible"].as_bool() == Some(true) { "yes" } else { "no" },
            e["obligations"].as_str().unwrap_or(""),
            e["attribution"].as_str().unwrap_or(""),
        )
        .unwrap();
    }
    out
}

pub(crate) fn model_card(args: &[String]) -> Result<String, String> {
    let usage = "usage: model-card --run RUN [--eval FILE] [--sealed FILE] [--parity FILE] [--baseline TEXT] [--rights-out FILE]";
    let mut run_dir: Option<&str> = None;
    let mut eval_file: Option<&str> = None;
    let mut sealed_file: Option<&str> = None;
    let mut parity_file: Option<&str> = None;
    let mut baseline: Option<&str> = None;
    let mut rights_out: Option<&str> = None;
    let mut idx = 0;
    while idx < args.len() {
        let flag = args[idx].as_str();
        let val = args.get(idx + 1).map(String::as_str).ok_or(usage)?;
        match flag {
            "--run" => run_dir = Some(val),
            "--eval" => eval_file = Some(val),
            "--sealed" => sealed_file = Some(val),
            "--parity" => parity_file = Some(val),
            "--baseline" => baseline = Some(val),
            "--rights-out" => rights_out = Some(val),
            _ => return Err(usage.into()),
        }
        idx += 2;
    }
    let path = run_dir.ok_or(usage)?;
    let dir = Path::new(path);
    let _lock = optional_run_lock(dir, false)?;
    let receipt = verify(dir, &collect(dir)?)?;
    let rows = receipt["rows"].as_array().unwrap();
    let latest = rows.last().unwrap();
    let field = |value: &Value| value.as_str().unwrap_or("unknown").to_owned();
    let proof = &receipt["evidence"];
    let config = &receipt["config_fields"];
    let mut provenance = String::new();
    if let Some(digest) = config["replay_v1"].as_str() {
        writeln!(
            provenance,
            "- Replay manifest SHA-256 {digest}\n- Replay rows per batch {} of {}",
            field(&config["replay_rows"]),
            field(&config["batch"])
        )
        .unwrap();
    }
    let parent = if let Some(sha) = proof["parent_checkpoint_sha256"].as_str() {
        sha.to_owned()
    } else if config["init"] == "parent" {
        field(&config["replay_template"])
    } else {
        "none (scratch)".into()
    };
    let gpu_line = match (proof["gpu_model"].as_str(), proof["driver_version"].as_str()) {
        (Some(gpu), Some(driver)) => format!("- GPU {gpu}, driver {driver}"),
        (Some(gpu), None) => format!("- GPU {gpu}, driver unknown"),
        _ => "- GPU and driver unknown".into(),
    };
    let schedule_line = format!(
        "- Checkpoint schedule: {} updates, eval every {} ({} scheduled checkpoints)",
        field(&config["steps"]),
        field(&config["eval_every"]),
        receipt["expected_log_rows"]
    );
    let segment_totals = match (
        proof.get("actual_tokens_seen").and_then(Value::as_u64),
        proof.get("wall_seconds").and_then(Value::as_f64),
    ) {
        (Some(tokens), Some(wall)) => format!("- Actual segment tokens seen {tokens} in {wall:.3} s elapsed"),
        _ => "- Actual segment tokens and elapsed wall time unknown (legacy log)".into(),
    };
    let baseline_line = match baseline {
        Some(name) => format!("- Named baseline: {name}"),
        None => "- Named baseline: pending".into(),
    };
    let eval_line = linked_receipt_line("Integer and dev eval receipt", eval_file)?;
    let sealed_line = linked_receipt_line("Sealed eval receipt", sealed_file)?;
    let parity_line = linked_receipt_line("Two-core native parity receipt", parity_file)?;

    let rights_entries: Option<Vec<Value>> = proof
        .get("rights_manifest")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| {
            proof["corpus_manifest_utf8"]
                .as_str()
                .map(rights_manifest_entries)
        });
    if let Some(out_path) = rights_out {
        let entries = rights_entries
            .as_deref()
            .ok_or("cannot write --rights-out without an embedded corpus manifest")?;
        crate::write_new(out_path, format_rights_tsv(entries).as_bytes())?;
    }

    let mut card = format!(
        "# Development model card\n\n- Checkpoint SHA-256 {}\n- Shape `{}`\n- Tokenizer contract SHA-256 {}\n- Corpus manifest SHA-256 {}\n- Seed {}\n- Loss {}\n{schedule_line}\n- Trainer revision {}\n- Final invocation backend {}\n- Final invocation executable SHA-256 {}\n- Parent checkpoint SHA-256 {parent}\n{provenance}{gpu_line}\n{segment_totals}\n{baseline_line}\n{eval_line}\n{sealed_line}\n{parity_line}\n- Rights review pending (#49, #171)\n\n| Update | Tokens as logged | Float dev bits per byte | Float reply bits per byte | Checkpoint SHA-256 |\n| ---: | ---: | ---: | ---: | --- |\n",
        field(&latest["checkpoint_sha256"]),
        receipt["shape"],
        EXPECTED_SHA256,
        field(&receipt["config_fields"]["corpus"]),
        field(&receipt["config_fields"]["seed"]),
        field(&receipt["loss_on"]),
        field(&proof["trainer_revision"]),
        field(&proof["final_invocation_backend"]),
        field(&proof["final_invocation_executable_sha256"])
    );
    for row in rows {
        writeln!(
            card,
            "| {} | {} | {} | {} | {} |",
            row["step"],
            row["tokens_as_logged"],
            row["dev_float_bpb"],
            row["dev_reply_bpb"],
            field(&row["checkpoint_sha256"])
        )
        .unwrap();
    }
    if let Some(segs) = proof.get("segments").and_then(Value::as_array)
        && !segs.is_empty()
    {
        card.push_str("\n## Invocation segments\n\n| Segment | Steps | Segment tokens | Elapsed s | Backend | Revision | Outcome |\n| ---: | --- | ---: | ---: | --- | --- | --- |\n");
        for seg in segs {
            writeln!(
                card,
                "| {} | {}..{} | {} | {} | {} | {} | {} |",
                seg["segment"],
                seg["start_step"],
                seg["end_step"],
                seg["segment_tokens"],
                seg["elapsed_seconds"],
                field(&seg["backend"]),
                field(&seg["trainer_revision"]),
                field(&seg["outcome"]),
            )
            .unwrap();
        }
    }
    if let Some(entries) = rights_entries {
        card.push_str("\n## Rights manifest template (#49)\n\n| Source | Revision | License | Teacher | ROM eligible | SHA-256 | Obligations |\n| --- | --- | --- | --- | --- | --- | --- |\n");
        for e in entries {
            writeln!(
                card,
                "| {} | {} | {} | {} ({}) | {} | {} | {} |",
                field(&e["source"]),
                field(&e["revision"]),
                field(&e["license"]),
                field(&e["teacher"]),
                field(&e["teacher_license"]),
                if e["rom_eligible"].as_bool() == Some(true) { "yes" } else { "no" },
                field(&e["sha256"]),
                field(&e["obligations"]),
            )
            .unwrap();
        }
    }
    card.push_str("\nThe logged token count can restart on resume. No publication or redistribution conclusion is inferred.\n");
    Ok(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ckpt::Checkpoint;
    use std::path::PathBuf;

    const CORPUS: &[u8] = b"source\tfixture\nlicense\tCC0\n";
    const SMALL: Shape = Shape {
        dim: 4,
        hidden: 8,
        layers: 1,
        heads: 2,
        kv_heads: 1,
        vocab: 512,
        context: 8,
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "t4s-runs-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, relative: &str, contents: impl AsRef<[u8]>) {
            fs::write(self.0.join(relative), contents).unwrap();
        }

        fn complete(&self, replies: bool) {
            let tail = if replies {
                format!(
                    " loss=replies prompt_weight=0.2 replay_v1={} replay_rows=3 replay_template={}",
                    "1".repeat(64),
                    "2".repeat(64)
                )
            } else {
                String::new()
            };
            let config = format!(
                "T4SADAMW1 corpus={} init=scratch seed=18446744073709551615 steps=3 batch=4 seq=8 lr=0.001 wd=0.01 beta1=0.9 beta2=0.95 eps=1e-8 clip=1 warmup=0.05 floor=0.1 eval_every=2 eval_docs=2 shape={}{tail}\n",
                sha256_hex(CORPUS),
                SMALL.label()
            );
            self.write("config.txt", config);
            let cp = Checkpoint::blank(SMALL)
                .with_families(
                    &SMALL.families()[..crate::ckpt::TRAINABLE_FAMILIES]
                        .iter()
                        .map(|(_, words)| vec![0.0; *words])
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            let digest = sha256_hex(&cp);
            let mut log = format!("{HEADER}{}\n", if replies { REPLY_COLUMNS } else { "" });
            for (step, tokens) in [(2, 81), (3, 48)] {
                let name = step_name(step);
                self.write(&name, &cp);
                let tail = if replies { "\t0.56281\t0.89234" } else { "" };
                writeln!(log, "{step}\t0.000123\t0.52349\t0.88213\t0.91234\t{tokens}\t0.0\t1532\t{name} {digest}{tail}").unwrap();
            }
            self.write("log.tsv", log);
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(entries) = fs::read_dir(&self.0) {
                for entry in entries.flatten() {
                    let _ = fs::remove_file(entry.path());
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn complete_run_round_trips_and_never_replaces_receipt() {
        let fixture = Fixture::new();
        fixture.complete(true);
        let dir = &fixture.0;
        let artifacts = collect(dir).unwrap();
        assert_eq!(artifacts["status"], "complete");
        assert_eq!(artifacts["config_fields"]["replay_rows"], "3");
        let config = artifacts["config_line"].as_str().unwrap();
        for quota in [0, 4, 5] {
            assert!(
                Config::parse(
                    config
                        .replace("replay_rows=3", &format!("replay_rows={quota}"))
                        .as_bytes()
                )
                .is_err()
            );
        }
        assert!(Config::parse(config.replace(" replay_rows=3", "").as_bytes()).is_err());
        assert_eq!(artifacts["rows"][1]["tokens_as_logged"], 48);
        assert_eq!(artifacts["rows"][1]["dev_reply_bpb"], 0.89234);
        let proof = evidence(Some(CORPUS), None).unwrap();
        let first = publish(dir, artifacts.clone(), proof.clone()).unwrap();
        let published = fs::read(dir.join(RUN_JSON)).unwrap();
        assert_eq!(verify(dir, &artifacts).unwrap(), first);
        assert_eq!(publish(dir, artifacts.clone(), proof).unwrap(), first);
        assert_eq!(fs::read(dir.join(RUN_JSON)).unwrap(), published);
        assert_eq!(first["evidence"]["final_invocation_backend"], Value::Null);
        assert!(
            publish(
                dir,
                artifacts.clone(),
                evidence(Some(b"changed"), None).unwrap()
            )
            .is_err()
        );
        let original_log = fs::read(dir.join("log.tsv")).unwrap();
        let replacement = text(&original_log).unwrap().replace("0.91234", "0.91235");
        fixture.write("log.tsv", replacement);
        assert!(
            verify(dir, &collect(dir).unwrap())
                .unwrap_err()
                .contains("differs")
        );
        assert_eq!(fs::read(dir.join(RUN_JSON)).unwrap(), published);
    }

    #[test]
    fn partial_evidence_is_visible_without_publishing() {
        let fixture = Fixture::new();
        fixture.complete(false);
        let dir = &fixture.0;
        let original = fs::read_to_string(dir.join("log.tsv")).unwrap();
        let mut tail = original.lines().take(2).collect::<Vec<_>>().join("\n");
        tail.push_str("\n3\tbroken");
        fixture.write("log.tsv", tail);
        let receipt = collect(dir).unwrap();
        assert_eq!(receipt["status"], "partial");
        assert_eq!(receipt["partial_final_log_line"], true);
        assert!(receipt["unlogged_checkpoint_sha256"][step_name(3)].is_string());
        assert!(publish(dir, receipt, evidence(None, None).unwrap()).is_err());
        assert!(!dir.join(RUN_JSON).exists());
        fixture.write("log.tsv", original);
        fs::remove_file(dir.join(step_name(2))).unwrap();
        let receipt = collect(dir).unwrap();
        assert_eq!(receipt["missing_logged_checkpoints"], 1);
        assert_eq!(receipt["rows"][0]["checkpoint_verified"], false);
        fs::remove_file(dir.join("log.tsv")).unwrap();
        assert!(collect(dir).unwrap()["log_sha256"].is_null());
    }

    #[test]
    fn corrupt_checkpoint_log_and_shape_fail_closed() {
        let fixture = Fixture::new();
        fixture.complete(false);
        let dir = &fixture.0;
        let path = dir.join(step_name(3));
        let mut weights = fs::read(&path).unwrap();
        weights[28] ^= 1;
        fs::write(&path, &weights).unwrap();
        assert!(collect(dir).unwrap_err().contains("SHA-256 mismatch"));
        weights[..28].copy_from_slice(&[255; 28]);
        fs::write(&path, &weights).unwrap();
        assert!(collect(dir).unwrap_err().contains("nonpositive"));
        assert!(shape([i32::MAX; 7]).is_err());
        fixture.complete(false);
        let log = fs::read_to_string(dir.join("log.tsv")).unwrap();
        fixture.write("log.tsv", log.replace("0.91234", "NaN"));
        assert!(collect(dir).unwrap_err().contains("invalid dev BPB"));
        let log = log.replace("step0000003.bin", "../step0000003.bin");
        fixture.write("log.tsv", log);
        assert!(
            collect(dir)
                .unwrap_err()
                .contains("invalid checkpoint identity")
        );
    }

    #[test]
    fn pending_evaluation_blocks_backfill_even_when_log_looks_complete() {
        let fixture = Fixture::new();
        fixture.complete(true);
        fixture.write("eval.pending", "in flight");
        assert!(
            collect(&fixture.0)
                .unwrap_err()
                .contains("pending evaluation")
        );
        assert!(!fixture.0.join(RUN_JSON).exists());
    }

    #[test]
    fn only_parent_initialized_replay_records_a_parent_on_the_card() {
        for init in ["parent", "scratch"] {
            let fixture = Fixture::new();
            fixture.complete(true);
            let dir = &fixture.0;
            let config = fs::read_to_string(dir.join("config.txt")).unwrap();
            fixture.write(
                "config.txt",
                config.replace("init=scratch", &format!("init={init}")),
            );
            publish(dir, collect(dir).unwrap(), evidence(None, None).unwrap()).unwrap();
            let card = model_card(&["--run".into(), dir.to_string_lossy().into_owned()]).unwrap();
            assert!(card.contains("Replay rows per batch 3 of 4"));
            assert!(card.contains(&"1".repeat(64)));
            assert_eq!(card.contains(&"2".repeat(64)), init == "parent");
        }
    }

    #[test]
    fn end_of_run_records_observed_invocation_segments_and_rights() {
        let fixture = Fixture::new();
        fixture.complete(false);
        let dir = &fixture.0;
        let lock = optional_run_lock(dir, true).unwrap().unwrap();
        assert!(optional_run_lock(dir, false).is_err());
        let parent_sha = "a".repeat(64);
        record_segment(dir, 0, 2, 81, 0.5, "cpu", Some(&parent_sha), "paused").unwrap();
        record_segment(dir, 2, 3, 48, 0.25, "cpu", Some(&parent_sha), "completed").unwrap();
        finish(dir, "cpu", CORPUS, Some(&parent_sha)).unwrap();
        let receipt = verify(dir, &collect(dir).unwrap()).unwrap();
        assert_eq!(receipt["evidence"]["final_invocation_backend"], "cpu");
        assert!(is_sha(
            receipt["evidence"]["final_invocation_executable_sha256"]
                .as_str()
                .unwrap()
        ));
        assert_eq!(receipt["evidence"]["parent_checkpoint_sha256"], parent_sha);
        assert_eq!(receipt["evidence"]["actual_tokens_seen"], 129);
        assert_eq!(receipt["evidence"]["wall_seconds"], 0.75);
        assert_eq!(receipt["evidence"]["segments"].as_array().unwrap().len(), 2);
        assert_eq!(
            receipt["evidence"]["rights_manifest"][0]["rom_eligible"],
            true
        );
        drop(lock);

        let eval_path = dir.join("eval-receipt.txt");
        fs::write(&eval_path, "integer_bpb=0.90\n").unwrap();
        let rights_out = dir.join("rights.tsv");
        let card = model_card(&[
            "--run".into(),
            dir.to_string_lossy().into_owned(),
            "--eval".into(),
            eval_path.to_string_lossy().into_owned(),
            "--baseline".into(),
            "stories260K".into(),
            "--rights-out".into(),
            rights_out.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(card.contains("| 3 | 48 | 0.91234 | null |"));
        assert!(card.contains("Final invocation backend cpu"));
        assert!(card.contains("Actual segment tokens seen 129 in 0.750 s elapsed"));
        assert!(card.contains("## Invocation segments"));
        assert!(card.contains("## Rights manifest template (#49)"));
        assert!(card.contains("Named baseline: stories260K"));
        assert!(card.contains(&sha256_hex(b"integer_bpb=0.90\n")));
        let rights_tsv = fs::read_to_string(&rights_out).unwrap();
        assert!(rights_tsv.contains("fixture\tunknown\t") && rights_tsv.contains("\tCC0\t"));
    }

    #[test]
    fn rights_manifest_flags_share_alike_as_not_rom_eligible() {
        let sa = "file\tsha256\tstories\nwiki.txt\t".to_string()
            + &"b".repeat(64)
            + "\t10\n\nsource\twiki-mix\nrevision\t2026-12\nlicense\tCC-BY-SA-4.0\nteacher\tnone\nteacher_license\tn/a\nrole\tpretrain\n";
        let entries = rights_manifest_entries(&sa);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["rom_eligible"], false);
        assert!(
            entries[0]["obligations"]
                .as_str()
                .unwrap()
                .contains("#171")
        );
    }
}
