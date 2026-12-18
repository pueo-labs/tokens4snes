//! Model package checker (`model check`), generated table emitter (`model emit-asm`),
//! board packer (`pack`), bit-exact Rust integer references for all 7 families, and
//! dual-core CI verification (`pkg-check`, #104).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::audit::find_tool;
use crate::emu;
use crate::flag_path;
use crate::flag_value;
use crate::macbench::run_tool;
use crate::model_pkg::{
    self, CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
    SealedBinding, TensorFormat, TensorSpec, VerifiedPackage, scale_accum, sha256_hex,
};
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};

const MARKER: &[u8] = b"TOKENS4SNES-PKG-RUNTIME\0";

// Descriptor slots matching src/pkg_runtime.s
const SLOT_LUTS: usize = 0;
const SLOT_INPUT: usize = 1;
const SLOT_INIT: usize = 2;
const SLOT_EMB: usize = 3;
const SLOT_NGRAM_BI: usize = 4;
const SLOT_NGRAM_TR: usize = 5;
const SLOT_W0: usize = 6;
const SLOT_W1: usize = 7;
const SLOT_W2: usize = 8;
const SLOT_W3: usize = 9;
const SLOT_W4: usize = 10;
const SLOT_W5: usize = 11;
const SLOT_W6: usize = 12;
const SLOT_W7: usize = 13;
const SLOT_S0: usize = 14;
const SLOT_WHEAD_R: usize = 22;
const SLOT_SHEAD_R: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetBoard {
    LoRom256,
    HiRom4M,
    ExHiRom6M,
}

impl TargetBoard {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "lorom" | "lorom256" => Ok(Self::LoRom256),
            "hirom" | "hirom4m" => Ok(Self::HiRom4M),
            "exhirom" | "exhirom6m" => Ok(Self::ExHiRom6M),
            other => Err(format!(
                "unknown board {other:?}; expected lorom256, hirom4m, or exhirom6m"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::LoRom256 => "lorom256",
            Self::HiRom4M => "hirom4m",
            Self::ExHiRom6M => "exhirom6m",
        }
    }

    fn board_map_def(self) -> usize {
        match self {
            Self::LoRom256 => 0,
            Self::HiRom4M => 1,
            Self::ExHiRom6M => 2,
        }
    }

    fn cfg_rel(self) -> &'static str {
        match self {
            Self::LoRom256 => "cfg/lorom256.cfg",
            Self::HiRom4M => "cfg/hirom4m.cfg",
            Self::ExHiRom6M => "cfg/exhirom6m.cfg",
        }
    }

    fn rom_map(self) -> RomMap {
        match self {
            Self::LoRom256 => RomMap::Lo,
            Self::HiRom4M => RomMap::Hi,
            Self::ExHiRom6M => RomMap::ExHi,
        }
    }

    fn hdr_bank(self) -> u8 {
        match self {
            Self::LoRom256 => 0x01,
            Self::HiRom4M | Self::ExHiRom6M => 0x81,
        }
    }
}

#[derive(Clone, Copy)]
struct Placement {
    bank: u8,
    addr: u16,
    file_off: usize,
    len: usize,
}

struct BankAllocator {
    board: TargetBoard,
    rom_len: usize,
    bank: u8,
    addr: u32,
    upper_exhi: bool,
}

impl BankAllocator {
    fn new(board: TargetBoard, rom_len: usize, place_upper_exhi: bool) -> Result<Self, String> {
        if place_upper_exhi && board != TargetBoard::ExHiRom6M {
            return Err("--place-upper is only supported on exhirom6m".into());
        }
        let (bank, addr) = match (board, place_upper_exhi) {
            (TargetBoard::LoRom256, _) => (0x01, 0x8200),
            (TargetBoard::HiRom4M, _) => (0x81, 0x8200),
            (TargetBoard::ExHiRom6M, false) => (0x81, 0x8200),
            (TargetBoard::ExHiRom6M, true) => (0x41, 0x0000),
        };
        Ok(Self {
            board,
            rom_len,
            bank,
            addr,
            upper_exhi: place_upper_exhi,
        })
    }

    fn alloc(&mut self, len: usize) -> Result<Placement, String> {
        if len == 0 || len > 0x8000 {
            return Err(format!("tensor length {len} outside 1..=32768 per-bank cap"));
        }
        // Align to 16 bytes for clean inspection and never cross a bank boundary.
        let aligned = (self.addr + 15) & !15;
        let bank_end: u32 = match self.board {
            TargetBoard::LoRom256 => 0x1_0000,
            TargetBoard::HiRom4M => {
                if self.bank >= 0xC0 {
                    0x8000
                } else {
                    0x1_0000
                }
            }
            TargetBoard::ExHiRom6M => {
                if self.upper_exhi {
                    0x1_0000
                } else if self.bank >= 0xC0 {
                    0x8000
                } else {
                    0x1_0000
                }
            }
        };
        let mut cur_addr = aligned;
        if cur_addr + len as u32 > bank_end {
            self.advance_bank()?;
            cur_addr = self.addr;
        }
        let addr16 = u16::try_from(cur_addr).map_err(|_| "bank address overflow")?;
        let file_off = self
            .board
            .rom_map()
            .file_of(self.rom_len, self.bank, addr16)
            .ok_or_else(|| {
                format!(
                    "bank ${:02x}:${addr16:04x} not mapped on {}",
                    self.bank,
                    self.board.name()
                )
            })?;
        if file_off + len > self.rom_len {
            return Err(format!(
                "placement ${:02x}:${addr16:04x} (+{len}) exceeds ROM length {}",
                self.bank, self.rom_len
            ));
        }
        self.addr = cur_addr + len as u32;
        Ok(Placement {
            bank: self.bank,
            addr: addr16,
            file_off,
            len,
        })
    }

    fn advance_bank(&mut self) -> Result<(), String> {
        match self.board {
            TargetBoard::LoRom256 => {
                if self.bank >= 0x07 {
                    return Err("lorom256 out of ROM banks".into());
                }
                self.bank += 1;
                self.addr = 0x8000;
            }
            TargetBoard::HiRom4M => {
                if self.bank < 0xBF {
                    self.bank += 1;
                    self.addr = 0x8000;
                } else if self.bank == 0xBF {
                    self.bank = 0xC1;
                    self.addr = 0x0000;
                } else if self.bank < 0xFF {
                    self.bank += 1;
                    self.addr = 0x0000;
                } else {
                    return Err("hirom4m out of ROM banks".into());
                }
            }
            TargetBoard::ExHiRom6M => {
                if self.upper_exhi {
                    if self.bank >= 0x5F {
                        return Err("exhirom6m upper 2 MiB out of banks".into());
                    }
                    self.bank += 1;
                    self.addr = 0x0000;
                } else if self.bank < 0xBF {
                    self.bank += 1;
                    self.addr = 0x8000;
                } else if self.bank == 0xBF {
                    self.bank = 0xC1;
                    self.addr = 0x0000;
                } else if self.bank < 0xFF {
                    self.bank += 1;
                    self.addr = 0x0000;
                } else {
                    self.upper_exhi = true;
                    self.bank = 0x40;
                    self.addr = 0x0000;
                }
            }
        }
        Ok(())
    }
}

fn assemble_runtime(repo: &Path, board: TargetBoard) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("pkg-runtime")?;
    let obj = temp.path().join("pkg.o");
    let out = temp.path().join("pkg.sfc");
    let src = repo.join("src/pkg_runtime.s");
    let inc = repo.join("src");
    let cfg = repo.join(board.cfg_rel());
    let def = format!("BOARD_MAP={}", board.board_map_def());
    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path")?,
            "-D",
            &def,
            "-o",
            obj.to_str().ok_or("obj path")?,
            src.to_str().ok_or("src path")?,
        ],
    )?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path")?,
            "-o",
            out.to_str().ok_or("out path")?,
            obj.to_str().ok_or("obj path")?,
        ],
    )?;
    let rom = fs::read(&out).map_err(|e| format!("read linked runtime ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked pkg_runtime ROM missing marker".into());
    }
    Ok(rom)
}

#[derive(Clone, Copy)]
struct DescEntry {
    addr: u16,
    bank: u8,
    format: u8,
    rows: u8,
    cols: u8,
    shift: u8,
    scale_slot: u8,
}

impl Default for DescEntry {
    fn default() -> Self {
        Self {
            addr: 0,
            bank: 0,
            format: 0,
            rows: 0,
            cols: 0,
            shift: 0,
            scale_slot: 0xFF,
        }
    }
}

fn format_code(fmt: TensorFormat) -> u8 {
    match fmt {
        TensorFormat::T3Gray => 0,
        TensorFormat::I8 => 1,
        TensorFormat::U8 => 2,
        TensorFormat::I16Le => 3,
        TensorFormat::U16Le => 4,
        TensorFormat::RowScaleU16U8 => 5,
    }
}

fn slot_for_weight(family: ModelFamily, name: &str) -> Result<usize, String> {
    match (family, name) {
        (ModelFamily::StockTransformer, "wq") => Ok(SLOT_W0),
        (ModelFamily::StockTransformer, "wk") => Ok(SLOT_W1),
        (ModelFamily::StockTransformer, "wv") => Ok(SLOT_W2),
        (ModelFamily::StockTransformer, "wo") => Ok(SLOT_W3),
        (ModelFamily::StockTransformer, "w1") => Ok(SLOT_W4),
        (ModelFamily::StockTransformer, "w2") => Ok(SLOT_W5),
        (ModelFamily::StockTransformer, "whead") => Ok(SLOT_W6),

        (ModelFamily::RecurrentText, "wz") => Ok(SLOT_W0),
        (ModelFamily::RecurrentText, "wv") => Ok(SLOT_W1),
        (ModelFamily::RecurrentText, "wo") => Ok(SLOT_W2),
        (ModelFamily::RecurrentText, "wrouter") => Ok(SLOT_W3),
        (ModelFamily::RecurrentText, "wup_e0") => Ok(SLOT_W4),
        (ModelFamily::RecurrentText, "wdown_e0") => Ok(SLOT_W5),
        (ModelFamily::RecurrentText, "wup_e1") => Ok(SLOT_W6),
        (ModelFamily::RecurrentText, "wdown_e1") => Ok(SLOT_W7),
        (ModelFamily::RecurrentText, "whead") => Ok(SLOT_WHEAD_R),

        (ModelFamily::PicturePlanner, "wenc") => Ok(SLOT_W0),
        (ModelFamily::PicturePlanner, "wplan") => Ok(SLOT_W1),

        (ModelFamily::Critic, "whid") => Ok(SLOT_W0),
        (ModelFamily::Critic, "wscore") => Ok(SLOT_W1),

        (ModelFamily::SpeechFrontend, "dur_table") => Ok(SLOT_W0),
        (ModelFamily::SpeechFrontend, "wprosody") => Ok(SLOT_W1),

        (ModelFamily::DecisionPolicy, "whid") => Ok(SLOT_W0),
        (ModelFamily::DecisionPolicy, "wact") => Ok(SLOT_W1),

        (ModelFamily::SongWriter, "wz") => Ok(SLOT_W0),
        (ModelFamily::SongWriter, "wv") => Ok(SLOT_W1),
        (ModelFamily::SongWriter, "whid") => Ok(SLOT_W2),
        (ModelFamily::SongWriter, "wevt") => Ok(SLOT_W3),
        _ => Err(format!(
            "unmapped weight tensor {name:?} for family {}",
            family.as_str()
        )),
    }
}

