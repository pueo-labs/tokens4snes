//! Budget-aware console shape checker and search (`model-fit`, #39 and #129).
//!
//! Rejects shapes that break any SNES period-hardware constraint before
//! training starts:
//! 1. 8 KiB low-mirror lookup/scratch/stack/NMI budget
//! 2. 128 KiB WRAM working-state / KV-cache budget
//! 3. Board SRAM resume-state budget
//! 4. Period cartridge ROM budget (512 KiB LoROM, 4 MiB HiROM, 6 MiB ExHiROM)
//! 5. Integer accumulator L1 overflow bound
//!
//! Every projected cycle count is explicitly labeled as an estimate with no
//! parity tier until measured on both Snes9x and Mesen-S.

use crate::ckpt::Shape;
use crate::flag;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    LoRom512K,
    HiRom4M,
    ExHiRom6M,
}

impl Board {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "lorom-512k" => Ok(Self::LoRom512K),
            "hirom-4m" => Ok(Self::HiRom4M),
            "exhirom-6m" => Ok(Self::ExHiRom6M),
            _ => Err(format!("unknown board {s:?}: expected lorom-512k, hirom-4m, or exhirom-6m")),
        }
    }

    pub fn rom_bytes(self) -> usize {
        match self {
            Self::LoRom512K => 512 * 1024,
            Self::HiRom4M => 4 * 1024 * 1024,
            Self::ExHiRom6M => 6 * 1024 * 1024,
        }
    }

    pub fn code_reserve_bytes(self) -> usize {
        match self {
            Self::LoRom512K => 64 * 1024,
            Self::HiRom4M | Self::ExHiRom6M => 192 * 1024,
        }
    }

    pub fn sram_bytes(self) -> usize {
        match self {
            Self::LoRom512K => 8 * 1024,
            Self::HiRom4M | Self::ExHiRom6M => 32 * 1024,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::LoRom512K => "lorom-512k",
            Self::HiRom4M => "hirom-4m",
            Self::ExHiRom6M => "exhirom-6m",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageFormat {
    Int8,
    Ternary3,
    Ternary4,
    Ternary5,
    TwoBit4,
}

impl StorageFormat {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "int8" => Ok(Self::Int8),
            "t3" => Ok(Self::Ternary3),
            "t4" => Ok(Self::Ternary4),
            "t5" | "t5-p1" | "t5-p2" => Ok(Self::Ternary5),
            "q2" => Ok(Self::TwoBit4),
            _ => Err(format!("unknown format {s:?}: expected int8, t3, t4, t5, or q2")),
        }
    }

    /// Bytes required to store `n` weights including per-row scale metadata.
    pub fn matrix_bytes(self, rows: usize, cols: usize) -> usize {
        let bytes_per_row = match self {
            Self::Int8 => cols,
            Self::Ternary3 => cols.div_ceil(3),
            Self::Ternary4 => cols.div_ceil(4),
            Self::Ternary5 => cols.div_ceil(5),
            Self::TwoBit4 => cols.div_ceil(4),
        };
        // Add 2 bytes per row for Q scale / shift metadata.
        rows * (bytes_per_row + 2)
    }

    /// Low-mirror lookup table bytes needed for a matrix with input width `cols`.
    /// (capacity-math.md section 2: T3 uses 27 entries = 54 B per group of 3;
    /// T4/Q2 uses 81/256 entries per group of 4; int8 uses no per-group LUT.)
    pub fn mirror_lut_bytes(self, cols: usize) -> usize {
        match self {
            Self::Int8 => cols * 2,
            Self::Ternary3 => cols.div_ceil(3) * 54,
            Self::Ternary4 => cols.div_ceil(4) * 162,
            Self::Ternary5 => cols.div_ceil(5) * 486,
            Self::TwoBit4 => cols.div_ceil(4) * 512,
        }
    }

    pub fn max_weight_mag(self) -> u64 {
        match self {
            Self::Int8 => 127,
            Self::Ternary3 | Self::Ternary4 | Self::Ternary5 => 1,
            Self::TwoBit4 => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Int8 => "int8",
            Self::Ternary3 => "t3",
            Self::Ternary4 => "t4",
            Self::Ternary5 => "t5",
            Self::TwoBit4 => "q2",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    Transformer,
    Recurrent,
}

impl Arch {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "transformer" => Ok(Self::Transformer),
            "recurrent" => Ok(Self::Recurrent),
            _ => Err(format!("unknown arch {s:?}: expected transformer or recurrent")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Transformer => "transformer",
            Self::Recurrent => "recurrent",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FitSpec {
    pub shape: Shape,
    pub board: Board,
    pub format: StorageFormat,
    pub arch: Arch,
    pub positions: usize,
    pub ngram_rom_bytes: usize,
    pub untied_head: bool,
    pub experts: usize,
}

#[derive(Clone, Debug)]
pub struct FitReport {
    pub feasible: bool,
    pub rom_used: usize,
    pub rom_limit: usize,
    pub wram_used: usize,
    pub wram_limit: usize,
    pub mirror_used: usize,
    pub mirror_limit: usize,
    pub sram_used: usize,
    pub sram_limit: usize,
    pub max_abs_accum: u64,
    pub accum_limit: u64,
    pub stored_weights: usize,
    pub active_weights: usize,
    pub violations: Vec<String>,
}

/// Fixed low-mirror allowance for stack, direct page, NMI and display state.
/// A declared planning figure: it is not derived from, or measured on, any ROM build.
pub const MIRROR_DECLARED_RESERVE: usize = 2048;

/// Fixed WRAM allowance for system, UI and shadow state. Declared, not measured.
pub const WRAM_DECLARED_RESERVE: usize = 16 * 1024;

/// Evaluates static hardware feasibility for one candidate console model.
pub fn check_fit(spec: &FitSpec) -> FitReport {
    let s = spec.shape;
    let d = s.dim;
    let h = s.hidden;
    let l = s.layers;
    let kv = s.kv();
    let v = s.vocab;

    // Input embedding stays int8; linear projections & optional untied head use `spec.format`.
    let emb_bytes = StorageFormat::Int8.matrix_bytes(v, d);
    let head_bytes = if spec.untied_head {
        spec.format.matrix_bytes(v, d)
    } else {
        0
    };
    let per_layer_proj_bytes = match spec.arch {
        Arch::Transformer => {
            spec.format.matrix_bytes(d, d) // wq
                + spec.format.matrix_bytes(kv, d) // wk
                + spec.format.matrix_bytes(kv, d) // wv
                + spec.format.matrix_bytes(d, d) // wo
                + spec.format.matrix_bytes(h, d) // w1
                + spec.format.matrix_bytes(d, h) // w2
                + spec.format.matrix_bytes(h, d) // w3
        }
        Arch::Recurrent => {
            // minGRU-style token-shift gated recurrence (Wz, Wv, Wo) + optional routed MoE FFN (#131, #133).
            let exp = spec.experts.max(1);
            let router = if exp > 1 { spec.format.matrix_bytes(exp, d) } else { 0 };
            spec.format.matrix_bytes(d, d) * 3
                + router
                + exp * (spec.format.matrix_bytes(h, d) + spec.format.matrix_bytes(d, h))
        }
    };
    let norms_bytes = (2 * l + 1) * d * 2;
    let rom_used = spec.board.code_reserve_bytes()
        + emb_bytes
        + head_bytes
        + l * per_layer_proj_bytes
        + norms_bytes
        + spec.ngram_rom_bytes;
    let rom_limit = spec.board.rom_bytes();

    // Active weights per token (top-1 expert) vs total stored weights across all experts.
    let exp = spec.experts.max(1);
    let active_weights = match spec.arch {
        Arch::Transformer => {
            v * d + l * (2 * d * d + 2 * kv * d + 3 * h * d)
        }
        Arch::Recurrent => {
            let r_w = if exp > 1 { exp * d } else { 0 };
            let head_w = if spec.untied_head { v * d } else { 0 };
            head_w + l * (3 * d * d + r_w + 2 * h * d)
        }
    };
    let stored_weights = match spec.arch {
        Arch::Transformer => active_weights,
        Arch::Recurrent => {
            let r_w = if exp > 1 { exp * d } else { 0 };
            let head_w = if spec.untied_head { v * d } else { 0 };
            v * d + head_w + l * (3 * d * d + r_w + exp * 2 * h * d)
        }
    };

    // Low 8 KiB mirror: a declared 2,048 B allowance for stack, direct page, NMI and
    // display state, leaving 6,144 B for projection LUTs and activation scratch.
    let widest_in = d.max(h);
    let mirror_used =
        MIRROR_DECLARED_RESERVE + spec.format.mirror_lut_bytes(widest_in) + widest_in * 2;
    let mirror_limit = 8192usize;

    // 128 KiB WRAM: 16 KiB fixed system/UI/shadow reserve + state/KV + activations.
    let state_bytes = match spec.arch {
        Arch::Transformer => {
            // Packed int8 K + V + per-head scale bytes across L layers and P positions.
            l * spec.positions * (2 * kv + 4)
        }
        Arch::Recurrent => {
            // Fixed-size recurrent hidden state (i16) + token-shift prev (i16) per layer.
            l * (d * 2 * 2)
        }
    };
    let wram_used = WRAM_DECLARED_RESERVE + state_bytes + (d + h) * 4 + v * 2;
    let wram_limit = 112 * 1024;

    // SRAM resume state: recurrent state or compact token-id save record.
    let sram_used = match spec.arch {
        Arch::Transformer => 256 + spec.positions * 2,
        Arch::Recurrent => 256 + state_bytes,
    };
    let sram_limit = spec.board.sram_bytes();

    // Worst-case signed accumulator L1 bound: widest_in * 127 * max_weight_mag.
    let max_abs_accum = (widest_in as u64) * 127u64 * spec.format.max_weight_mag();
    // Ternary lookup path uses 16-bit signed accumulator (<= 32,767); int8 uses 24-bit signed (<= 8,388,607).
    let accum_limit = match spec.format {
        StorageFormat::Int8 => (1u64 << 23) - 1,
        StorageFormat::Ternary3
        | StorageFormat::Ternary4
        | StorageFormat::Ternary5
        | StorageFormat::TwoBit4 => 32_767,
    };

    let mut violations = Vec::new();
    if rom_used > rom_limit {
        violations.push(format!("ROM {rom_used} B exceeds {} limit {rom_limit} B", spec.board.name()));
    }
    if mirror_used > mirror_limit {
        violations.push(format!(
            "low-mirror {mirror_used} B (widest input {widest_in}) exceeds 8 KiB mirror limit {mirror_limit} B"
        ));
    }
    if wram_used > wram_limit {
        violations.push(format!("WRAM {wram_used} B exceeds 112 KiB working limit {wram_limit} B"));
    }
    if sram_used > sram_limit {
        violations.push(format!("SRAM {sram_used} B exceeds board SRAM limit {sram_limit} B"));
    }
    if max_abs_accum > accum_limit {
        violations.push(format!(
            "accumulator worst-case L1 {max_abs_accum} exceeds signed bound {accum_limit}"
        ));
    }

    FitReport {
        feasible: violations.is_empty(),
        rom_used,
        rom_limit,
        wram_used,
        wram_limit,
        mirror_used,
        mirror_limit,
        sram_used,
        sram_limit,
        max_abs_accum,
        accum_limit,
        stored_weights,
        active_weights,
        violations,
    }
}

pub fn run(args: &[String]) -> Result<String, String> {
    let board = Board::parse(&flag(args, "--board").unwrap_or_else(|| "hirom-4m".into()))?;
    let format = StorageFormat::parse(&flag(args, "--format").unwrap_or_else(|| "t3".into()))?;
    let arch = Arch::parse(&flag(args, "--arch").unwrap_or_else(|| "recurrent".into()))?;
    let positions: usize = flag(args, "--positions")
        .map_or(Ok(256), |v| v.parse())
        .map_err(|_| "invalid --positions")?;
    let ngram_kib: usize = flag(args, "--ngram-kib")
        .map_or(Ok(0), |v| v.parse())
        .map_err(|_| "invalid --ngram-kib")?;
    let experts: usize = flag(args, "--experts")
        .map_or(Ok(1), |v| v.parse())
        .map_err(|_| "invalid --experts")?;
    let untied_head = args.iter().any(|a| a == "--untied-head");

    if args.iter().any(|a| a == "--search") {
        let mut out = format!(
            "model-fit search (board={}, format={}, arch={}, positions={}; cost figures are estimates, no parity tier; \
             totals include declared reserves, not measured: mirror {MIRROR_DECLARED_RESERVE} B, WRAM {WRAM_DECLARED_RESERVE} B, ROM code {} B)\n\
             shape\tactive_weights\trom_kib\tmirror_b\twram_kib\tsram_b\taccum_l1\n",
            board.name(),
            format.name(),
            arch.name(),
            positions,
            board.code_reserve_bytes()
        );
        let mut found = Vec::new();
        for dim in [64usize, 96, 128, 160, 192] {
            for hidden_mult in [2usize, 3] {
                let hidden = dim * hidden_mult;
                for layers in [2usize, 3, 4, 5, 6] {
                    let heads = if dim.is_multiple_of(8) { 8 } else { 4 };
                    let kv_heads = 2;
                    let shape = Shape {
                        dim,
                        hidden,
                        layers,
                        heads,
                        kv_heads,
                        vocab: 512,
                        context: positions.max(64),
                    };
                    if shape.validate().is_err() {
                        continue;
                    }
                    let report = check_fit(&FitSpec {
                        shape,
                        board,
                        format,
                        arch,
                        positions,
                        ngram_rom_bytes: ngram_kib * 1024,
                        untied_head,
                        experts,
                    });
                    if report.feasible {
                        found.push((shape, report));
                    }
                }
            }
        }
        found.sort_by_key(|a| std::cmp::Reverse(a.1.active_weights));
        for (shape, r) in found.iter().take(12) {
            writeln!(
                out,
                "{}\t{}\t{:.1}\t{}\t{:.1}\t{}\t{}",
                shape.label(),
                r.active_weights,
                r.rom_used as f64 / 1024.0,
                r.mirror_used,
                r.wram_used as f64 / 1024.0,
                r.sram_used,
                r.max_abs_accum
            )
            .unwrap();
        }
        if found.is_empty() {
            return Err("model-fit search found 0 feasible shapes for these hardware constraints".into());
        }
        return Ok(out.trim_end().to_owned());
    }

    let shape_str = flag(args, "--shape").unwrap_or_else(|| "64,172,5,8,4".into());
    let shape = Shape::parse(&shape_str, positions.max(64))?;
    let report = check_fit(&FitSpec {
        shape,
        board,
        format,
        arch,
        positions,
        ngram_rom_bytes: ngram_kib * 1024,
        untied_head,
        experts,
    });
    let summary = format!(
        "model-fit {} (board={}, format={}, arch={}, experts={}, positions={}): {}\n\
         ROM {}/{} B | mirror {}/{} B | WRAM {}/{} B | SRAM {}/{} B | accum L1 {}/{} | stored {} | active {}\n\
         declared reserves counted in the totals above (planning allowances, not measured from a build): \
         mirror {MIRROR_DECLARED_RESERVE} B, WRAM {WRAM_DECLARED_RESERVE} B, ROM code {} B",
        shape.label(),
        board.name(),
        format.name(),
        arch.name(),
        experts,
        positions,
        if report.feasible { "FEASIBLE" } else { "INFEASIBLE" },
        report.rom_used,
        report.rom_limit,
        report.mirror_used,
        report.mirror_limit,
        report.wram_used,
        report.wram_limit,
        report.sram_used,
        report.sram_limit,
        report.max_abs_accum,
        report.accum_limit,
        report.stored_weights,
        report.active_weights,
        board.code_reserve_bytes(),
    );
    if report.feasible {
        Ok(summary)
    } else {
        Err(format!("{summary}\nviolations:\n  - {}", report.violations.join("\n  - ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_labels_the_fixed_reserves_as_declared_not_measured() {
        let args: Vec<String> = ["model-fit", "--shape", "64,172,5,8,4"].iter().map(|s| s.to_string()).collect();
        // Feasible or not, the summary carries the label (the default board is hirom-4m).
        let summary = run(&args).unwrap_or_else(|violations| violations);
        assert!(
            summary.contains("declared reserves counted in the totals above (planning allowances, not measured from a build): mirror 2048 B, WRAM 16384 B, ROM code 196608 B"),
            "{summary}"
        );
    }

    #[test]
    fn stock_shape_fits_lorom_and_oversized_shape_is_rejected() {
        let stock = check_fit(&FitSpec {
            shape: Shape::STOCK,
            board: Board::LoRom512K,
            format: StorageFormat::Int8,
            arch: Arch::Transformer,
            positions: 256,
            ngram_rom_bytes: 0,
            untied_head: false,
            experts: 1,
        });
        assert!(stock.feasible, "{:?}", stock.violations);

        // An oversized 3.5M shape must fail 512 KiB LoROM ROM and low-mirror bounds.
        let big = check_fit(&FitSpec {
            shape: Shape::parse("256,688,5,8,1", 256).unwrap(),
            board: Board::LoRom512K,
            format: StorageFormat::Ternary4,
            arch: Arch::Recurrent,
            positions: 256,
            ngram_rom_bytes: 0,
            untied_head: true,
            experts: 1,
        });
        assert!(!big.feasible);
        assert!(big.violations.iter().any(|v| v.contains("low-mirror")), "{:?}", big.violations);
        assert!(big.violations.iter().any(|v| v.contains("ROM")), "{:?}", big.violations);
        assert!(big.violations.iter().any(|v| v.contains("accumulator")), "{:?}", big.violations);

        // Compact ternary recurrent MoE shape (4 experts/layer) fits 4 MiB HiROM cleanly.
        let compact = check_fit(&FitSpec {
            shape: Shape::parse("96,192,4,8,2", 256).unwrap(),
            board: Board::HiRom4M,
            format: StorageFormat::Ternary3,
            arch: Arch::Recurrent,
            positions: 256,
            ngram_rom_bytes: 512 * 1024,
            untied_head: true,
            experts: 4,
        });
        assert!(compact.feasible, "{:?}", compact.violations);
        assert!(compact.stored_weights > compact.active_weights);
    }

    #[test]
    fn budget_search_returns_feasible_candidates() {
        let report = run(&[
            "model-fit".into(),
            "--search".into(),
            "--board".into(),
            "hirom-4m".into(),
            "--format".into(),
            "t3".into(),
            "--arch".into(),
            "recurrent".into(),
        ])
        .unwrap();
        assert!(report.contains("estimates, no parity tier"), "{report}");
        assert!(report.lines().count() >= 4, "{report}");
    }
}
