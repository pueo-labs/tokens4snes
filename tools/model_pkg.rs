//! Shared canonical model package contract (`t4s-pkg-v1`, #104).
//!
//! Used by both `tools/tokens4snes-cli` (`model check`, `model emit-asm`, `pack`,
//! `pkg-check`) and `tools/tokens4snes-train` (export validation).
//! Zero extra crate dependencies beyond `std` and `sha2`.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

pub const PKG_FORMAT: &str = "t4s-pkg-v1";
pub const ASM_TABLE_MAX_BYTES: usize = 4096;
pub const MAX_SCALE_SHIFT: u8 = 24;
pub const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_TENSOR_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ModelFamily {
    StockTransformer = 0,
    RecurrentText = 1,
    PicturePlanner = 2,
    Critic = 3,
    SpeechFrontend = 4,
    DecisionPolicy = 5,
    SongWriter = 6,
}

impl ModelFamily {
    #[allow(dead_code)]
    pub const ALL: [Self; 7] = [
        Self::StockTransformer,
        Self::RecurrentText,
        Self::PicturePlanner,
        Self::Critic,
        Self::SpeechFrontend,
        Self::DecisionPolicy,
        Self::SongWriter,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StockTransformer => "stock-transformer",
            Self::RecurrentText => "recurrent-text",
            Self::PicturePlanner => "picture-planner",
            Self::Critic => "critic",
            Self::SpeechFrontend => "speech-frontend",
            Self::DecisionPolicy => "decision-policy",
            Self::SongWriter => "song-writer",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "stock-transformer" => Ok(Self::StockTransformer),
            "recurrent-text" => Ok(Self::RecurrentText),
            "picture-planner" => Ok(Self::PicturePlanner),
            "critic" => Ok(Self::Critic),
            "speech-frontend" => Ok(Self::SpeechFrontend),
            "decision-policy" => Ok(Self::DecisionPolicy),
            "song-writer" => Ok(Self::SongWriter),
            other => Err(format!("unknown model family {other:?}")),
        }
    }

    pub fn id(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RoundingRule {
    HalfUpCarry = 0,
    HalfEven = 1,
    FloorShift = 2,
}

impl RoundingRule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HalfUpCarry => "half-up-carry",
            Self::HalfEven => "half-even",
            Self::FloorShift => "floor-shift",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "half-up-carry" => Ok(Self::HalfUpCarry),
            "half-even" => Ok(Self::HalfEven),
            "floor-shift" => Ok(Self::FloorShift),
            other => Err(format!("unknown rounding rule {other:?}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmitMode {
    RomPack,
    AsmTable,
}

impl EmitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RomPack => "rom-pack",
            Self::AsmTable => "asm-table",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "rom-pack" => Ok(Self::RomPack),
            "asm-table" => Ok(Self::AsmTable),
            other => Err(format!("unknown emit_mode {other:?}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorpusRole {
    Ship,
    Research,
    Synthetic,
}

impl CorpusRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ship => "ship",
            Self::Research => "research",
            Self::Synthetic => "synthetic",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "ship" => Ok(Self::Ship),
            "research" => Ok(Self::Research),
            "synthetic" => Ok(Self::Synthetic),
            other => Err(format!("unknown corpus_role {other:?}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TensorFormat {
    T3Gray,
    I8,
    U8,
    I16Le,
    U16Le,
    RowScaleU16U8,
}

impl TensorFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::T3Gray => "t3_gray",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::I16Le => "i16_le",
            Self::U16Le => "u16_le",
            Self::RowScaleU16U8 => "row_scale_u16_u8",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "t3_gray" => Ok(Self::T3Gray),
            "i8" => Ok(Self::I8),
            "u8" => Ok(Self::U8),
            "i16_le" => Ok(Self::I16Le),
            "u16_le" => Ok(Self::U16Le),
            "row_scale_u16_u8" => Ok(Self::RowScaleU16U8),
            other => Err(format!("unknown tensor format {other:?}")),
        }
    }

    pub fn expected_bytes(self, shape: &[usize]) -> Result<usize, String> {
        if shape.is_empty() || shape.contains(&0) {
            return Err(format!("tensor shape {:?} must have positive dimensions", shape));
        }
        match self {
            Self::T3Gray => {
                // Packed as [groups = cols / 3, stride_rows] where shape = [rows, cols] or [groups, stride].
                if shape.len() != 2 {
                    return Err(format!("t3_gray requires 2D shape [rows, cols], got {:?}", shape));
                }
                let (rows, cols) = (shape[0], shape[1]);
                if !cols.is_multiple_of(3) {
                    return Err(format!("t3_gray cols={cols} must be a multiple of 3"));
                }
                let groups = cols / 3;
                rows.checked_mul(groups)
                    .ok_or_else(|| "t3_gray byte count overflow".into())
            }
            Self::I8 | Self::U8 => shape
                .iter()
                .try_fold(1usize, |acc, &d| acc.checked_mul(d))
                .ok_or_else(|| "byte count overflow".into()),
            Self::I16Le | Self::U16Le => shape
                .iter()
                .try_fold(2usize, |acc, &d| acc.checked_mul(d))
                .ok_or_else(|| "byte count overflow".into()),
            Self::RowScaleU16U8 => {
                if shape.len() != 1 {
                    return Err(format!(
                        "row_scale_u16_u8 requires 1D shape [rows], got {:?}",
                        shape
                    ));
                }
                shape[0]
                    .checked_mul(3)
                    .ok_or_else(|| "row_scale_u16_u8 byte count overflow".into())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerOp {
    Embed,
    Ngram,
    T3Proj,
    I8Proj,
    MinGru,
    TokenShift,
    RmsNorm,
    Relu2,
    AttnI8,
    HeadT3,
    HeadI8,
    Lut,
    TableLookup,
}

impl LayerOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Embed => "embed",
            Self::Ngram => "ngram",
            Self::T3Proj => "t3_proj",
            Self::I8Proj => "i8_proj",
            Self::MinGru => "mingru",
            Self::TokenShift => "token_shift",
            Self::RmsNorm => "rmsnorm",
            Self::Relu2 => "relu2",
            Self::AttnI8 => "attn_i8",
            Self::HeadT3 => "head_t3",
            Self::HeadI8 => "head_i8",
            Self::Lut => "lut",
            Self::TableLookup => "table_lookup",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "embed" => Ok(Self::Embed),
            "ngram" => Ok(Self::Ngram),
            "t3_proj" => Ok(Self::T3Proj),
            "i8_proj" => Ok(Self::I8Proj),
            "mingru" => Ok(Self::MinGru),
            "token_shift" => Ok(Self::TokenShift),
            "rmsnorm" => Ok(Self::RmsNorm),
            "relu2" => Ok(Self::Relu2),
            "attn_i8" => Ok(Self::AttnI8),
            "head_t3" => Ok(Self::HeadT3),
            "head_i8" => Ok(Self::HeadI8),
            "lut" => Ok(Self::Lut),
            "table_lookup" => Ok(Self::TableLookup),
            other => Err(format!("unknown layer op {other:?}")),
        }
    }

    pub fn is_t3_matvec(self) -> bool {
        matches!(self, Self::T3Proj | Self::HeadT3)
    }

    pub fn is_i8_matvec(self) -> bool {
        matches!(self, Self::I8Proj | Self::HeadI8)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedBinding {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusDocBinding {
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerSpec {
    pub index: usize,
    pub op: LayerOp,
    pub rows: usize,
    pub cols: usize,
    pub format: TensorFormat,
    pub shift: u8,
    pub accum_bound: u64,
    pub tensor_name: String,
    pub scale_tensor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TensorSpec {
    pub name: String,
    pub rel_path: String,
    pub format: TensorFormat,
    pub shape: Vec<usize>,
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub family: ModelFamily,
    pub name: String,
    pub rounding: RoundingRule,
    pub act_frac_bits: u8,
    pub logit_frac_bits: u8,
    pub accum_bits: u8,
    pub symbol_set_name: String,
    pub symbol_set_size: usize,
    pub symbol_set_sha256: String,
    pub emit_mode: EmitMode,
    pub recipe: String,
    pub seed: u64,
    pub trainer_rev: String,
    pub backend: String,
    pub optimizer: String,
    pub schedule: String,
    pub updates: u64,
    pub parent_sha256: Option<String>,
    pub corpus_source: String,
    pub corpus_rev: String,
    pub corpus_license: String,
    pub corpus_role: CorpusRole,
    pub corpus_split_rule: String,
    pub corpus_sha256: String,
    pub teacher_spec: String,
    pub judge_rubric: String,
    pub eval_dev_summary: String,
    pub eval_sealed_sha256: Option<String>,
    pub sealed: Vec<SealedBinding>,
    pub corpus_docs: Vec<CorpusDocBinding>,
    pub layers: Vec<LayerSpec>,
    pub tensors: Vec<TensorSpec>,
}

#[derive(Clone, Debug)]
pub struct VerifiedPackage {
    pub manifest_path: PathBuf,
    pub manifest_sha256: String,
    pub manifest: PackageManifest,
    pub tensor_bytes: BTreeMap<String, Vec<u8>>,
    pub total_tensor_bytes: usize,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn is_sha256_lower(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_valid_ident(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn validate_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('\\') || rel.contains('\\') {
        return Err(format!("tensor path {rel:?} must be a clean relative POSIX path"));
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err(format!("tensor path {rel:?} must not be absolute"));
    }
    for c in p.components() {
        match c {
            Component::Normal(_) => {}
            _ => return Err(format!("tensor path {rel:?} contains disallowed component")),
        }
    }
    Ok(())
}

fn parse_shape(s: &str) -> Result<Vec<usize>, String> {
    let mut dims = Vec::new();
    for part in s.split('x') {
        let d: usize = part
            .parse()
            .map_err(|_| format!("invalid shape dimension {part:?} in {s:?}"))?;
        if d == 0 {
            return Err(format!("zero dimension in shape {s:?}"));
        }
        dims.push(d);
    }
    if dims.is_empty() {
        return Err("empty tensor shape".into());
    }
    Ok(dims)
}

fn format_shape(shape: &[usize]) -> String {
    shape
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("x")
}

impl PackageManifest {
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(&mut out, "format\t{PKG_FORMAT}");
        let _ = writeln!(&mut out, "family\t{}", self.family.as_str());
        let _ = writeln!(&mut out, "family_id\t{}", self.family.id());
        let _ = writeln!(&mut out, "name\t{}", self.name);
        let _ = writeln!(&mut out, "rounding\t{}", self.rounding.as_str());
        let _ = writeln!(&mut out, "act_frac_bits\t{}", self.act_frac_bits);
        let _ = writeln!(&mut out, "logit_frac_bits\t{}", self.logit_frac_bits);
        let _ = writeln!(&mut out, "accum_bits\t{}", self.accum_bits);
        let _ = writeln!(&mut out, "symbol_set_name\t{}", self.symbol_set_name);
        let _ = writeln!(&mut out, "symbol_set_size\t{}", self.symbol_set_size);
        let _ = writeln!(&mut out, "symbol_set_sha256\t{}", self.symbol_set_sha256);
        let _ = writeln!(&mut out, "emit_mode\t{}", self.emit_mode.as_str());
        let _ = writeln!(&mut out, "recipe\t{}", self.recipe);
        let _ = writeln!(&mut out, "seed\t{}", self.seed);
        let _ = writeln!(&mut out, "trainer_rev\t{}", self.trainer_rev);
        let _ = writeln!(&mut out, "backend\t{}", self.backend);
        let _ = writeln!(&mut out, "optimizer\t{}", self.optimizer);
        let _ = writeln!(&mut out, "schedule\t{}", self.schedule);
        let _ = writeln!(&mut out, "updates\t{}", self.updates);
        let _ = writeln!(
            &mut out,
            "parent_sha256\t{}",
            self.parent_sha256.as_deref().unwrap_or("none")
        );
        let _ = writeln!(&mut out, "corpus_source\t{}", self.corpus_source);
        let _ = writeln!(&mut out, "corpus_rev\t{}", self.corpus_rev);
        let _ = writeln!(&mut out, "corpus_license\t{}", self.corpus_license);
        let _ = writeln!(&mut out, "corpus_role\t{}", self.corpus_role.as_str());
        let _ = writeln!(&mut out, "corpus_split_rule\t{}", self.corpus_split_rule);
        let _ = writeln!(&mut out, "corpus_sha256\t{}", self.corpus_sha256);
        let _ = writeln!(&mut out, "teacher_spec\t{}", self.teacher_spec);
        let _ = writeln!(&mut out, "judge_rubric\t{}", self.judge_rubric);
        let _ = writeln!(&mut out, "eval_dev_summary\t{}", self.eval_dev_summary);
        let _ = writeln!(
            &mut out,
            "eval_sealed_sha256\t{}",
            self.eval_sealed_sha256.as_deref().unwrap_or("none")
        );
        for s in &self.sealed {
            let _ = writeln!(&mut out, "sealed\t{}\t{}", s.path, s.sha256);
        }
        for doc in &self.corpus_docs {
            let _ = writeln!(&mut out, "corpus_doc\t{}\t{}", doc.name, doc.sha256);
        }
        for l in &self.layers {
            let _ = writeln!(
                &mut out,
                "layer\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                l.index,
                l.op.as_str(),
                l.rows,
                l.cols,
                l.format.as_str(),
                l.shift,
                l.accum_bound,
                l.tensor_name,
                l.scale_tensor.as_deref().unwrap_or("none")
            );
        }
        for t in &self.tensors {
            let _ = writeln!(
                &mut out,
                "tensor\t{}\t{}\t{}\t{}\t{}\t{}",
                t.name,
                t.rel_path,
                t.format.as_str(),
                format_shape(&t.shape),
                t.bytes,
                t.sha256
            );
        }
        out
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut scalars: BTreeMap<String, String> = BTreeMap::new();
        let mut sealed = Vec::new();
        let mut corpus_docs = Vec::new();
        let mut layers = Vec::new();
        let mut tensors = Vec::new();

        for (line_no, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            let tag = cols[0];
            match tag {
                "sealed" => {
                    if cols.len() != 3 {
                        return Err(format!("line {}: sealed expects 3 columns", line_no + 1));
                    }
                    if !is_sha256_lower(cols[2]) {
                        return Err(format!(
                            "line {}: invalid sealed SHA-256 {:?}",
                            line_no + 1,
                            cols[2]
                        ));
                    }
                    sealed.push(SealedBinding {
                        path: cols[1].to_string(),
                        sha256: cols[2].to_string(),
                    });
                }
                "corpus_doc" => {
                    if cols.len() != 3 {
                        return Err(format!("line {}: corpus_doc expects 3 columns", line_no + 1));
                    }
                    if !is_sha256_lower(cols[2]) {
                        return Err(format!(
                            "line {}: invalid corpus_doc SHA-256 {:?}",
                            line_no + 1,
                            cols[2]
                        ));
                    }
                    corpus_docs.push(CorpusDocBinding {
                        name: cols[1].to_string(),
                        sha256: cols[2].to_string(),
                    });
                }
                "layer" => {
                    if cols.len() != 10 {
                        return Err(format!("line {}: layer expects 10 columns", line_no + 1));
                    }
                    let index: usize = cols[1]
                        .parse()
                        .map_err(|_| format!("line {}: invalid layer index", line_no + 1))?;
                    let op = LayerOp::parse(cols[2])
                        .map_err(|e| format!("line {}: {e}", line_no + 1))?;
                    let rows: usize = cols[3]
                        .parse()
                        .map_err(|_| format!("line {}: invalid layer rows", line_no + 1))?;
                    let cols_dim: usize = cols[4]
                        .parse()
                        .map_err(|_| format!("line {}: invalid layer cols", line_no + 1))?;
                    let format = TensorFormat::parse(cols[5])
                        .map_err(|e| format!("line {}: {e}", line_no + 1))?;
                    let shift: u8 = cols[6]
                        .parse()
                        .map_err(|_| format!("line {}: invalid layer shift", line_no + 1))?;
                    let accum_bound: u64 = cols[7]
                        .parse()
                        .map_err(|_| format!("line {}: invalid layer accum_bound", line_no + 1))?;
                    let tensor_name = cols[8].to_string();
                    let scale_tensor = if cols[9] == "none" {
                        None
                    } else {
                        Some(cols[9].to_string())
                    };
                    layers.push(LayerSpec {
                        index,
                        op,
                        rows,
                        cols: cols_dim,
                        format,
                        shift,
                        accum_bound,
                        tensor_name,
                        scale_tensor,
                    });
                }
                "tensor" => {
                    if cols.len() != 7 {
                        return Err(format!("line {}: tensor expects 7 columns", line_no + 1));
                    }
                    let name = cols[1].to_string();
                    let rel_path = cols[2].to_string();
                    let format = TensorFormat::parse(cols[3])
                        .map_err(|e| format!("line {}: {e}", line_no + 1))?;
                    let shape =
                        parse_shape(cols[4]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                    let bytes: usize = cols[5]
                        .parse()
                        .map_err(|_| format!("line {}: invalid tensor byte count", line_no + 1))?;
                    let sha256 = cols[6].to_string();
                    if !is_sha256_lower(&sha256) {
                        return Err(format!(
                            "line {}: invalid tensor SHA-256 {sha256:?}",
                            line_no + 1
                        ));
                    }
                    tensors.push(TensorSpec {
                        name,
                        rel_path,
                        format,
                        shape,
                        bytes,
                        sha256,
                    });
                }
                _ => {
                    if cols.len() != 2 {
                        return Err(format!(
                            "line {}: scalar field {tag:?} expects 2 columns, found {}",
                            line_no + 1,
                            cols.len()
                        ));
                    }
                    if scalars.insert(tag.to_string(), cols[1].to_string()).is_some() {
                        return Err(format!("line {}: duplicate field {tag:?}", line_no + 1));
                    }
                }
            }
        }

        let req = |k: &str| -> Result<String, String> {
            scalars
                .get(k)
                .cloned()
                .ok_or_else(|| format!("manifest missing required field {k:?}"))
        };
        let format = req("format")?;
        if format != PKG_FORMAT {
            return Err(format!("unsupported manifest format {format:?} (expected {PKG_FORMAT})"));
        }
        let family = ModelFamily::parse(&req("family")?)?;
        let family_id: u8 = req("family_id")?
            .parse()
            .map_err(|_| "invalid family_id".to_string())?;
        if family_id != family.id() {
            return Err(format!(
                "family_id {family_id} does not match family {} ({})",
                family.as_str(),
                family.id()
            ));
        }
        let name = req("name")?;
        if !is_valid_ident(&name, 48) {
            return Err(format!("invalid package name {name:?}"));
        }
        let rounding = RoundingRule::parse(&req("rounding")?)?;
        let act_frac_bits: u8 = req("act_frac_bits")?
            .parse()
            .map_err(|_| "invalid act_frac_bits".to_string())?;
        let logit_frac_bits: u8 = req("logit_frac_bits")?
            .parse()
            .map_err(|_| "invalid logit_frac_bits".to_string())?;
        let accum_bits: u8 = req("accum_bits")?
            .parse()
            .map_err(|_| "invalid accum_bits".to_string())?;
        if act_frac_bits > 15 || logit_frac_bits > 15 || !matches!(accum_bits, 16 | 24 | 32) {
            return Err(format!(
                "invalid fixed-point bounds act_frac_bits={act_frac_bits} logit_frac_bits={logit_frac_bits} accum_bits={accum_bits}"
            ));
        }
        let symbol_set_name = req("symbol_set_name")?;
        let symbol_set_size: usize = req("symbol_set_size")?
            .parse()
            .map_err(|_| "invalid symbol_set_size".to_string())?;
        if symbol_set_size == 0 || symbol_set_size > 4096 {
            return Err(format!("symbol_set_size {symbol_set_size} out of 1..=4096"));
        }
        let symbol_set_sha256 = req("symbol_set_sha256")?;
        if !is_sha256_lower(&symbol_set_sha256) {
            return Err("invalid symbol_set_sha256".into());
        }
        let emit_mode = EmitMode::parse(&req("emit_mode")?)?;
        let recipe = req("recipe")?;
        let seed: u64 = req("seed")?
            .parse()
            .map_err(|_| "invalid seed".to_string())?;
        let trainer_rev = req("trainer_rev")?;
        let backend = req("backend")?;
        if !matches!(
            backend.as_str(),
            "cpu" | "cuda" | "rocm" | "vulkan" | "metal" | "synthetic"
        ) {
            return Err(format!("unsupported backend {backend:?}"));
        }
        let optimizer = req("optimizer")?;
        let schedule = req("schedule")?;
        let updates: u64 = req("updates")?
            .parse()
            .map_err(|_| "invalid updates".to_string())?;
        let parent_raw = req("parent_sha256")?;
        let parent_sha256 = if parent_raw == "none" {
            None
        } else if is_sha256_lower(&parent_raw) {
            Some(parent_raw)
        } else {
            return Err("invalid parent_sha256".into());
        };
        let corpus_source = req("corpus_source")?;
        let corpus_rev = req("corpus_rev")?;
        let corpus_license = req("corpus_license")?;
        let corpus_role = CorpusRole::parse(&req("corpus_role")?)?;
        let corpus_split_rule = req("corpus_split_rule")?;
        let corpus_sha256 = req("corpus_sha256")?;
        if !is_sha256_lower(&corpus_sha256) {
            return Err("invalid corpus_sha256".into());
        }
        let teacher_spec = req("teacher_spec")?;
        let judge_rubric = req("judge_rubric")?;
        let eval_dev_summary = req("eval_dev_summary")?;
        let sealed_eval_raw = req("eval_sealed_sha256")?;
        let eval_sealed_sha256 = if sealed_eval_raw == "none" {
            None
        } else if is_sha256_lower(&sealed_eval_raw) {
            Some(sealed_eval_raw)
        } else {
            return Err("invalid eval_sealed_sha256".into());
        };

        if sealed.is_empty() {
            return Err("manifest must declare at least one sealed-set digest (#88)".into());
        }
        if layers.is_empty() {
            return Err("manifest must declare at least one layer".into());
        }
        if tensors.is_empty() {
            return Err("manifest must declare at least one tensor".into());
        }

        // Check for unknown scalar keys so typos never silently pass.
        const ALLOWED_KEYS: &[&str] = &[
            "format",
            "family",
            "family_id",
            "name",
            "rounding",
            "act_frac_bits",
            "logit_frac_bits",
            "accum_bits",
            "symbol_set_name",
            "symbol_set_size",
            "symbol_set_sha256",
            "emit_mode",
            "recipe",
            "seed",
            "trainer_rev",
            "backend",
            "optimizer",
            "schedule",
            "updates",
            "parent_sha256",
            "corpus_source",
            "corpus_rev",
            "corpus_license",
            "corpus_role",
            "corpus_split_rule",
            "corpus_sha256",
            "teacher_spec",
            "judge_rubric",
            "eval_dev_summary",
            "eval_sealed_sha256",
        ];
        for k in scalars.keys() {
            if !ALLOWED_KEYS.contains(&k.as_str()) {
                return Err(format!("unknown manifest field {k:?}"));
            }
        }

        Ok(Self {
            family,
            name,
            rounding,
            act_frac_bits,
            logit_frac_bits,
            accum_bits,
            symbol_set_name,
            symbol_set_size,
            symbol_set_sha256,
            emit_mode,
            recipe,
            seed,
            trainer_rev,
            backend,
            optimizer,
            schedule,
            updates,
            parent_sha256,
            corpus_source,
            corpus_rev,
            corpus_license,
            corpus_role,
            corpus_split_rule,
            corpus_sha256,
            teacher_spec,
            judge_rubric,
            eval_dev_summary,
            eval_sealed_sha256,
            sealed,
            corpus_docs,
            layers,
            tensors,
        })
    }
}

fn read_regular_capped(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let lmeta = fs::symlink_metadata(path)
        .map_err(|e| format!("{label} ({}): {e}", path.display()))?;
    if lmeta.file_type().is_symlink() {
        return Err(format!("{label} ({}): symlinks are not allowed", path.display()));
    }
    if !lmeta.file_type().is_file() {
        return Err(format!("{label} ({}): expected a regular file", path.display()));
    }
    if lmeta.len() > max_bytes {
        return Err(format!(
            "{label}: file size {} exceeds limit {max_bytes}",
            lmeta.len()
        ));
    }
    let file = fs::File::open(path)
        .map_err(|e| format!("open {label} ({}): {e}", path.display()))?;
    let fmeta = file
        .metadata()
        .map_err(|e| format!("stat {label} ({}): {e}", path.display()))?;
    if !fmeta.file_type().is_file() {
        return Err(format!("{label} ({}): expected a regular file", path.display()));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read {label} ({}): {e}", path.display()))?;
    if (bytes.len() as u64) > max_bytes {
        return Err(format!(
            "{label}: file grew past limit {max_bytes} bytes"
        ));
    }
    Ok(bytes)
}

/// Validate a manifest file and every referenced little-endian tensor file on disk.
pub fn check_package(manifest_path: &Path) -> Result<VerifiedPackage, String> {
    let raw_manifest = read_regular_capped(manifest_path, MAX_MANIFEST_BYTES, "manifest")?;
    let manifest_sha256 = sha256_hex(&raw_manifest);
    let text = std::str::from_utf8(&raw_manifest)
        .map_err(|_| format!("manifest {} is not valid UTF-8", manifest_path.display()))?;
    let manifest = PackageManifest::parse(text)?;
    let root = manifest_path.parent().unwrap_or_else(|| Path::new("."));

    // 1. Validate every tensor entry: unique name, safe path, exact byte length, SHA-256, and domain invariants.
    let mut tensor_map: BTreeMap<String, &TensorSpec> = BTreeMap::new();
    let mut tensor_bytes: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_tensor_bytes = 0usize;

    for t in &manifest.tensors {
        if !is_valid_ident(&t.name, 48) {
            return Err(format!("invalid tensor name {:?}", t.name));
        }
        if tensor_map.insert(t.name.clone(), t).is_some() {
            return Err(format!("duplicate tensor name {:?}", t.name));
        }
        validate_rel_path(&t.rel_path)?;
        let expected_len = t.format.expected_bytes(&t.shape)?;
        if expected_len != t.bytes {
            return Err(format!(
                "tensor {:?}: declared bytes {} != expected {} for {:?} {:?}",
                t.name, t.bytes, expected_len, t.format, t.shape
            ));
        }
        let full = root.join(&t.rel_path);
        let bytes = read_regular_capped(
            &full,
            MAX_TENSOR_FILE_BYTES,
            &format!("tensor {:?}", t.name),
        )?;
        if bytes.len() != t.bytes {
            return Err(format!(
                "tensor {:?}: file length {} != manifest bytes {}",
                t.name,
                bytes.len(),
                t.bytes
            ));
        }
        let actual_hash = sha256_hex(&bytes);
        if actual_hash != t.sha256 {
            return Err(format!(
                "tensor {:?}: SHA-256 mismatch (manifest {}, file {actual_hash})",
                t.name, t.sha256
            ));
        }
        validate_tensor_domain(&t.name, t.format, &bytes)?;
        total_tensor_bytes = total_tensor_bytes
            .checked_add(bytes.len())
            .ok_or_else(|| "total tensor bytes overflow".to_string())?;
        tensor_bytes.insert(t.name.clone(), bytes);
    }

    if manifest.emit_mode == EmitMode::AsmTable && total_tensor_bytes > ASM_TABLE_MAX_BYTES {
        return Err(format!(
            "emit_mode=asm-table requires total payload <= {ASM_TABLE_MAX_BYTES} bytes, got {total_tensor_bytes}"
        ));
    }

    // 2. Validate every layer: contiguous indexing, referenced tensors, shape agreement, and worst-case accumulator bounds.
    let mut seen_indices = BTreeSet::new();
    for (pos, l) in manifest.layers.iter().enumerate() {
        if l.index != pos || !seen_indices.insert(l.index) {
            return Err(format!(
                "layer indices must be contiguous 0..N-1 (found {} at position {pos})",
                l.index
            ));
        }
        if l.rows == 0 || l.cols == 0 {
            return Err(format!("layer {}: rows/cols must be positive", l.index));
        }
        if l.shift > MAX_SCALE_SHIFT {
            return Err(format!(
                "layer {}: shift {} exceeds {MAX_SCALE_SHIFT}",
                l.index, l.shift
            ));
        }
        let t = tensor_map
            .get(&l.tensor_name)
            .ok_or_else(|| format!("layer {}: unknown tensor {:?}", l.index, l.tensor_name))?;
        if t.format != l.format {
            return Err(format!(
                "layer {}: format {:?} differs from tensor {:?} format {:?}",
                l.index, l.format, t.name, t.format
            ));
        }
        if l.op.is_t3_matvec() {
            if l.format != TensorFormat::T3Gray {
                return Err(format!("layer {}: T3 op requires t3_gray format", l.index));
            }
            if !l.cols.is_multiple_of(3) {
                return Err(format!(
                    "layer {}: T3 cols={} must be a multiple of 3",
                    l.index, l.cols
                ));
            }
            if t.shape != [l.rows, l.cols] {
                return Err(format!(
                    "layer {}: T3 shape [{}, {}] differs from tensor {:?} shape {:?}",
                    l.index, l.rows, l.cols, t.name, t.shape
                ));
            }
            let worst_dot = (l.cols as u64) * 127;
            if worst_dot >= 32768 {
                return Err(format!(
                    "layer {}: T3 worst-case bias/dot {worst_dot} >= 32768 overflows signed 16-bit T3 accumulator",
                    l.index
                ));
            }
            if l.accum_bound < worst_dot || l.accum_bound > 32767 {
                return Err(format!(
                    "layer {}: T3 accum_bound {} outside safe [{worst_dot}..=32767]",
                    l.index, l.accum_bound
                ));
            }
        } else if l.op.is_i8_matvec() {
            if l.format != TensorFormat::I8 {
                return Err(format!("layer {}: int8 op requires i8 format", l.index));
            }
            if t.shape != [l.rows, l.cols] {
                return Err(format!(
                    "layer {}: int8 shape [{}, {}] differs from tensor {:?} shape {:?}",
                    l.index, l.rows, l.cols, t.name, t.shape
                ));
            }
            let worst_dot = (l.cols as u64) * 127 * 127;
            let max_acc = match manifest.accum_bits {
                16 => 32_767u64,
                24 => 8_388_607u64,
                32 => i32::MAX as u64,
                _ => 0,
            };
            if worst_dot > max_acc {
                return Err(format!(
                    "layer {}: int8 worst-case dot {worst_dot} exceeds {}-bit signed accumulator ({max_acc})",
                    l.index, manifest.accum_bits
                ));
            }
            if l.accum_bound < worst_dot || l.accum_bound > max_acc {
                return Err(format!(
                    "layer {}: int8 accum_bound {} outside safe [{worst_dot}..={max_acc}]",
                    l.index, l.accum_bound
                ));
            }
        }

        if let Some(scale_name) = &l.scale_tensor {
            let st = tensor_map.get(scale_name).ok_or_else(|| {
                format!("layer {}: unknown scale_tensor {scale_name:?}", l.index)
            })?;
            if st.format != TensorFormat::RowScaleU16U8 {
                return Err(format!(
                    "layer {}: scale_tensor {scale_name:?} must use row_scale_u16_u8",
                    l.index
                ));
            }
            if st.shape != [l.rows] {
                return Err(format!(
                    "layer {}: scale_tensor {scale_name:?} rows {:?} != layer rows {}",
                    l.index, st.shape, l.rows
                ));
            }
            let sbytes = &tensor_bytes[scale_name];
            for r in 0..l.rows {
                let num = u16::from_le_bytes([sbytes[r * 3], sbytes[r * 3 + 1]]);
                let sh = sbytes[r * 3 + 2];
                let worst_scaled = (l.accum_bound.saturating_mul(u64::from(num))) >> sh;
                if worst_scaled > i32::MAX as u64 {
                    return Err(format!(
                        "layer {} row {r}: scaled worst-case {worst_scaled} exceeds i32",
                        l.index
                    ));
                }
            }
        }
    }

    // 3. Check duplicate sealed bindings.
    let mut seen_sealed = BTreeSet::new();
    for s in &manifest.sealed {
        if !seen_sealed.insert(s.path.as_str()) {
            return Err(format!("duplicate sealed binding {:?}", s.path));
        }
    }

    Ok(VerifiedPackage {
        manifest_path: manifest_path.to_path_buf(),
        manifest_sha256,
        manifest,
        tensor_bytes,
        total_tensor_bytes,
    })
}

fn validate_tensor_domain(name: &str, format: TensorFormat, bytes: &[u8]) -> Result<(), String> {
    match format {
        TensorFormat::T3Gray => {
            for (idx, &b) in bytes.iter().enumerate() {
                if !b.is_multiple_of(2) || b > 52 {
                    return Err(format!(
                        "tensor {name:?}: byte {idx} value {b} is not a valid T3 Gray index (even 0..=52)"
                    ));
                }
            }
        }
        TensorFormat::RowScaleU16U8 => {
            if !bytes.len().is_multiple_of(3) {
                return Err(format!("tensor {name:?}: row_scale_u16_u8 length must be a multiple of 3"));
            }
            for (r, chunk) in bytes.as_chunks::<3>().0.iter().enumerate() {
                let num = u16::from_le_bytes([chunk[0], chunk[1]]);
                let shift = chunk[2];
                if num == 0 {
                    return Err(format!("tensor {name:?} row {r}: scale numerator must be > 0"));
                }
                if shift > MAX_SCALE_SHIFT {
                    return Err(format!(
                        "tensor {name:?} row {r}: scale shift {shift} exceeds {MAX_SCALE_SHIFT}"
                    ));
                }
            }
        }
        TensorFormat::I8 | TensorFormat::U8 | TensorFormat::I16Le | TensorFormat::U16Le => {}
    }
    Ok(())
}

/// Emit deterministic original ca65 `.byte` tables for small models (`emit_mode=asm-table`).
pub fn emit_asm_tables(pkg: &VerifiedPackage) -> Result<String, String> {
    if pkg.manifest.emit_mode != EmitMode::AsmTable {
        return Err(format!(
            "package {:?} has emit_mode={}, expected asm-table",
            pkg.manifest.name,
            pkg.manifest.emit_mode.as_str()
        ));
    }
    if pkg.total_tensor_bytes > ASM_TABLE_MAX_BYTES {
        return Err(format!(
            "package {:?} payload {} exceeds asm-table cap {ASM_TABLE_MAX_BYTES}",
            pkg.manifest.name, pkg.total_tensor_bytes
        ));
    }
    let mut out = String::new();
    let _ = writeln!(&mut out, "; Generated from t4s-pkg-v1 manifest {:?}", pkg.manifest.name);
    let _ = writeln!(&mut out, "; family: {} ({})", pkg.manifest.family.as_str(), pkg.manifest.family.id());
    let _ = writeln!(&mut out, "; manifest_sha256: {}", pkg.manifest_sha256);
    let _ = writeln!(&mut out, "; total_bytes: {}", pkg.total_tensor_bytes);
    let _ = writeln!(&mut out, ".segment \"RODATA\"");
    let prefix = sanitize_label(&pkg.manifest.name);
    for t in &pkg.manifest.tensors {
        let label = format!("pkg_{prefix}_{}", sanitize_label(&t.name));
        let bytes = &pkg.tensor_bytes[&t.name];
        let _ = writeln!(
            &mut out,
            "; tensor {} ({}, {} bytes, sha256={})",
            t.name,
            t.format.as_str(),
            bytes.len(),
            t.sha256
        );
        let _ = writeln!(&mut out, "{label}:");
        for chunk in bytes.chunks(16) {
            let hex: Vec<String> = chunk.iter().map(|b| format!("${b:02x}")).collect();
            let _ = writeln!(&mut out, "    .byte {}", hex.join(", "));
        }
    }
    Ok(out)
}

fn sanitize_label(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { b as char } else { '_' })
        .collect()
}

/// Apply per-row integer scaling with the package rounding contract (#94).
pub fn scale_accum(acc: i32, num: u16, shift: u8, rounding: RoundingRule) -> i16 {
    let prod = i64::from(acc) * i64::from(num);
    let shifted = if shift == 0 {
        prod
    } else {
        match rounding {
            RoundingRule::FloorShift => prod >> shift,
            RoundingRule::HalfUpCarry => {
                // Single-rounding half-up-carry matching 65816 arithmetic right shift + carry-out (#94).
                let bias = 1i64 << (shift - 1);
                (prod + bias) >> shift
            }
            RoundingRule::HalfEven => {
                let half = 1i64 << (shift - 1);
                let mask = (1i64 << shift) - 1;
                let rem = prod & mask;
                let q = prod >> shift;
                if rem > half || (rem == half && (q & 1) != 0) {
                    q + 1
                } else {
                    q
                }
            }
        }
    };
    shifted.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
}