fn scale_slot_for_weight_slot(wslot: usize) -> Result<usize, String> {
    if (SLOT_W0..=SLOT_W7).contains(&wslot) {
        Ok(SLOT_S0 + (wslot - SLOT_W0))
    } else if wslot == SLOT_WHEAD_R {
        Ok(SLOT_SHEAD_R)
    } else {
        Err(format!("weight slot {wslot} has no paired scale slot"))
    }
}

struct PackDims {
    d_model: usize,
    d_hidden: usize,
    d_out: usize,
    n_experts: usize,
    n_steps: usize,
    input_len: usize,
    frag_len: usize,
    threshold_i16: i16,
}

fn derive_pack_dims(pkg: &VerifiedPackage) -> Result<PackDims, String> {
    let m = &pkg.manifest;
    let find_t = |name: &str| {
        m.tensors
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("package {:?} missing tensor {name:?}", m.name))
    };
    let emb_dim = || -> Result<usize, String> {
        let emb = find_t("emb")?;
        if emb.shape.len() < 2 || emb.shape[0] == 0 || emb.shape[1] == 0 {
            return Err(format!(
                "package {:?} emb tensor must have 2D shape [vocab, d_model], got {:?}",
                m.name, emb.shape
            ));
        }
        Ok(emb.shape[1])
    };
    let find_l = |name: &str| {
        m.layers
            .iter()
            .find(|l| l.tensor_name == name)
            .ok_or_else(|| format!("package {:?} missing layer for {name:?}", m.name))
    };
    let input_len = pkg
        .tensor_bytes
        .get("input")
        .ok_or("package missing 'input' tensor")?
        .len();
    match m.family {
        ModelFamily::StockTransformer => {
            let d_model = emb_dim()?;
            let w1 = find_l("w1")?;
            let whead = find_l("whead")?;
            Ok(PackDims {
                d_model,
                d_hidden: w1.rows,
                d_out: whead.rows,
                n_experts: 1,
                n_steps: 3,
                input_len,
                frag_len: 2,
                threshold_i16: 0,
            })
        }
        ModelFamily::RecurrentText => {
            let d_model = emb_dim()?;
            let wrouter = find_l("wrouter")?;
            let wup = find_l("wup_e0")?;
            let whead = find_l("whead")?;
            Ok(PackDims {
                d_model,
                d_hidden: wup.rows,
                d_out: whead.rows,
                n_experts: wrouter.rows,
                n_steps: 3,
                input_len,
                frag_len: 2,
                threshold_i16: 0,
            })
        }
        ModelFamily::PicturePlanner => {
            let d_model = emb_dim()?;
            let wenc = find_l("wenc")?;
            let wplan = find_l("wplan")?;
            Ok(PackDims {
                d_model,
                d_hidden: wenc.rows,
                d_out: wplan.rows,
                n_experts: 1,
                n_steps: 1,
                input_len,
                frag_len: wplan.rows,
                threshold_i16: 0,
            })
        }
        ModelFamily::Critic => {
            let d_model = emb_dim()?;
            let whid = find_l("whid")?;
            Ok(PackDims {
                d_model,
                d_hidden: whid.rows,
                d_out: 1,
                n_experts: 1,
                n_steps: 1,
                input_len,
                frag_len: 3,
                threshold_i16: 0,
            })
        }
        ModelFamily::SpeechFrontend => {
            let d_model = emb_dim()?;
            Ok(PackDims {
                d_model,
                d_hidden: d_model,
                d_out: 3,
                n_experts: 1,
                n_steps: (input_len / 2).max(1),
                input_len,
                frag_len: 4,
                threshold_i16: 0,
            })
        }
        ModelFamily::DecisionPolicy => {
            let whid = find_l("whid")?;
            let wact = find_l("wact")?;
            Ok(PackDims {
                d_model: whid.cols,
                d_hidden: whid.rows,
                d_out: wact.rows,
                n_experts: 1,
                n_steps: 1,
                input_len,
                frag_len: 3,
                threshold_i16: 0,
            })
        }
        ModelFamily::SongWriter => {
            let d_model = emb_dim()?;
            let whid = find_l("whid")?;
            let wevt = find_l("wevt")?;
            Ok(PackDims {
                d_model,
                d_hidden: whid.rows,
                d_out: wevt.rows,
                n_experts: 1,
                n_steps: input_len.max(1),
                input_len,
                frag_len: 4,
                threshold_i16: 0,
            })
        }
    }
}

pub struct PackOutput {
    pub rom: Vec<u8>,
    pub rom_sha256: String,
    pub receipt: String,
}

pub fn pack_verified(
    repo: &Path,
    pkg: &VerifiedPackage,
    board: TargetBoard,
    allow_research: bool,
    place_upper_exhi: bool,
) -> Result<PackOutput, String> {
    if pkg.manifest.corpus_role == CorpusRole::Research && !allow_research {
        return Err(format!(
            "refusing to pack research-role package {:?} without --allow-research",
            pkg.manifest.name
        ));
    }
    let dims = derive_pack_dims(pkg)?;
    let mut rom = assemble_runtime(repo, board)?;
    let rom_len = rom.len();
    let hdr_bank = board.hdr_bank();
    let hdr_file = board
        .rom_map()
        .file_of(rom_len, hdr_bank, 0x8000)
        .ok_or("failed to map PKG_HDR")?;

    let mut alloc = BankAllocator::new(board, rom_len, place_upper_exhi)?;
    let mut placements: BTreeMap<String, Placement> = BTreeMap::new();
    let mut descs = [DescEntry::default(); 24];

    // Place every tensor in deterministic manifest order without crossing any bank boundary.
    for t in &pkg.manifest.tensors {
        let bytes = &pkg.tensor_bytes[&t.name];
        let p = alloc.alloc(bytes.len())?;
        rom[p.file_off..p.file_off + p.len].copy_from_slice(bytes);
        placements.insert(t.name.clone(), p);
    }

    // Bind common tensor descriptors (0..5).
    for (name, slot) in [
        ("luts", SLOT_LUTS),
        ("input", SLOT_INPUT),
        ("init_state", SLOT_INIT),
        ("emb", SLOT_EMB),
        ("ngram_bi", SLOT_NGRAM_BI),
        ("ngram_tri", SLOT_NGRAM_TR),
    ] {
        if let Some(p) = placements.get(name) {
            let t = pkg
                .manifest
                .tensors
                .iter()
                .find(|x| x.name == name)
                .ok_or("missing tensor spec")?;
            let rows = *t.shape.first().ok_or("empty tensor shape")?;
            let cols = *t.shape.get(1).unwrap_or(&1);
            let (rows_u8, cols_u8) = if name == "luts" {
                ((rows & 0xFF) as u8, (cols & 0xFF) as u8)
            } else {
                (
                    u8::try_from(rows)
                        .map_err(|_| format!("tensor {name:?} rows {rows} exceeds 255"))?,
                    u8::try_from(cols)
                        .map_err(|_| format!("tensor {name:?} cols {cols} exceeds 255"))?,
                )
            };
            descs[slot] = DescEntry {
                addr: p.addr,
                bank: p.bank,
                format: format_code(t.format),
                rows: rows_u8,
                cols: cols_u8,
                shift: 0,
                scale_slot: 0xFF,
            };
        }
    }

    // Bind per-layer weight and paired per-row scale descriptors.
    for l in &pkg.manifest.layers {
        if matches!(
            l.op,
            LayerOp::Embed | LayerOp::Ngram | LayerOp::Lut | LayerOp::RmsNorm | LayerOp::Relu2 | LayerOp::MinGru | LayerOp::TokenShift | LayerOp::AttnI8
        ) {
            continue;
        }
        let wslot = slot_for_weight(pkg.manifest.family, &l.tensor_name)?;
        let wp = placements
            .get(&l.tensor_name)
            .ok_or_else(|| format!("missing placement for {:?}", l.tensor_name))?;
        let l_rows = u8::try_from(l.rows)
            .map_err(|_| format!("layer {:?} rows {} exceeds 255", l.tensor_name, l.rows))?;
        let l_cols = u8::try_from(l.cols)
            .map_err(|_| format!("layer {:?} cols {} exceeds 255", l.tensor_name, l.cols))?;
        let scale_slot = if let Some(sname) = &l.scale_tensor {
            let sslot = scale_slot_for_weight_slot(wslot)?;
            let sp = placements
                .get(sname)
                .ok_or_else(|| format!("missing placement for scale {sname:?}"))?;
            descs[sslot] = DescEntry {
                addr: sp.addr,
                bank: sp.bank,
                format: format_code(TensorFormat::RowScaleU16U8),
                rows: l_rows,
                cols: 3,
                shift: 0,
                scale_slot: 0xFF,
            };
            sslot as u8
        } else {
            0xFF
        };
        descs[wslot] = DescEntry {
            addr: wp.addr,
            bank: wp.bank,
            format: format_code(l.format),
            rows: l_rows,
            cols: l_cols,
            shift: l.shift,
            scale_slot,
        };
    }

    // Write 64-byte PKG_HDR + 24 x 8-byte descriptors at hdr_file.
    let mut hdr = [0u8; 64 + 24 * 8];
    hdr[0..8].copy_from_slice(b"T4SPKG1\0");
    hdr[8] = pkg.manifest.family.id();
    hdr[9] = pkg.manifest.rounding as u8;
    hdr[10] = u8::try_from(dims.d_model)
        .map_err(|_| format!("d_model {} exceeds 255", dims.d_model))?;
    hdr[11] = u8::try_from(dims.d_hidden)
        .map_err(|_| format!("d_hidden {} exceeds 255", dims.d_hidden))?;
    hdr[12] = u8::try_from(dims.d_out)
        .map_err(|_| format!("d_out {} exceeds 255", dims.d_out))?;
    hdr[13] = 1; // n_layers
    hdr[14] = u8::try_from(dims.n_experts)
        .map_err(|_| format!("n_experts {} exceeds 255", dims.n_experts))?;
    hdr[15] = u8::try_from(dims.n_steps)
        .map_err(|_| format!("n_steps {} exceeds 255", dims.n_steps))?;
    hdr[16] = u8::try_from(dims.input_len)
        .map_err(|_| format!("input_len {} exceeds 255", dims.input_len))?;
    hdr[17] = u8::try_from(dims.frag_len)
        .map_err(|_| format!("frag_len {} exceeds 255", dims.frag_len))?;
    hdr[18] = 1; // cancel_step (substep 1)
    hdr[19] = 0; // flags
    hdr[20..22].copy_from_slice(&dims.threshold_i16.to_le_bytes());
    hdr[22..24].copy_from_slice(&(dims.d_model as u16).to_le_bytes());
    // Embed first 8 bytes of manifest_sha256
    for i in 0..8 {
        let byte = u8::from_str_radix(&pkg.manifest_sha256[i * 2..i * 2 + 2], 16)
            .map_err(|_| "invalid manifest_sha256 hex")?;
        hdr[24 + i] = byte;
    }
    for (slot, d) in descs.iter().enumerate() {
        let off = 64 + slot * 8;
        hdr[off..off + 2].copy_from_slice(&d.addr.to_le_bytes());
        hdr[off + 2] = d.bank;
        hdr[off + 3] = d.format;
        hdr[off + 4] = d.rows;
        hdr[off + 5] = d.cols;
        hdr[off + 6] = d.shift;
        hdr[off + 7] = d.scale_slot;
    }
    rom[hdr_file..hdr_file + hdr.len()].copy_from_slice(&hdr);

    // Fix checksum, run preflight and board profile verification.
    sfc::fix_checksum(&mut rom, board.rom_map())?;
    sfc::preflight(&rom)?;
    match board {
        TargetBoard::LoRom256 => {
            let rep = sfc::inspect(&rom)?;
            if rep.map != RomMap::Lo {
                return Err("packed lorom256 header did not report LoROM".into());
            }
        }
        TargetBoard::HiRom4M => {
            BoardProfile::HiRom4M.verify(&rom)?;
        }
        TargetBoard::ExHiRom6M => {
            BoardProfile::ExHiRom6M.verify(&rom)?;
        }
    }

    let rom_sha256 = sha256_hex(&rom);
    let mut receipt = String::new();
    let _ = writeln!(&mut receipt, "layout_receipt_format\tt4s-layout-v1");
    let _ = writeln!(&mut receipt, "package\t{}", pkg.manifest.name);
    let _ = writeln!(
        &mut receipt,
        "family\t{} ({})",
        pkg.manifest.family.as_str(),
        pkg.manifest.family.id()
    );
    let _ = writeln!(&mut receipt, "board\t{}", board.name());
    let _ = writeln!(&mut receipt, "rom_bytes\t{rom_len}");
    let _ = writeln!(&mut receipt, "rom_sha256\t{rom_sha256}");
    let _ = writeln!(
        &mut receipt,
        "manifest_path\t{}",
        pkg.manifest_path.display()
    );
    let _ = writeln!(&mut receipt, "manifest_sha256\t{}", pkg.manifest_sha256);
    let _ = writeln!(
        &mut receipt,
        "pkg_hdr\t${hdr_bank:02x}:8000\tfile=0x{hdr_file:06x}\tbytes={}",
        hdr.len()
    );
    for t in &pkg.manifest.tensors {
        let p = placements[&t.name];
        let _ = writeln!(
            &mut receipt,
            "tensor\t{}\t${:02x}:{:04x}\tfile=0x{:06x}\tbytes={}\tsha256={}",
            t.name, p.bank, p.addr, p.file_off, p.len, t.sha256
        );
    }

    Ok(PackOutput {
        rom,
        rom_sha256,
        receipt,
    })
}

// ============================================================================
// Bit-exact Rust integer reference for all 7 families (matches src/pkg_runtime.s)
// ============================================================================

fn patterns_t3() -> [[i8; 3]; 27] {
    let mut gray = vec![[0i8; 3]];
    for lane in 0..3 {
        let prev = gray;
        gray = Vec::with_capacity(prev.len() * 3);
        for trit in [-1i8, 0, 1] {
            for i in 0..prev.len() {
                let rank = if trit == 0 { prev.len() - i - 1 } else { i };
                let mut pat = prev[rank];
                pat[lane] = trit;
                gray.push(pat);
            }
        }
    }
    gray.try_into().expect("27 T3 Gray patterns")
}

fn pack_t3_rowmajor(rows: &[Vec<i8>], cols: usize) -> Vec<u8> {
    assert!(cols.is_multiple_of(3));
    let groups = cols / 3;
    let gray = patterns_t3();
    let mut out = Vec::with_capacity(rows.len() * groups);
    for row in rows {
        for g in 0..groups {
            let pat = [row[3 * g], row[3 * g + 1], row[3 * g + 2]];
            let rank = gray
                .iter()
                .position(|p| *p == pat)
                .expect("valid trit triple");
            out.push((2 * rank) as u8);
        }
    }
    out
}

fn build_lut_bytes(d_model: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(1152);
    for i in 0..128u16 {
        out.extend_from_slice(&(i * i).to_le_bytes());
    }
    for idx in 0..256usize {
        let mean_sq = ((idx.max(1) * 8192) as f64) / (d_model as f64);
        let v = (256.0 / mean_sq.sqrt()).round().clamp(1.0, 255.0) as u8;
        out.push(v);
    }
    for i in 0..256usize {
        let x = (i as f64 - 128.0) / 32.0;
        let s = 1.0 / (1.0 + (-x).exp());
        out.push((s * 255.0).round().clamp(1.0, 254.0) as u8);
    }
    for m in 0..128usize {
        out.push(((m * m) >> 7).min(127) as u8);
    }
    for i in 0..256usize {
        let d = (i as f64 - 255.0) / 32.0;
        out.push((255.0 * d.exp()).round().clamp(0.0, 255.0) as u8);
    }
    assert_eq!(out.len(), 1152);
    out
}

struct ParsedLuts<'a> {
    sq: [u16; 128],
    inv_rms: &'a [u8],
    sigmoid: &'a [u8],
    relu2: &'a [u8],
    exp: &'a [u8],
}

impl<'a> ParsedLuts<'a> {
    fn from_bytes(raw: &'a [u8]) -> Result<Self, String> {
        if raw.len() != 1152 {
            return Err(format!("luts length {} != 1152", raw.len()));
        }
        let mut sq = [0u16; 128];
        for (i, slot) in sq.iter_mut().enumerate() {
            *slot = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
        }
        Ok(Self {
            sq,
            inv_rms: &raw[0x100..0x200],
            sigmoid: &raw[0x200..0x300],
            relu2: &raw[0x300..0x380],
            exp: &raw[0x380..0x480],
        })
    }
}

fn rmsnorm_quant_ref(x: &[i16], luts: &ParsedLuts<'_>) -> Vec<i8> {
    let mut sum_sq = 0u32;
    for &v in x {
        let mag = (v.unsigned_abs() >> 3).min(127) as usize;
        sum_sq = sum_sq.wrapping_add(u32::from(luts.sq[mag]));
    }
    let idx = ((sum_sq >> 13).min(255)) as usize;
    let inv_rms = luts.inv_rms[idx];
    x.iter()
        .map(|&v| {
            let a = (v.unsigned_abs() >> 2).min(255) as u8;
            let q = ((u16::from(a) * u16::from(inv_rms)) >> 8).min(127) as i8;
            if v < 0 { q.wrapping_neg() } else { q }
        })
        .collect()
}

fn relu2_ref(hid: &[i16], luts: &ParsedLuts<'_>) -> Vec<i8> {
    hid.iter()
        .map(|&u| {
            if u <= 0 {
                0
            } else {
                let m = ((u as u16) >> 2).min(127) as usize;
                luts.relu2[m] as i8
            }
        })
        .collect()
}

fn smul_i16_u8_shr8(val: i16, w: u8) -> i16 {
    let neg = val < 0;
    let mag = val.unsigned_abs();
    let p_lo = (u16::from((mag & 0xFF) as u8) * u16::from(w)) >> 8;
    let p_hi = u16::from((mag >> 8) as u8) * u16::from(w);
    let scaled = p_hi.wrapping_add(p_lo);
    if neg {
        scaled.wrapping_neg() as i16
    } else {
        scaled as i16
    }
}

fn decode_row_scales(raw: &[u8]) -> Vec<(u16, u8)> {
    raw.as_chunks::<3>()
        .0
        .iter()
        .map(|c| (u16::from_le_bytes([c[0], c[1]]), c[2]))
        .collect()
}

fn t3_matvec_ref(
    packed: &[u8],
    rows: usize,
    cols: usize,
    x: &[i8],
    shift: u8,
    scales: Option<&[(u16, u8)]>,
    rounding: RoundingRule,
) -> Vec<i16> {
    let groups = cols / 3;
    let gray = patterns_t3();
    // Build per-group 27-entry partial sum tables exactly like 65816.
    let mut tables = vec![[0i16; 27]; groups];
    for (g, tbl) in tables.iter_mut().enumerate() {
        let (x0, x1, x2) = (i16::from(x[3 * g]), i16::from(x[3 * g + 1]), i16::from(x[3 * g + 2]));
        for (idx, pat) in gray.iter().enumerate() {
            tbl[idx] = i16::from(pat[0])
                .wrapping_mul(x0)
                .wrapping_add(i16::from(pat[1]).wrapping_mul(x1))
                .wrapping_add(i16::from(pat[2]).wrapping_mul(x2));
        }
    }
    let mut out = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut acc16 = 0i16;
        for (g, tbl) in tables.iter().enumerate() {
            let code = usize::from(packed[r * groups + g] / 2);
            acc16 = acc16.wrapping_add(tbl[code]);
        }
        let acc32 = i32::from(acc16);
        let (num, sh) = scales.map_or((1u16, shift), |s| s[r]);
        out.push(scale_accum(acc32, num, sh, rounding));
    }
    out
}

fn i8_matvec_ref(
    weights: &[u8],
    rows: usize,
    cols: usize,
    x: &[i8],
    shift: u8,
    scales: Option<&[(u16, u8)]>,
    rounding: RoundingRule,
) -> Vec<i16> {
    let mut out = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut acc = 0i32;
        for (c, &xv) in x.iter().enumerate().take(cols) {
            let wv = weights[r * cols + c] as i8;
            acc = acc.wrapping_add(i32::from(wv) * i32::from(xv));
        }
        let (num, sh) = scales.map_or((1u16, shift), |s| s[r]);
        out.push(scale_accum(acc, num, sh, rounding));
    }
    out
}

fn argmax_i16(vals: &[i16]) -> (usize, i16) {
    let mut best_idx = 0usize;
    let mut best_val = vals[0];
    for (i, &v) in vals.iter().enumerate().skip(1) {
        if v > best_val {
            best_val = v;
            best_idx = i;
        }
    }
    (best_idx, best_val)
}

fn argmax_and_second_i16(vals: &[i16]) -> (usize, i16, i16) {
    let mut best_idx = 0usize;
    let mut best_val = vals[0];
    let mut sec_val = i16::MIN;
    for (i, &v) in vals.iter().enumerate().skip(1) {
        if v > best_val {
            sec_val = best_val;
            best_val = v;
            best_idx = i;
        } else if v > sec_val {
            sec_val = v;
        }
    }
    (best_idx, best_val, sec_val)
}

fn pack_logit_u8(v: i16) -> u8 {
    ((i32::from(v >> 2)) + 128).clamp(0, 255) as u8
}

#[derive(Debug)]
struct FamilyRefOut {
    out_stream: Vec<u8>,
    final_logits: Vec<i16>,
    state_h: Option<Vec<i16>>,
    state_p: Option<Vec<i16>>,
    routes: Vec<u8>,
}

fn eval_package_ref(pkg: &VerifiedPackage) -> Result<FamilyRefOut, String> {
    let m = &pkg.manifest;
    let dims = derive_pack_dims(pkg)?;
    let luts_raw = pkg
        .tensor_bytes
        .get("luts")
        .ok_or("package missing 'luts' tensor")?;
    let luts = ParsedLuts::from_bytes(luts_raw)?;
    let input = pkg
        .tensor_bytes
        .get("input")
        .ok_or("package missing 'input' tensor")?;
    let rounding = m.rounding;

    let layer_by_name = |name: &str| -> Result<&LayerSpec, String> {
        m.layers
            .iter()
            .find(|l| l.tensor_name == name)
            .ok_or_else(|| format!("missing layer {name:?}"))
    };
    let run_t3 = |name: &str, x: &[i8]| -> Result<Vec<i16>, String> {
        let l = layer_by_name(name)?;
        let sc = l
            .scale_tensor
            .as_ref()
            .map(|sn| {
                pkg.tensor_bytes
                    .get(sn)
                    .map(|b| decode_row_scales(b))
                    .ok_or_else(|| format!("missing scale tensor {sn:?}"))
            })
            .transpose()?;
        let weights = pkg
            .tensor_bytes
            .get(name)
            .ok_or_else(|| format!("missing weight tensor {name:?}"))?;
        Ok(t3_matvec_ref(
            weights,
            l.rows,
            l.cols,
            x,
            l.shift,
            sc.as_deref(),
            rounding,
        ))
    };
    let run_i8 = |name: &str, x: &[i8]| -> Result<Vec<i16>, String> {
        let l = layer_by_name(name)?;
        let sc = l
            .scale_tensor
            .as_ref()
            .map(|sn| {
                pkg.tensor_bytes
                    .get(sn)
                    .map(|b| decode_row_scales(b))
                    .ok_or_else(|| format!("missing scale tensor {sn:?}"))
            })
            .transpose()?;
        let weights = pkg
            .tensor_bytes
            .get(name)
            .ok_or_else(|| format!("missing weight tensor {name:?}"))?;
        Ok(i8_matvec_ref(
            weights,
            l.rows,
            l.cols,
            x,
            l.shift,
            sc.as_deref(),
            rounding,
        ))
    };
    let embed_scaled4 = |tok: usize| -> Result<Vec<i16>, String> {
        let emb = pkg
            .tensor_bytes
            .get("emb")
            .ok_or("package missing 'emb' tensor")?;
        let base = tok
            .checked_mul(dims.d_model)
            .ok_or("embedding index overflow")?;
        let slice = emb
            .get(base..base + dims.d_model)
            .ok_or_else(|| format!("token {tok} out of bounds for emb tensor"))?;
        Ok(slice.iter().map(|&b| i16::from(b as i8) << 2).collect())
    };

    let mut state_h = vec![0i16; dims.d_model];
    let mut state_p = vec![0i16; dims.d_model];
    if let Some(init) = pkg.tensor_bytes.get("init_state") {
        let words: Vec<i16> = init
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        if words.len() < dims.d_model * 2 {
            return Err(format!(
                "init_state has {} i16 entries, expected at least {}",
                words.len(),
                dims.d_model * 2
            ));
        }
        state_h.copy_from_slice(&words[0..dims.d_model]);
        state_p.copy_from_slice(&words[dims.d_model..dims.d_model * 2]);
    }

    let mut out_stream = Vec::new();
    let mut final_logits = Vec::new();
    let mut routes = Vec::new();

    match m.family {
        ModelFamily::StockTransformer => {
            let mut cur_tok = usize::from(*input.first().ok_or("empty 'input' tensor")?);
            let mut k_cache: Vec<Vec<i8>> = Vec::new();
            let mut v_cache: Vec<Vec<i8>> = Vec::new();
            for _step in 0..dims.n_steps {
                let mut x = embed_scaled4(cur_tok)?;
                let qn = rmsnorm_quant_ref(&x, &luts);
                let q_raw = run_i8("wq", &qn)?;
                let q_vec: Vec<i8> = q_raw.iter().map(|&v| (v >> 2).clamp(-127, 127) as i8).collect();
                let k_raw = run_i8("wk", &qn)?;
                let k_vec: Vec<i8> = k_raw.iter().map(|&v| (v >> 2).clamp(-127, 127) as i8).collect();
                let v_raw = run_i8("wv", &qn)?;
                let v_vec: Vec<i8> = v_raw.iter().map(|&v| (v >> 2).clamp(-127, 127) as i8).collect();
                k_cache.push(k_vec);
                v_cache.push(v_vec);

                let n_keys = k_cache.len();
                let mut scores = vec![0i16; n_keys];
                let mut max_s = i16::MIN;
                for (sc, k_row) in scores.iter_mut().zip(k_cache.iter()) {
                    let mut dot = 0i16;
                    for (&ql, &kl) in q_vec.iter().zip(k_row.iter()) {
                        dot = dot.wrapping_add(i16::from(ql) * i16::from(kl));
                    }
                    *sc = dot;
                    if dot > max_s {
                        max_s = dot;
                    }
                }
                let weights: Vec<u8> = scores
                    .iter()
                    .map(|&s| {
                        let diff = s.wrapping_sub(max_s) >> 4;
                        let idx = (diff + 255).max(0) as usize;
                        luts.exp[idx]
                    })
                    .collect();
                let mut attn_out = vec![0i16; dims.d_model];
                for (lane, slot) in attn_out.iter_mut().enumerate() {
                    let mut acc = 0i16;
                    for (&w, v_row) in weights.iter().zip(v_cache.iter()) {
                        if w == 0 {
                            continue;
                        }
                        let vv = v_row[lane];
                        let mag = (u16::from(vv.unsigned_abs()) * u16::from(w)) >> 4;
                        let term = if vv < 0 { mag.wrapping_neg() as i16 } else { mag as i16 };
                        acc = acc.wrapping_add(term);
                    }
                    *slot = acc;
                }
                let qo = rmsnorm_quant_ref(&attn_out, &luts);
                let o_raw = run_i8("wo", &qo)?;
                for (xc, &oc) in x.iter_mut().zip(o_raw.iter()) {
                    *xc = xc.saturating_add(oc);
                }
                let qf = rmsnorm_quant_ref(&x, &luts);
                let h1 = run_i8("w1", &qf)?;
                let qh = relu2_ref(&h1, &luts);
                let h2 = run_i8("w2", &qh)?;
                for (xc, &dc) in x.iter_mut().zip(h2.iter()) {
                    *xc = xc.saturating_add(dc);
                }
                let qfin = rmsnorm_quant_ref(&x, &luts);
                let logits = run_i8("whead", &qfin)?;
                let (best, _) = argmax_i16(&logits);
                cur_tok = best;
                out_stream.extend_from_slice(&(best as u16).to_le_bytes());
                final_logits = logits;
            }
            Ok(FamilyRefOut {
                out_stream,
                final_logits,
                state_h: None,
                state_p: None,
                routes,
            })
        }
        ModelFamily::RecurrentText => {
            if input.len() < 3 {
                return Err("recurrent-text 'input' tensor requires at least 3 bytes".into());
            }
            let mut prev2 = input[0];
            let mut prev1 = input[1];
            let mut cur = input[2];
            let ngram_spec = m
                .tensors
                .iter()
                .find(|t| t.name == "ngram_bi")
                .ok_or("recurrent-text package missing 'ngram_bi' tensor")?;
            let ngram_rows = *ngram_spec
                .shape
                .first()
                .ok_or("recurrent-text 'ngram_bi' has empty shape")?;
            if ngram_rows == 0 || ngram_rows > 256 || !ngram_rows.is_power_of_two() {
                return Err(format!(
                    "recurrent-text ngram_bi rows {ngram_rows} must be power of two in 1..=256"
                ));
            }
            let mask = (ngram_rows - 1) as u8;
            let bi = pkg
                .tensor_bytes
                .get("ngram_bi")
                .ok_or("recurrent-text missing 'ngram_bi' bytes")?;
            let tri = pkg
                .tensor_bytes
                .get("ngram_tri")
                .ok_or("recurrent-text missing 'ngram_tri' bytes")?;

            for _step in 0..dims.n_steps {
                let mut x = embed_scaled4(usize::from(cur))?;
                let b2 = (prev1.wrapping_mul(73) ^ cur.wrapping_mul(131) ^ 0x5A) & mask;
                let b3 = (prev2.wrapping_mul(37) ^ b2 ^ 0xFF) & mask;
                for (c, xc) in x.iter_mut().enumerate() {
                    let bv = i16::from(bi[usize::from(b2) * dims.d_model + c] as i8);
                    let tv = i16::from(tri[usize::from(b3) * dims.d_model + c] as i8);
                    *xc = xc.wrapping_add(bv).wrapping_add(tv);
                }
                let mut shifted = vec![0i16; dims.d_model];
                for c in 0..dims.d_model {
                    let diff = x[c].wrapping_sub(state_p[c]);
                    let delta = if c.is_multiple_of(2) {
                        diff >> 1
                    } else {
                        (diff >> 1).wrapping_add(diff >> 2)
                    };
                    shifted[c] = state_p[c].wrapping_add(delta);
                    state_p[c] = x[c];
                }
                let qm = rmsnorm_quant_ref(&shifted, &luts);
                let z_raw = run_t3("wz", &qm)?;
                let v_raw = run_t3("wv", &qm)?;
                let mut h_out = vec![0i16; dims.d_model];
                for c in 0..dims.d_model {
                    let g_idx = ((z_raw[c] >> 2).clamp(-128, 127) + 128) as usize;
                    let z = luts.sigmoid[g_idx];
                    let t1 = smul_i16_u8_shr8(state_h[c], 255 - z);
                    let t2 = smul_i16_u8_shr8(v_raw[c], z);
                    let h_new = t1.saturating_add(t2);
                    state_h[c] = h_new;
                    h_out[c] = h_new;
                }
                let qh = rmsnorm_quant_ref(&h_out, &luts);
                let o_raw = run_t3("wo", &qh)?;
                for (xc, &oc) in x.iter_mut().zip(o_raw.iter()) {
                    *xc = xc.saturating_add(oc);
                }
                let qf = rmsnorm_quant_ref(&x, &luts);
                let r_scores = run_t3("wrouter", &qf)?;
                let (exp, _) = argmax_i16(&r_scores);
                routes.push(exp as u8);
                let (wup_n, wdown_n) = if exp == 0 {
                    ("wup_e0", "wdown_e0")
                } else {
                    ("wup_e1", "wdown_e1")
                };
                let u_raw = run_t3(wup_n, &qf)?;
                let qu = relu2_ref(&u_raw, &luts);
                let d_raw = run_t3(wdown_n, &qu)?;
                for (xc, &dc) in x.iter_mut().zip(d_raw.iter()) {
                    *xc = xc.saturating_add(dc);
                }
                let qfin = rmsnorm_quant_ref(&x, &luts);
                let logits = run_t3("whead", &qfin)?;
                let (best, _) = argmax_i16(&logits);
                prev2 = prev1;
                prev1 = cur;
                cur = best as u8;
                out_stream.extend_from_slice(&(best as u16).to_le_bytes());
                final_logits = logits;
            }
            Ok(FamilyRefOut {
                out_stream,
                final_logits,
                state_h: Some(state_h),
                state_p: Some(state_p),
                routes,
            })
        }
        ModelFamily::PicturePlanner => {
            let mut x = vec![0i16; dims.d_model];
            for &tok in input {
                let e = embed_scaled4(usize::from(tok))?;
                for (xc, &ec) in x.iter_mut().zip(e.iter()) {
                    *xc = xc.wrapping_add(ec);
                }
            }
            let q = rmsnorm_quant_ref(&x, &luts);
            let h = run_t3("wenc", &q)?;
            let qh = relu2_ref(&h, &luts);
            let logits = run_t3("wplan", &qh)?;
            for &v in &logits {
                out_stream.push(pack_logit_u8(v));
            }
            Ok(FamilyRefOut {
                out_stream,
                final_logits: logits,
                state_h: None,
                state_p: None,
                routes,
            })
        }
        ModelFamily::Critic => {
            let mut x = vec![0i16; dims.d_model];
            for &tok in input {
                let e = embed_scaled4(usize::from(tok))?;
                for (xc, &ec) in x.iter_mut().zip(e.iter()) {
                    *xc = xc.wrapping_add(ec);
                }
            }
            let q = rmsnorm_quant_ref(&x, &luts);
            let h = run_i8("whid", &q)?;
            let qh = relu2_ref(&h, &luts);
            let logits = run_i8("wscore", &qh)?;
            let score = *logits.first().ok_or("critic wscore produced 0 logits")?;
            out_stream.extend_from_slice(&score.to_le_bytes());
            out_stream.push(u8::from(score >= dims.threshold_i16));
            Ok(FamilyRefOut {
                out_stream,
                final_logits: logits,
                state_h: None,
                state_p: None,
                routes,
            })
        }
        ModelFamily::SpeechFrontend => {
            let dur = pkg
                .tensor_bytes
                .get("dur_table")
                .ok_or("speech-frontend package missing 'dur_table' tensor")?;
            if input.len() < dims.n_steps * 2 {
                return Err("speech-frontend 'input' tensor too short for phone pairs".into());
            }
            for step in 0..dims.n_steps {
                let phone = usize::from(input[step * 2]);
                let is_end = usize::from(input[step * 2 + 1] & 1);
                let dur_idx = (phone << 1) | is_end;
                let dur_ticks = *dur
                    .get(dur_idx)
                    .ok_or_else(|| format!("speech-frontend dur_table index {dur_idx} out of bounds"))?;
                let x = embed_scaled4(phone)?;
                let q = rmsnorm_quant_ref(&x, &luts);
                let logits = run_i8("wprosody", &q)?;
                out_stream.push(dur_ticks);
                for &v in &logits {
                    out_stream.push(pack_logit_u8(v));
                }
                final_logits = logits;
            }
            Ok(FamilyRefOut {
                out_stream,
                final_logits,
                state_h: None,
                state_p: None,
                routes,
            })
        }
        ModelFamily::DecisionPolicy => {
            let q: Vec<i8> = input.iter().take(dims.d_model).map(|&b| b as i8).collect();
            let h = run_t3("whid", &q)?;
            let qh = relu2_ref(&h, &luts);
            let logits = run_t3("wact", &qh)?;
            let (best_idx, best_val, sec_val) = argmax_and_second_i16(&logits);
            let margin = best_val.wrapping_sub(sec_val);
            out_stream.push(best_idx as u8);
            out_stream.extend_from_slice(&margin.to_le_bytes());
            Ok(FamilyRefOut {
                out_stream,
                final_logits: logits,
                state_h: None,
                state_p: None,
                routes,
            })
        }
        ModelFamily::SongWriter => {
            for &sym in input.iter().take(dims.n_steps) {
                let x = embed_scaled4(usize::from(sym))?;
                let q = rmsnorm_quant_ref(&x, &luts);
                let z_raw = run_t3("wz", &q)?;
                let v_raw = run_t3("wv", &q)?;
                let mut h_out = vec![0i16; dims.d_model];
                for c in 0..dims.d_model {
                    let g_idx = ((z_raw[c] >> 2).clamp(-128, 127) + 128) as usize;
                    let z = luts.sigmoid[g_idx];
                    let t1 = smul_i16_u8_shr8(state_h[c], 255 - z);
                    let t2 = smul_i16_u8_shr8(v_raw[c], z);
                    let h_new = t1.saturating_add(t2);
                    state_h[c] = h_new;
                    h_out[c] = h_new;
                }
                let qh = rmsnorm_quant_ref(&h_out, &luts);
                let hid = run_t3("whid", &qh)?;
                let qr = relu2_ref(&hid, &luts);
                let logits = run_t3("wevt", &qr)?;
                for &v in &logits {
                    out_stream.push(pack_logit_u8(v));
                }
                final_logits = logits;
            }
            Ok(FamilyRefOut {
                out_stream,
                final_logits,
                state_h: Some(state_h),
                state_p: None,
                routes,
            })
        }
    }
}

// ============================================================================
// Synthetic 7-family package generator for CI & unit tests
// ============================================================================

struct XorShift32(u32);
impl XorShift32 {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn next_i8(&mut self, lim: i8) -> i8 {
        let span = i32::from(lim) * 2 + 1;
        ((self.next_u32() as i32).rem_euclid(span) - i32::from(lim)) as i8
    }
    fn next_trit(&mut self) -> i8 {
        (self.next_u32() % 3) as i8 - 1
    }
}

fn gen_i8_mat(rng: &mut XorShift32, rows: usize, cols: usize, lim: i8) -> Vec<u8> {
    (0..rows * cols).map(|_| rng.next_i8(lim) as u8).collect()
}

fn gen_t3_mat(rng: &mut XorShift32, rows: usize, cols: usize) -> Vec<u8> {
    let mat: Vec<Vec<i8>> = (0..rows)
        .map(|_| (0..cols).map(|_| rng.next_trit()).collect())
        .collect();
    pack_t3_rowmajor(&mat, cols)
}

fn gen_row_scales(rng: &mut XorShift32, rows: usize, shift: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(rows * 3);
    for _ in 0..rows {
        let num = 96u16 + (rng.next_u32() % 96) as u16; // 96..191
        out.extend_from_slice(&num.to_le_bytes());
        out.push(shift);
    }
    out
}

struct PkgBuilder<'a> {
    dir: &'a Path,
    tensors: Vec<TensorSpec>,
    layers: Vec<LayerSpec>,
}

impl<'a> PkgBuilder<'a> {
    fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            tensors: Vec::new(),
            layers: Vec::new(),
        }
    }

    fn write_tensor(
        &mut self,
        name: &str,
        format: TensorFormat,
        shape: Vec<usize>,
        bytes: &[u8],
    ) -> Result<(), String> {
        let rel = format!("tensors/{name}.t4t");
        let full = self.dir.join(&rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
        }
        fs::write(&full, bytes).map_err(|e| format!("write tensor {name}: {e}"))?;
        self.tensors.push(TensorSpec {
            name: name.to_string(),
            rel_path: rel,
            format,
            shape,
            bytes: bytes.len(),
            sha256: sha256_hex(bytes),
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn add_layer(
        &mut self,
        op: LayerOp,
        rows: usize,
        cols: usize,
        format: TensorFormat,
        shift: u8,
        accum_bound: u64,
        tensor_name: &str,
        scale_tensor: Option<&str>,
    ) {
        let index = self.layers.len();
        self.layers.push(LayerSpec {
            index,
            op,
            rows,
            cols,
            format,
            shift,
            accum_bound,
            tensor_name: tensor_name.to_string(),
            scale_tensor: scale_tensor.map(ToString::to_string),
        });
    }
}

fn synthetic_package(dir: &Path, family: ModelFamily) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let mut rng = XorShift32(0x1040_0001 ^ (u32::from(family.id()) * 0x0101_0101));
    let mut b = PkgBuilder::new(dir);

    let d = 12usize;
    let ff = 18usize;
    let v = 16usize;

    let luts = build_lut_bytes(d);
    b.write_tensor("luts", TensorFormat::U8, vec![luts.len()], &luts)?;
    b.add_layer(LayerOp::Lut, 1, luts.len(), TensorFormat::U8, 0, 255, "luts", None);

    let (rounding, emit_mode, sym_name, sym_size, sealed_path, sealed_sha) = match family {
        ModelFamily::StockTransformer => {
            let input = vec![3u8, 7, 11];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let emb = gen_i8_mat(&mut rng, v, d, 72);
            b.write_tensor("emb", TensorFormat::I8, vec![v, d], &emb)?;
            b.add_layer(LayerOp::Embed, v, d, TensorFormat::I8, 0, 127, "emb", None);
            for (wn, sn, rows, cols, sh, op) in [
                ("wq", "sq", d, d, 11u8, LayerOp::I8Proj),
                ("wk", "sk", d, d, 11, LayerOp::I8Proj),
                ("wv", "sv", d, d, 11, LayerOp::I8Proj),
                ("wo", "so", d, d, 11, LayerOp::I8Proj),
                ("w1", "s1", ff, d, 11, LayerOp::I8Proj),
                ("w2", "s2", d, ff, 11, LayerOp::I8Proj),
                ("whead", "shead", v, d, 11, LayerOp::HeadI8),
            ] {
                let w = gen_i8_mat(&mut rng, rows, cols, 64);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::I8, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::I8,
                    sh,
                    (cols as u64) * 127 * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfUpCarry,
                EmitMode::RomPack,
                "tok512-synth16",
                v,
                "test/sealed/domain-text-v1.txt",
                "ebe9ede18a45a1fa489988532a1414e155f233f4f37f7da989a5e4d1dc90aa62",
            )
        }
        ModelFamily::RecurrentText => {
            let input = vec![5u8, 9, 13];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let mut init = Vec::with_capacity(d * 4);
            for _ in 0..d * 2 {
                let val = i16::from(rng.next_i8(80)) * 3;
                init.extend_from_slice(&val.to_le_bytes());
            }
            b.write_tensor("init_state", TensorFormat::I16Le, vec![d * 2], &init)?;
            for tname in ["emb", "ngram_bi", "ngram_tri"] {
                let tbl = gen_i8_mat(&mut rng, v, d, 72);
                b.write_tensor(tname, TensorFormat::I8, vec![v, d], &tbl)?;
                let op = if tname == "emb" { LayerOp::Embed } else { LayerOp::Ngram };
                b.add_layer(op, v, d, TensorFormat::I8, 0, 127, tname, None);
            }
            for (wn, sn, rows, cols, sh, op) in [
                ("wz", "sz", d, d, 9u8, LayerOp::T3Proj),
                ("wv", "sv", d, d, 9, LayerOp::T3Proj),
                ("wo", "so", d, d, 9, LayerOp::T3Proj),
                ("wrouter", "sr", 2, d, 7, LayerOp::T3Proj),
                ("wup_e0", "su0", ff, d, 9, LayerOp::T3Proj),
                ("wdown_e0", "sd0", d, ff, 10, LayerOp::T3Proj),
                ("wup_e1", "su1", ff, d, 9, LayerOp::T3Proj),
                ("wdown_e1", "sd1", d, ff, 10, LayerOp::T3Proj),
                ("whead", "shd", v, d, 9, LayerOp::HeadT3),
            ] {
                let w = gen_t3_mat(&mut rng, rows, cols);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::T3Gray, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::T3Gray,
                    sh,
                    (cols as u64) * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfUpCarry,
                EmitMode::RomPack,
                "harbor-synth16",
                v,
                "test/sealed/harbor-fact-families-v1.tsv",
                "06a05ffcdb9ccedac3ff764fcc47892851163d799da562444429161316aac53c",
            )
        }
        ModelFamily::PicturePlanner => {
            let input = vec![2u8, 6, 10, 14];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let emb = gen_i8_mat(&mut rng, v, d, 72);
            b.write_tensor("emb", TensorFormat::I8, vec![v, d], &emb)?;
            b.add_layer(LayerOp::Embed, v, d, TensorFormat::I8, 0, 127, "emb", None);
            for (wn, sn, rows, cols, sh, op) in [
                ("wenc", "senc", ff, d, 9u8, LayerOp::T3Proj),
                ("wplan", "splan", 8, ff, 9, LayerOp::HeadT3),
            ] {
                let w = gen_t3_mat(&mut rng, rows, cols);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::T3Gray, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::T3Gray,
                    sh,
                    (cols as u64) * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfEven,
                EmitMode::RomPack,
                "picture-cmd-16",
                v,
                "test/sealed/painter-captions-v1.tsv",
                "0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d",
            )
        }
        ModelFamily::Critic => {
            let input = vec![1u8, 4, 8];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let emb = gen_i8_mat(&mut rng, v, d, 72);
            b.write_tensor("emb", TensorFormat::I8, vec![v, d], &emb)?;
            b.add_layer(LayerOp::Embed, v, d, TensorFormat::I8, 0, 127, "emb", None);
            let h_dim = 15usize;
            for (wn, sn, rows, cols, sh, op) in [
                ("whid", "shid", h_dim, d, 11u8, LayerOp::I8Proj),
                ("wscore", "sscore", 1, h_dim, 11, LayerOp::HeadI8),
            ] {
                let w = gen_i8_mat(&mut rng, rows, cols, 64);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::I8, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::I8,
                    sh,
                    (cols as u64) * 127 * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfUpCarry,
                EmitMode::RomPack,
                "critic-sym-16",
                v,
                "test/sealed/painter-captions-v1.tsv",
                "0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d",
            )
        }
        ModelFamily::SpeechFrontend => {
            // 3 (phone, is_end) pairs -> 12 bytes output stream, total package <= 4096 B -> asm-table eligible!
            let input = vec![2u8, 0, 5, 0, 9, 1];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let emb = gen_i8_mat(&mut rng, v, d, 72);
            b.write_tensor("emb", TensorFormat::I8, vec![v, d], &emb)?;
            b.add_layer(LayerOp::Embed, v, d, TensorFormat::I8, 0, 127, "emb", None);
            let dur: Vec<u8> = (0..v * 2).map(|i| 4u8 + ((i * 7 + 3) % 19) as u8).collect();
            b.write_tensor("dur_table", TensorFormat::U8, vec![v, 2], &dur)?;
            b.add_layer(LayerOp::TableLookup, v, 2, TensorFormat::U8, 0, 255, "dur_table", None);
            let wp = gen_i8_mat(&mut rng, 3, d, 64);
            let sp = gen_row_scales(&mut rng, 3, 11);
            b.write_tensor("wprosody", TensorFormat::I8, vec![3, d], &wp)?;
            b.write_tensor("sprosody", TensorFormat::RowScaleU16U8, vec![3], &sp)?;
            b.add_layer(
                LayerOp::HeadI8,
                3,
                d,
                TensorFormat::I8,
                11,
                (d as u64) * 127 * 127,
                "wprosody",
                Some("sprosody"),
            );
            (
                RoundingRule::FloorShift,
                EmitMode::AsmTable,
                "phones-16",
                v,
                "test/sealed/speech-eval-v1.tsv",
                "4abf7dc32e2668abdacf917926fe7b0e550912fbcafdb61645b79ecbbc42e8b9",
            )
        }
        ModelFamily::DecisionPolicy => {
            // Small <= 4096 B observation policy -> asm-table eligible!
            let obs: Vec<u8> = (0..d).map(|_| rng.next_i8(90) as u8).collect();
            b.write_tensor("input", TensorFormat::I8, vec![d], &obs)?;
            let h_dim = 15usize;
            let actions = 6usize;
            for (wn, sn, rows, cols, sh, op) in [
                ("whid", "shid", h_dim, d, 9u8, LayerOp::T3Proj),
                ("wact", "sact", actions, h_dim, 9, LayerOp::HeadT3),
            ] {
                let w = gen_t3_mat(&mut rng, rows, cols);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::T3Gray, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::T3Gray,
                    sh,
                    (cols as u64) * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfEven,
                EmitMode::AsmTable,
                "actions-6",
                actions,
                "test/sealed/decisions-eval-v1.tsv",
                "3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456",
            )
        }
        ModelFamily::SongWriter => {
            let input = vec![1u8, 4, 7];
            b.write_tensor("input", TensorFormat::U8, vec![input.len()], &input)?;
            let mut init = Vec::with_capacity(d * 4);
            for _ in 0..d * 2 {
                let val = i16::from(rng.next_i8(70)) * 3;
                init.extend_from_slice(&val.to_le_bytes());
            }
            b.write_tensor("init_state", TensorFormat::I16Le, vec![d * 2], &init)?;
            let emb = gen_i8_mat(&mut rng, v, d, 72);
            b.write_tensor("emb", TensorFormat::I8, vec![v, d], &emb)?;
            b.add_layer(LayerOp::Embed, v, d, TensorFormat::I8, 0, 127, "emb", None);
            for (wn, sn, rows, cols, sh, op) in [
                ("wz", "sz", d, d, 9u8, LayerOp::T3Proj),
                ("wv", "sv", d, d, 9, LayerOp::T3Proj),
                ("whid", "shid", ff, d, 9, LayerOp::T3Proj),
                ("wevt", "sevt", 4, ff, 9, LayerOp::HeadT3),
            ] {
                let w = gen_t3_mat(&mut rng, rows, cols);
                let s = gen_row_scales(&mut rng, rows, sh);
                b.write_tensor(wn, TensorFormat::T3Gray, vec![rows, cols], &w)?;
                b.write_tensor(sn, TensorFormat::RowScaleU16U8, vec![rows], &s)?;
                b.add_layer(
                    op,
                    rows,
                    cols,
                    TensorFormat::T3Gray,
                    sh,
                    (cols as u64) * 127,
                    wn,
                    Some(sn),
                );
            }
            (
                RoundingRule::HalfUpCarry,
                EmitMode::RomPack,
                "song-events-16",
                v,
                "test/sealed/domain-text-v1.txt",
                "ebe9ede18a45a1fa489988532a1414e155f233f4f37f7da989a5e4d1dc90aa62",
            )
        }
    };

    let sym_sha = sha256_hex(sym_name.as_bytes());
    let corpus_sha = sha256_hex(format!("synthetic-{}", family.as_str()).as_bytes());
    let manifest = PackageManifest {
        family,
        name: format!("synth-{}", family.as_str()),
        rounding,
        act_frac_bits: 6,
        logit_frac_bits: 6,
        accum_bits: 32,
        symbol_set_name: sym_name.to_string(),
        symbol_set_size: sym_size,
        symbol_set_sha256: sym_sha,
        emit_mode,
        recipe: "synthetic-ci-fixture".to_string(),
        seed: 104 + u64::from(family.id()),
        trainer_rev: "synthetic".to_string(),
        backend: "synthetic".to_string(),
        optimizer: "none".to_string(),
        schedule: "none".to_string(),
        updates: 0,
        parent_sha256: None,
        corpus_source: "synthetic-prng".to_string(),
        corpus_rev: "v1".to_string(),
        corpus_license: "Apache-2.0".to_string(),
        corpus_role: CorpusRole::Synthetic,
        corpus_split_rule: "synthetic".to_string(),
        corpus_sha256: corpus_sha,
        teacher_spec: "none".to_string(),
        judge_rubric: "none".to_string(),
        eval_dev_summary: "synthetic-t0-fixture".to_string(),
        eval_sealed_sha256: None,
        sealed: vec![SealedBinding {
            path: sealed_path.to_string(),
            sha256: sealed_sha.to_string(),
        }],
        corpus_docs: Vec::new(),
        layers: b.layers,
        tensors: b.tensors,
    };

    let manifest_path = dir.join("manifest.t4s");
    fs::write(&manifest_path, manifest.render())
        .map_err(|e| format!("write manifest {}: {e}", manifest_path.display()))?;
    Ok(manifest_path)
}

// ============================================================================
// CLI Entry Points: `model`, `pack`, `pkg-check`
// ============================================================================

pub(crate) fn run_model(args: &[String]) -> Result<String, String> {
    let sub = args.get(1).map(String::as_str).unwrap_or("");
    match sub {
        "check" => {
            let path = args
                .get(2)
                .map(PathBuf::from)
                .ok_or("usage: tokens4snes-cli model check <manifest>")?;
            let pkg = model_pkg::check_package(&path)?;
            Ok(format!(
                "model check passed: {} family={} ({}) rounding={} layers={} tensors={} bytes={} sealed={} manifest_sha256={}",
                pkg.manifest.name,
                pkg.manifest.family.as_str(),
                pkg.manifest.family.id(),
                pkg.manifest.rounding.as_str(),
                pkg.manifest.layers.len(),
                pkg.manifest.tensors.len(),
                pkg.total_tensor_bytes,
                pkg.manifest.sealed.len(),
                pkg.manifest_sha256
            ))
        }
        "emit-asm" => {
            let path = args
                .get(2)
                .map(PathBuf::from)
                .ok_or("usage: tokens4snes-cli model emit-asm <manifest> --out <file.inc> [--force]")?;
            let out = flag_path(args, "--out")
                .ok_or("model emit-asm requires --out <file.inc>")?;
            let force = args.iter().any(|a| a == "--force");
            let pkg = model_pkg::check_package(&path)?;
            let asm = model_pkg::emit_asm_tables(&pkg)?;
            crate::rombuild::publish_file(&out, asm.as_bytes(), force)?;
            Ok(format!(
                "model emit-asm wrote {} ({} bytes payload, sha256={})",
                out.display(),
                pkg.total_tensor_bytes,
                sha256_hex(asm.as_bytes())
            ))
        }
        _ => Err("usage: tokens4snes-cli model <check|emit-asm> <manifest> [...]".into()),
    }
}

pub(crate) fn run_pack(repo: &Path, args: &[String]) -> Result<String, String> {
    let manifest_path = args
        .get(1)
        .map(PathBuf::from)
        .ok_or("usage: tokens4snes-cli pack <manifest> --board lorom256|hirom4m|exhirom6m --out <rom.sfc> [--receipt <file>] [--allow-research] [--force]")?;
    let board = TargetBoard::parse(
        flag_value(args, "--board")
            .as_deref()
            .unwrap_or("hirom4m"),
    )?;
    let out_path = flag_path(args, "--out").ok_or("pack requires --out <rom.sfc>")?;
    let receipt_path = flag_path(args, "--receipt");
    let allow_research = args.iter().any(|a| a == "--allow-research");
    let place_upper = args.iter().any(|a| a == "--place-upper");
    let force = args.iter().any(|a| a == "--force");

    let pkg = model_pkg::check_package(&manifest_path)?;
    let packed = pack_verified(repo, &pkg, board, allow_research, place_upper)?;
    crate::rombuild::publish_file(&out_path, &packed.rom, force)?;
    if let Some(rp) = receipt_path {
        crate::rombuild::publish_file(&rp, packed.receipt.as_bytes(), force)?;
    }
    Ok(format!(
        "packed {} ({}) onto {} -> {} ({} bytes, SHA-256 {})",
        pkg.manifest.name,
        pkg.manifest.family.as_str(),
        board.name(),
        out_path.display(),
        packed.rom.len(),
        packed.rom_sha256
    ))
}

fn read_i16_slice(wram: &[u8], base: usize, len: usize) -> Result<Vec<i16>, String> {
    let raw = wram
        .get(base..base + len * 2)
        .ok_or("missing WRAM i16 slice")?;
    Ok(raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect())
}

const BOARD_PLAN: [(ModelFamily, TargetBoard, bool); 7] = [
    (ModelFamily::StockTransformer, TargetBoard::LoRom256, false),
    (ModelFamily::RecurrentText, TargetBoard::HiRom4M, false),
    (ModelFamily::PicturePlanner, TargetBoard::ExHiRom6M, true),
    (ModelFamily::Critic, TargetBoard::HiRom4M, false),
    (ModelFamily::SpeechFrontend, TargetBoard::LoRom256, false),
    (ModelFamily::DecisionPolicy, TargetBoard::LoRom256, false),
    (ModelFamily::SongWriter, TargetBoard::ExHiRom6M, true),
];

/// Labelled SHA-256 digests of the seven synthetic family cartridges
/// `pkg-check` packs and replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let temp = Scratch::new("pkg-digests")?;
    let mut out = Vec::with_capacity(BOARD_PLAN.len());
    for (family, board, upper) in BOARD_PLAN {
        let manifest_path = synthetic_package(&temp.path().join(family.as_str()), family)?;
        let pkg = model_pkg::check_package(&manifest_path)?;
        let packed = pack_verified(repo, &pkg, board, false, upper)?;
        out.push((format!("family {}", family.as_str()), sfc::sha256_hex(&packed.rom)));
    }
    Ok(out)
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("pkg-check requires --core <libretro.so>")?;
    let temp = Scratch::new("pkg-check")?;

    // Negative tamper tests first so model check and pack refuse invalid packages.
    run_negative_package_checks(repo, temp.path())?;

    let mut lines = vec![
        "Negative contract checks passed (tampered tensor SHA-256, bad T3 Gray byte, overflowing accum_bound, research-role pack refusal, missing sealed digest)".to_string(),
    ];

    for (family, board, upper) in BOARD_PLAN {
        let pkg_dir = temp.path().join(family.as_str());
        let manifest_path = synthetic_package(&pkg_dir, family)?;
        let pkg = model_pkg::check_package(&manifest_path)?;

        // Verify asm-table emission on small families that enable it.
        let asm_note = if pkg.manifest.emit_mode == EmitMode::AsmTable {
            let asm = model_pkg::emit_asm_tables(&pkg)?;
            if !asm.contains(".segment \"RODATA\"") || !asm.contains(&pkg.manifest_sha256) {
                return Err(format!("{}: emit_asm_tables output malformed", family.as_str()));
            }
            format!(", asm-table={} B", pkg.total_tensor_bytes)
        } else {
            String::new()
        };

        let packed = pack_verified(repo, &pkg, board, false, upper)?;
        let expected = eval_package_ref(&pkg)?;
        let run = emu::run_core(&core, &packed.rom, 0x0200, 1, 180, false)?;

        let want_pbr = if board == TargetBoard::LoRom256 { 0x00 } else { 0x80 };
        if run.wram.get(0x0200..0x0204) != Some(&[1, 0, want_pbr, family.id()]) {
            return Err(format!(
                "{} ({}): status mismatch done={:?} fault={:?} pbr={:?} fam={:?}",
                family.as_str(),
                board.name(),
                run.wram.get(0x0200),
                run.wram.get(0x0201),
                run.wram.get(0x0202),
                run.wram.get(0x0203)
            ));
        }
        if run.wram.get(0x01B0..0x01B2) != Some(&0xAC35u16.to_le_bytes()) {
            return Err(format!("{}: stack canary corrupted", family.as_str()));
        }
        // Check Job 1 final state (RT_DONE=4) and Job 2 mid-backend cancel (RT_CANCELLED=5, frag=0).
        let j1_state = run.wram[0x020A];
        let j2_state = run.wram[0x020B];
        let j2_frag = u16::from_le_bytes([run.wram[0x020C], run.wram[0x020D]]);
        let j1_frags = usize::from(u16::from_le_bytes([run.wram[0x0206], run.wram[0x0207]]));
        if j1_state != 4 || j2_state != 5 || j2_frag != 0 {
            return Err(format!(
                "{}: kit lifecycle mismatch j1_state={j1_state} j2_state={j2_state} j2_frag={j2_frag}",
                family.as_str()
            ));
        }
        // Check manifest SHA-256 8-byte prefix echoed by cartridge.
        let mut want_pfx = [0u8; 8];
        for (i, slot) in want_pfx.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&pkg.manifest_sha256[i * 2..i * 2 + 2], 16)
                .map_err(|_| "manifest hash hex")?;
        }
        if run.wram.get(0x0210..0x0218) != Some(&want_pfx) {
            return Err(format!("{}: manifest hash prefix mismatch", family.as_str()));
        }
        // Check Job 1 fragment output stream byte-for-byte.
        if j1_frags != expected.out_stream.len()
            || run.wram.get(0x0220..0x0220 + j1_frags) != Some(expected.out_stream.as_slice())
        {
            return Err(format!(
                "{}: fragment stream mismatch got={:?} want={:?}",
                family.as_str(),
                run.wram.get(0x0220..0x0220 + j1_frags),
                expected.out_stream
            ));
        }
        // Check final logits byte-for-byte.
        let got_logits = read_i16_slice(&run.wram, 0x0A00, expected.final_logits.len())?;
        if got_logits != expected.final_logits {
            return Err(format!(
                "{}: final logits mismatch got={got_logits:?} want={:?}",
                family.as_str(),
                expected.final_logits
            ));
        }
        if let Some(ref want_h) = expected.state_h {
            let got_h = read_i16_slice(&run.wram, 0x04C0, want_h.len())?;
            if got_h != *want_h {
                return Err(format!(
                    "{}: recurrent state h mismatch got={got_h:?} want={want_h:?}",
                    family.as_str()
                ));
            }
        }
        if let Some(ref want_p) = expected.state_p {
            let got_p = read_i16_slice(&run.wram, 0x0580, want_p.len())?;
            if got_p != *want_p {
                return Err(format!(
                    "{}: token-shift state p mismatch got={got_p:?} want={want_p:?}",
                    family.as_str()
                ));
            }
        }
        if !expected.routes.is_empty()
            && run.wram.get(0x0218..0x0218 + expected.routes.len())
                != Some(expected.routes.as_slice())
        {
            return Err(format!("{}: router log mismatch", family.as_str()));
        }

        let bank_tag = if upper { "upper-2MiB" } else { "lower" };
        lines.push(format!(
            "family {} ({}, {}, {}, {}): {} fragment bytes + {} logits matched T0 exact, kit DP=$0800 DONE & DP=$0900 CANCELLED{asm_note}, ROM SHA-256 {}",
            family.id(),
            family.as_str(),
            board.name(),
            bank_tag,
            pkg.manifest.rounding.as_str(),
            expected.out_stream.len(),
            expected.final_logits.len(),
            packed.rom_sha256
        ));
    }

    Ok(lines.join("\n"))
}

fn run_negative_package_checks(repo: &Path, root: &Path) -> Result<(), String> {
    // 1. Flipped tensor byte caught by SHA-256 check.
    let dir1 = root.join("neg-sha");
    let m1 = synthetic_package(&dir1, ModelFamily::DecisionPolicy)?;
    let wpath = dir1.join("tensors/whid.t4t");
    let mut raw = fs::read(&wpath).map_err(|e| format!("read neg tensor: {e}"))?;
    raw[0] ^= 0x02;
    fs::write(&wpath, &raw).map_err(|e| format!("write neg tensor: {e}"))?;
    if model_pkg::check_package(&m1).is_ok() {
        return Err("negative test failed: tampered tensor byte was accepted".into());
    }

    // 2. Odd / out-of-range T3 Gray byte caught even when SHA-256 matches.
    let dir2 = root.join("neg-t3");
    let m2 = synthetic_package(&dir2, ModelFamily::DecisionPolicy)?;
    let wpath2 = dir2.join("tensors/whid.t4t");
    let mut raw2 = fs::read(&wpath2).map_err(|e| format!("read neg2 tensor: {e}"))?;
    let old_hash = sha256_hex(&raw2);
    raw2[0] = 53; // invalid odd > 52 T3 Gray byte
    let new_hash = sha256_hex(&raw2);
    fs::write(&wpath2, &raw2).map_err(|e| format!("write neg2 tensor: {e}"))?;
    let mtxt = fs::read_to_string(&m2).map_err(|e| format!("read m2: {e}"))?;
    fs::write(&m2, mtxt.replace(&old_hash, &new_hash)).map_err(|e| format!("write m2: {e}"))?;
    if model_pkg::check_package(&m2).is_ok() {
        return Err("negative test failed: invalid T3 Gray byte was accepted".into());
    }

    // 3. Overflowing T3 accumulator bound (> 32767) caught.
    let dir3 = root.join("neg-bound");
    let m3 = synthetic_package(&dir3, ModelFamily::DecisionPolicy)?;
    let mtxt3 = fs::read_to_string(&m3).map_err(|e| format!("read m3: {e}"))?;
    fs::write(&m3, mtxt3.replace("\t1524\t", "\t40000\t")).map_err(|e| format!("write m3: {e}"))?;
    if model_pkg::check_package(&m3).is_ok() {
        return Err("negative test failed: overflowing T3 accum_bound was accepted".into());
    }

    // 4. Research corpus_role refused by pack without --allow-research.
    let dir4 = root.join("neg-research");
    let m4 = synthetic_package(&dir4, ModelFamily::Critic)?;
    let mtxt4 = fs::read_to_string(&m4).map_err(|e| format!("read m4: {e}"))?;
    fs::write(&m4, mtxt4.replace("corpus_role\tsynthetic", "corpus_role\tresearch"))
        .map_err(|e| format!("write m4: {e}"))?;
    let pkg4 = model_pkg::check_package(&m4)?;
    if pack_verified(repo, &pkg4, TargetBoard::HiRom4M, false, false).is_ok() {
        return Err("negative test failed: research-role package packed without flag".into());
    }

    // 5. Missing sealed-set binding rejected.
    let dir5 = root.join("neg-sealed");
    let m5 = synthetic_package(&dir5, ModelFamily::Critic)?;
    let mtxt5: String = fs::read_to_string(&m5)
        .map_err(|e| format!("read m5: {e}"))?
        .lines()
        .filter(|l| !l.starts_with("sealed\t"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&m5, mtxt5).map_err(|e| format!("write m5: {e}"))?;
    if model_pkg::check_package(&m5).is_ok() {
        return Err("negative test failed: manifest without sealed digest was accepted".into());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_accum_matches_all_three_rounding_rules_including_negative_ties() {
        assert_eq!(scale_accum(5, 1, 1, RoundingRule::FloorShift), 2);
        assert_eq!(scale_accum(5, 1, 1, RoundingRule::HalfUpCarry), 3);
        assert_eq!(scale_accum(5, 1, 1, RoundingRule::HalfEven), 2);
        assert_eq!(scale_accum(7, 1, 1, RoundingRule::HalfEven), 4);
        assert_eq!(scale_accum(-5, 1, 1, RoundingRule::FloorShift), -3);
        assert_eq!(scale_accum(-5, 1, 1, RoundingRule::HalfUpCarry), -2);
        assert_eq!(scale_accum(-5, 1, 1, RoundingRule::HalfEven), -2);
        assert_eq!(scale_accum(-3, 1, 1, RoundingRule::HalfEven), -2);
        assert_eq!(scale_accum(1_000_000, 200, 2, RoundingRule::HalfUpCarry), i16::MAX);
        assert_eq!(scale_accum(-1_000_000, 200, 2, RoundingRule::HalfUpCarry), i16::MIN);
    }

    #[test]
    fn all_seven_synthetic_families_pass_model_check_and_reference() -> Result<(), String> {
        let temp = Scratch::new("pkg-unit")?;
        for fam in ModelFamily::ALL {
            let dir = temp.path().join(fam.as_str());
            let mpath = synthetic_package(&dir, fam)?;
            let pkg = model_pkg::check_package(&mpath)?;
            let out = eval_package_ref(&pkg)?;
            assert!(!out.out_stream.is_empty(), "empty stream for {}", fam.as_str());
            assert!(!out.final_logits.is_empty(), "empty logits for {}", fam.as_str());
            if pkg.manifest.emit_mode == EmitMode::AsmTable {
                let asm = model_pkg::emit_asm_tables(&pkg)?;
                assert!(asm.contains(".byte "));
            }
        }
        Ok(())
    }

    #[test]
    fn model_pkg_rejects_directories_and_symlinks() -> Result<(), String> {
        let temp = Scratch::new("pkg-sec")?;
        // Directory passed as manifest must fail closed.
        assert!(model_pkg::check_package(temp.path()).is_err());

        #[cfg(unix)]
        {
            let real_dir = temp.path().join("real");
            let real_manifest = synthetic_package(&real_dir, ModelFamily::DecisionPolicy)?;
            let link_manifest = temp.path().join("link.t4s");
            std::os::unix::fs::symlink(&real_manifest, &link_manifest)
                .map_err(|e| format!("symlink: {e}"))?;
            assert!(
                model_pkg::check_package(&link_manifest).is_err(),
                "manifest symlink must be rejected"
            );
            // Tensor symlink inside package must also be rejected.
            let tpath = real_dir.join("tensors/whid.t4t");
            let target = temp.path().join("external.t4t");
            fs::rename(&tpath, &target).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&target, &tpath).map_err(|e| e.to_string())?;
            assert!(
                model_pkg::check_package(&real_manifest).is_err(),
                "tensor symlink must be rejected"
            );
        }
        Ok(())
    }
}
