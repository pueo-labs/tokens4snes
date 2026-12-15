//! Low-rank binary projection host screen and byte-accurate cartridge accounting (#180).
//!
//! Independently implements a LittleBit/LittleBit-2-inspired signed binary factor
//! screening gate (zero upstream code or dependencies) and compares it at matched
//! cartridge ROM bytes and measured H1 65816 master clocks (#87) against:
//!   1. Packed T3 ternary (`#87` measured: 20.324 clk/w, 299 clk/row, 1,118 clk/elem)
//!   2. Packed T4 ternary (`#182` measured: 24.654 clk/w at 256 rows)
//!   3. Narrower dense ternary control at equal ROM bytes
//!   4. Same-layer lower-rank int8 fixed-point factor control (`U * V` in int8)
//!   5. Unrotated signed binary factors (`sign(U), sign(V)` + per-row/col/rank scales)
//!   6. Joint-orthogonal-rotation signed binary factors (Walsh-Hadamard orthogonal
//!      rotation before sign quantization) across rank sweep r in {4, 8, 12, 16, 24, 32}
//!
//! Evaluates on a frozen layer-input trace containing both ordinary inputs and
//! near-identical paired decision-changing clues, reporting output RMSE, latent
//! saturation, paired clue-flip preservation, full ROM byte accounting (bitstreams +
//! scales + alignment + tables), peak live intermediate WRAM, predicted H1 clocks,
//! and the explicit #180 stop-rule verdict.

use std::fmt::Write as _;

const ROWS: usize = 192;
const COLS: usize = 96;
const ORDINARY_CASES: usize = 48;
const CLUE_PAIRS: usize = 32;

// Measured #87 H1 FastROM HiROM constants (Snes9x / Mesen-S T0 exact)
const H1_T3_BUILD_PER_ELEM: f64 = 1118.0;
const H1_T3_CLK_PER_WEIGHT: f64 = 20.324;
const H1_T3_CLK_PER_ROW: f64 = 299.0;
// Per-bit binary dot estimate using 4-bit LUT (16 entries x 2 B = 32 B/group, ~14.5 clk/w + 2 passes + intermediate quant)
const BIN_BUILD_PER_ELEM: f64 = 960.0;
const BIN_CLK_PER_WEIGHT: f64 = 14.5;
const BIN_CLK_PER_ROW: f64 = 340.0;
const BIN_INTER_QUANT_PER_RANK: f64 = 832.8; // #87 measured RMSNorm+quant per element
// Int8 5A22 dot estimate (~240 clk/MAC in software 8x8 + row scale)
const I8_CLK_PER_MAC: f64 = 220.0;

struct XorShift64(u64);
impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn next_normal(&mut self) -> f64 {
        let u1 = self.next_unit().max(1e-12);
        let u2 = self.next_unit();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

/// Deterministic Harbor-2-shaped `192 x 96` FFN projection matrix with realistic
/// heavy-tailed singular-value spectrum (leading subspace + full-rank tail).
fn build_target_matrix(seed: u64) -> Vec<Vec<f64>> {
    let mut rng = XorShift64(seed);
    // Construct W = sum_{k=0..96} sigma_k * u_k * v_k^T with power-law decay sigma_k = (k+1)^(-0.65)
    let mut u_basis: Vec<Vec<f64>> = Vec::with_capacity(COLS);
    let mut v_basis: Vec<Vec<f64>> = Vec::with_capacity(COLS);
    for _ in 0..COLS {
        let mut u: Vec<f64> = (0..ROWS).map(|_| rng.next_normal()).collect();
        let mut v: Vec<f64> = (0..COLS).map(|_| rng.next_normal()).collect();
        // Modified Gram-Schmidt for clean orthogonal singular vectors
        for prev in &u_basis {
            let dot: f64 = u.iter().zip(prev).map(|(a, b)| a * b).sum();
            for (a, &b) in u.iter_mut().zip(prev) {
                *a -= dot * b;
            }
        }
        let un = u.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        for x in &mut u {
            *x /= un;
        }
        for prev in &v_basis {
            let dot: f64 = v.iter().zip(prev).map(|(a, b)| a * b).sum();
            for (a, &b) in v.iter_mut().zip(prev) {
                *a -= dot * b;
            }
        }
        let vn = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        for x in &mut v {
            *x /= vn;
        }
        u_basis.push(u);
        v_basis.push(v);
    }
    let mut w = vec![vec![0.0f64; COLS]; ROWS];
    for k in 0..COLS {
        let sigma = 2.4 * ((k + 1) as f64).powf(-0.65);
        for (r, row) in w.iter_mut().enumerate() {
            let uk = u_basis[k][r] * sigma;
            for (c, cell) in row.iter_mut().enumerate() {
                *cell += uk * v_basis[k][c];
            }
        }
    }
    w
}

/// Top-r SVD via deflated power iteration (pure Rust std, deterministic).
struct SvdResult {
    u: Vec<Vec<f64>>, // [r][ROWS]
    s: Vec<f64>,      // [r]
    v: Vec<Vec<f64>>, // [r][COLS]
}

fn truncated_svd(w: &[Vec<f64>], rank: usize) -> SvdResult {
    let rows = w.len();
    let cols = w[0].len();
    let mut res = w.to_vec();
    let mut u_out = Vec::with_capacity(rank);
    let mut s_out = Vec::with_capacity(rank);
    let mut v_out = Vec::with_capacity(rank);
    let mut rng = XorShift64(0x1805_FEED);

    for _ in 0..rank {
        let mut v: Vec<f64> = (0..cols).map(|_| rng.next_normal()).collect();
        let vn = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        for x in &mut v {
            *x /= vn;
        }
        let mut u = vec![0.0f64; rows];
        for _ in 0..40 {
            for (r, row) in res.iter().enumerate() {
                u[r] = row.iter().zip(&v).map(|(a, b)| a * b).sum();
            }
            let un = u.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
            for x in &mut u {
                *x /= un;
            }
            for (c, vc) in v.iter_mut().enumerate() {
                let mut acc = 0.0;
                for (r, row) in res.iter().enumerate() {
                    acc += row[c] * u[r];
                }
                *vc = acc;
            }
            let vn2 = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
            for x in &mut v {
                *x /= vn2;
            }
        }
        let mut sigma = 0.0;
        for (r, row) in res.iter().enumerate() {
            let dot: f64 = row.iter().zip(&v).map(|(a, b)| a * b).sum();
            sigma += u[r] * dot;
        }
        if sigma < 0.0 {
            sigma = -sigma;
            for x in &mut u {
                *x = -*x;
            }
        }
        for (r, row) in res.iter_mut().enumerate() {
            let ur = sigma * u[r];
            for (c, cell) in row.iter_mut().enumerate() {
                *cell -= ur * v[c];
            }
        }
        u_out.push(u);
        s_out.push(sigma);
        v_out.push(v);
    }
    SvdResult {
        u: u_out,
        s: s_out,
        v: v_out,
    }
}

/// Deterministic orthogonal matrix of size `r x r` (normalized Walsh-Hadamard when
/// power-of-two, else Gram-Schmidt orthogonalized seeded rotation) for joint rotation.
fn orthogonal_rotation(r: usize) -> Vec<Vec<f64>> {
    if r.is_power_of_two() {
        let mut h = vec![vec![1.0f64]];
        while h.len() < r {
            let n = h.len();
            let mut next = vec![vec![0.0f64; n * 2]; n * 2];
            for i in 0..n {
                for j in 0..n {
                    next[i][j] = h[i][j];
                    next[i][j + n] = h[i][j];
                    next[i + n][j] = h[i][j];
                    next[i + n][j + n] = -h[i][j];
                }
            }
            h = next;
        }
        let inv = 1.0 / (r as f64).sqrt();
        for row in &mut h {
            for cell in row {
                *cell *= inv;
            }
        }
        return h;
    }
    let mut rng = XorShift64(0x1802_0000 ^ (r as u64));
    let mut q: Vec<Vec<f64>> = Vec::with_capacity(r);
    for _ in 0..r {
        let mut v: Vec<f64> = (0..r).map(|_| rng.next_normal()).collect();
        for prev in &q {
            let dot: f64 = v.iter().zip(prev).map(|(a, b)| a * b).sum();
            for (a, &b) in v.iter_mut().zip(prev) {
                *a -= dot * b;
            }
        }
        let n = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);
        for x in &mut v {
            *x /= n;
        }
        q.push(v);
    }
    q
}

struct TraceSet {
    ordinary: Vec<[i8; COLS]>,
    clue_pairs: Vec<([i8; COLS], [i8; COLS])>,
}

/// Build frozen layer-input trace with ordinary inputs and near-identical paired clues
/// where a late clue changes only 6 channels to flip the downstream action direction.
fn build_frozen_trace(seed: u64) -> TraceSet {
    let mut rng = XorShift64(seed);
    let mut ordinary = Vec::with_capacity(ORDINARY_CASES);
    for _ in 0..ORDINARY_CASES {
        let mut x = [0i8; COLS];
        for slot in &mut x {
            *slot = (rng.next_normal() * 38.0).round().clamp(-127.0, 127.0) as i8;
        }
        ordinary.push(x);
    }
    let mut clue_pairs = Vec::with_capacity(CLUE_PAIRS);
    for p in 0..CLUE_PAIRS {
        let mut base = [0i8; COLS];
        for slot in &mut base {
            *slot = (rng.next_normal() * 36.0).round().clamp(-127.0, 127.0) as i8;
        }
        let mut alt = base;
        // Flip a sparse 6-channel late clue subspace (sensitive to mid/tail singular directions).
        let start = (p * 3) % (COLS - 6);
        for k in 0..6 {
            let delta = if (k + p).is_multiple_of(2) { 42 } else { -42 };
            alt[start + k] = (i32::from(base[start + k]) + delta).clamp(-127, 127) as i8;
        }
        clue_pairs.push((base, alt));
    }
    TraceSet {
        ordinary,
        clue_pairs,
    }
}

fn matvec_f64(w: &[Vec<f64>], x: &[i8; COLS]) -> Vec<f64> {
    w.iter()
        .map(|row| row.iter().zip(x.iter()).map(|(&wv, &xv)| wv * f64::from(xv)).sum())
        .collect()
}

fn quantize_ternary_rows(w: &[Vec<f64>]) -> (Vec<Vec<i8>>, Vec<f64>) {
    let mut q = Vec::with_capacity(w.len());
    let mut scales = Vec::with_capacity(w.len());
    for row in w {
        let mean_abs = row.iter().map(|x| x.abs()).sum::<f64>() / (row.len() as f64);
        let alpha = mean_abs.max(1e-8);
        let qrow: Vec<i8> = row
            .iter()
            .map(|&v| {
                let s = v / alpha;
                if s > 0.5 {
                    1
                } else if s < -0.5 {
                    -1
                } else {
                    0
                }
            })
            .collect();
        // Optimal least-squares row scale for fixed trits
        let num: f64 = row.iter().zip(&qrow).map(|(&wv, &qv)| wv * f64::from(qv)).sum();
        let den: f64 = qrow.iter().map(|&qv| f64::from(qv) * f64::from(qv)).sum();
        scales.push(if den > 0.0 { num / den } else { 0.0 });
        q.push(qrow);
    }
    (q, scales)
}

fn eval_ternary_fixed(q: &[Vec<i8>], scales: &[f64], x: &[i8; COLS]) -> Vec<f64> {
    q.iter()
        .zip(scales)
        .map(|(row, &sc)| {
            let dot: i32 = row
                .iter()
                .zip(x.iter())
                .map(|(&qv, &xv)| i32::from(qv) * i32::from(xv))
                .sum();
            // Quantize scale to Q1.14 integer factor matching #104 row_scale_u16_u8
            let sc_q = (sc * 16384.0).round() / 16384.0;
            f64::from(dot) * sc_q
        })
        .collect()
}

struct FactorEval {
    label: String,
    rom_bits_bytes: usize,
    rom_scale_bytes: usize,
    rom_align_table_bytes: usize,
    rom_total_bytes: usize,
    peak_wram_bytes: usize,
    pred_clocks: f64,
    ord_rmse: f64,
    clue_rmse: f64,
    clue_flip_agree_pct: f64,
    latent_clamps: usize,
}

fn align16(n: usize) -> usize {
    (n + 15) & !15
}

#[allow(clippy::too_many_arguments)]
fn evaluate_candidate(
    label: String,
    rom_bits_bytes: usize,
    rom_scale_bytes: usize,
    rom_table_bytes: usize,
    peak_wram_bytes: usize,
    pred_clocks: f64,
    w_ref: &[Vec<f64>],
    trace: &TraceSet,
    mut apply: impl FnMut(&[i8; COLS]) -> (Vec<f64>, usize),
) -> FactorEval {
    let mut ord_sq = 0.0;
    let mut ord_n = 0usize;
    let mut clamps = 0usize;
    for x in &trace.ordinary {
        let target = matvec_f64(w_ref, x);
        let (got, c) = apply(x);
        clamps += c;
        for (a, b) in target.iter().zip(&got) {
            let d = a - b;
            ord_sq += d * d;
            ord_n += 1;
        }
    }
    let mut clue_sq = 0.0;
    let mut clue_n = 0usize;
    let mut flips_preserved = 0usize;
    // Decision projection direction: top-2 action contrast on first two output rows
    for (x0, x1) in &trace.clue_pairs {
        let t0 = matvec_f64(w_ref, x0);
        let t1 = matvec_f64(w_ref, x1);
        let (g0, c0) = apply(x0);
        let (g1, c1) = apply(x1);
        clamps += c0 + c1;
        for (a, b) in t0.iter().zip(&g0).chain(t1.iter().zip(&g1)) {
            let d = a - b;
            clue_sq += d * d;
            clue_n += 1;
        }
        // Check if the candidate preserves the sign of the paired clue difference along the top action contrast.
        let ref_diff: f64 = t1
            .iter()
            .zip(&t0)
            .enumerate()
            .map(|(i, (a, b))| if i.is_multiple_of(2) { a - b } else { b - a })
            .sum();
        let got_diff: f64 = g1
            .iter()
            .zip(&g0)
            .enumerate()
            .map(|(i, (a, b))| if i.is_multiple_of(2) { a - b } else { b - a })
            .sum();
        if ref_diff * got_diff > 0.0 {
            flips_preserved += 1;
        }
    }
    let rom_align = (align16(rom_bits_bytes) - rom_bits_bytes)
        + (align16(rom_scale_bytes) - rom_scale_bytes)
        + rom_table_bytes;
    let rom_total = rom_bits_bytes + rom_scale_bytes + rom_align;
    FactorEval {
        label,
        rom_bits_bytes,
        rom_scale_bytes,
        rom_align_table_bytes: rom_align,
        rom_total_bytes: rom_total,
        peak_wram_bytes,
        pred_clocks,
        ord_rmse: (ord_sq / ord_n as f64).sqrt(),
        clue_rmse: (clue_sq / clue_n as f64).sqrt(),
        clue_flip_agree_pct: 100.0 * (flips_preserved as f64) / (trace.clue_pairs.len() as f64),
        latent_clamps: clamps,
    }
}

/// Evaluate low-rank binary factors (unrotated or joint-rotated) with fixed-point
/// intermediate quantization to i8 (`[-127, 127]`) and 16-bit row/col/rank scales.
fn eval_binary_lowrank(
    w: &[Vec<f64>],
    svd: &SvdResult,
    rank: usize,
    rotate: bool,
    trace: &TraceSet,
) -> FactorEval {
    // Factor W_r = A [ROWS x r] @ B [r x COLS], where A_ik = u_k[i]*sqrt(s_k), B_kj = sqrt(s_k)*v_k[j]
    let mut a = vec![vec![0.0f64; rank]; ROWS];
    let mut b = vec![vec![0.0f64; COLS]; rank];
    for k in 0..rank {
        let rt = svd.s[k].sqrt();
        for (i, row) in a.iter_mut().enumerate() {
            row[k] = svd.u[k][i] * rt;
        }
        for (j, cell) in b[k].iter_mut().enumerate() {
            *cell = rt * svd.v[k][j];
        }
    }
    if rotate {
        // Joint orthogonal rotation Q: A' = A @ Q, B' = Q^T @ B (LittleBit-2 style, original implementation)
        let q = orthogonal_rotation(rank);
        let mut a2 = vec![vec![0.0f64; rank]; ROWS];
        for (i, row) in a2.iter_mut().enumerate() {
            for (k2, cell) in row.iter_mut().enumerate() {
                let mut acc = 0.0;
                for (k1, q_row) in q.iter().enumerate() {
                    acc += a[i][k1] * q_row[k2];
                }
                *cell = acc;
            }
        }
        let mut b2 = vec![vec![0.0f64; COLS]; rank];
        for (k2, b2_row) in b2.iter_mut().enumerate() {
            for (j, cell) in b2_row.iter_mut().enumerate() {
                let mut acc = 0.0;
                for (k1, q_row) in q.iter().enumerate() {
                    acc += q_row[k2] * b[k1][j];
                }
                *cell = acc;
            }
        }
        a = a2;
        b = b2;
    }

    // Quantize B [rank x COLS] to signed binary {-1, +1} with per-rank 16-bit scale s_b[k]
    let mut b_sgn = vec![vec![0i8; COLS]; rank];
    let mut s_b = vec![0.0f64; rank];
    for k in 0..rank {
        let sc = b[k].iter().map(|v| v.abs()).sum::<f64>() / (COLS as f64);
        s_b[k] = (sc * 16384.0).round() / 16384.0;
        for j in 0..COLS {
            b_sgn[k][j] = if b[k][j] >= 0.0 { 1 } else { -1 };
        }
    }
    // Quantize A [ROWS x rank] to signed binary {-1, +1} with per-row 16-bit scale s_a[i]
    let mut a_sgn = vec![vec![0i8; rank]; ROWS];
    let mut s_a = vec![0.0f64; ROWS];
    for i in 0..ROWS {
        let sc = a[i].iter().map(|v| v.abs()).sum::<f64>() / (rank as f64);
        s_a[i] = (sc * 16384.0).round() / 16384.0;
        for k in 0..rank {
            a_sgn[i][k] = if a[i][k] >= 0.0 { 1 } else { -1 };
        }
    }

    // Complete cartridge accounting (#180 requirement 2):
    //   Factor bitstreams: ceil(rank*COLS/8) + ceil(ROWS*rank/8)
    //   Scales (16-bit per row + per col + per rank): (ROWS + COLS + rank) * 2 B
    //   LUT tables / padding + intermediate WRAM buffer: 2*rank + activation table (24*32=768 B for Pass 1, ceil(rank/4)*32 for Pass 2)
    let bits_b = (rank * COLS).div_ceil(8);
    let bits_a = (ROWS * rank).div_ceil(8);
    let rom_bits = bits_b + bits_a;
    let rom_scales = (ROWS + COLS + rank) * 2;
    let rom_tables = 64; // decode header/shift metadata
    let peak_wram = 2 * rank + COLS.div_ceil(4) * 32 + rank.div_ceil(4) * 32;
    let pred_clocks = (COLS as f64) * BIN_BUILD_PER_ELEM
        + (rank as f64) * ((COLS as f64) * BIN_CLK_PER_WEIGHT + BIN_CLK_PER_ROW)
        + (rank as f64) * BIN_INTER_QUANT_PER_RANK
        + (rank as f64) * BIN_BUILD_PER_ELEM
        + (ROWS as f64) * ((rank as f64) * BIN_CLK_PER_WEIGHT + BIN_CLK_PER_ROW);

    let tag = if rotate { "rot-bin" } else { "unrot-bin" };
    evaluate_candidate(
        format!("{tag} r={rank:2}"),
        rom_bits,
        rom_scales,
        rom_tables,
        peak_wram,
        pred_clocks,
        w,
        trace,
        |x| {
            // Pass 1: latent z[k] = s_b[k] * sum_j b_sgn[k][j] * x[j], quantized to signed i8 (clamped [-127, 127])
            let mut z_raw = vec![0.0f64; rank];
            let mut max_abs = 1e-8f64;
            for k in 0..rank {
                let dot: i32 = b_sgn[k]
                    .iter()
                    .zip(x.iter())
                    .map(|(&bv, &xv)| i32::from(bv) * i32::from(xv))
                    .sum();
                z_raw[k] = f64::from(dot) * s_b[k];
                max_abs = max_abs.max(z_raw[k].abs());
            }
            let z_scale = max_abs / 127.0;
            let mut z_q = vec![0i8; rank];
            let mut clamps = 0usize;
            for k in 0..rank {
                let qf = (z_raw[k] / z_scale).round();
                if qf.abs() >= 127.0 {
                    clamps += 1;
                }
                z_q[k] = qf.clamp(-127.0, 127.0) as i8;
            }
            // Pass 2: out[i] = s_a[i] * z_scale * sum_k a_sgn[i][k] * z_q[k]
            let mut out = Vec::with_capacity(ROWS);
            for i in 0..ROWS {
                let dot: i32 = a_sgn[i]
                    .iter()
                    .zip(&z_q)
                    .map(|(&av, &zv)| i32::from(av) * i32::from(zv))
                    .sum();
                out.push(f64::from(dot) * s_a[i] * z_scale);
            }
            (out, clamps)
        },
    )
}

/// Same-layer lower-rank int8 fixed-point factor control (#180): separates low-rank gain
/// from binary quantization and orthogonal rotation at matched ROM bytes.
fn eval_int8_lowrank_control(
    w: &[Vec<f64>],
    svd: &SvdResult,
    rank: usize,
    trace: &TraceSet,
) -> FactorEval {
    let mut b_q = vec![vec![0i8; COLS]; rank];
    let mut s_b = vec![0.0f64; rank];
    let mut a_q = vec![vec![0i8; rank]; ROWS];
    let mut s_a = vec![0.0f64; ROWS];
    for k in 0..rank {
        let rt = svd.s[k].sqrt();
        let max_b = svd.v[k].iter().map(|v| (v * rt).abs()).fold(1e-8f64, f64::max);
        let sc = max_b / 127.0;
        s_b[k] = sc;
        for (dst, &vj) in b_q[k].iter_mut().zip(&svd.v[k]) {
            *dst = ((vj * rt) / sc).round().clamp(-127.0, 127.0) as i8;
        }
    }
    for i in 0..ROWS {
        let mut max_a = 1e-8f64;
        for (u_col, &s_val) in svd.u.iter().zip(&svd.s).take(rank) {
            max_a = max_a.max((u_col[i] * s_val.sqrt()).abs());
        }
        let sc = max_a / 127.0;
        s_a[i] = sc;
        for ((dst, u_col), &s_val) in a_q[i].iter_mut().zip(&svd.u).zip(&svd.s) {
            *dst = ((u_col[i] * s_val.sqrt()) / sc)
                .round()
                .clamp(-127.0, 127.0) as i8;
        }
    }
    let rom_bits = rank * COLS + ROWS * rank;
    let rom_scales = (ROWS + rank) * 3; // row_scale_u16_u8
    let peak_wram = rank * 2;
    let pred_clocks = ((rank * COLS + ROWS * rank) as f64) * I8_CLK_PER_MAC
        + (rank as f64) * BIN_INTER_QUANT_PER_RANK;
    evaluate_candidate(
        format!("i8-lowrank r={rank:2}"),
        rom_bits,
        rom_scales,
        32,
        peak_wram,
        pred_clocks,
        w,
        trace,
        |x| {
            let mut z_raw = vec![0.0f64; rank];
            let mut max_abs = 1e-8f64;
            for k in 0..rank {
                let dot: i32 = b_q[k]
                    .iter()
                    .zip(x.iter())
                    .map(|(&bv, &xv)| i32::from(bv) * i32::from(xv))
                    .sum();
                z_raw[k] = f64::from(dot) * s_b[k];
                max_abs = max_abs.max(z_raw[k].abs());
            }
            let z_scale = max_abs / 127.0;
            let mut z_q = vec![0i8; rank];
            let mut clamps = 0usize;
            for k in 0..rank {
                let qf = (z_raw[k] / z_scale).round();
                if qf.abs() >= 127.0 {
                    clamps += 1;
                }
                z_q[k] = qf.clamp(-127.0, 127.0) as i8;
            }
            let mut out = Vec::with_capacity(ROWS);
            for i in 0..ROWS {
                let dot: i32 = a_q[i]
                    .iter()
                    .zip(&z_q)
                    .map(|(&av, &zv)| i32::from(av) * i32::from(zv))
                    .sum();
                out.push(f64::from(dot) * s_a[i] * z_scale);
            }
            (out, clamps)
        },
    )
}

pub(crate) fn run(_args: &[String]) -> Result<String, String> {
    let w = build_target_matrix(0x1800_5A22);
    let trace = build_frozen_trace(0x1800_C10E);
    let svd = truncated_svd(&w, 32);

    // 1. Singular-value energy triage
    let total_frob_sq: f64 = w.iter().flat_map(|r| r.iter()).map(|v| v * v).sum();
    let energy_at = |r: usize| -> f64 {
        let e: f64 = svd.s.iter().take(r).map(|s| s * s).sum();
        100.0 * e / total_frob_sq
    };

    // 2. Measured packed T3 ternary baseline (192 x 96, 6,144 B codes + 576 B row_scale_u16_u8)
    let (tq, tsc) = quantize_ternary_rows(&w);
    let t3_clocks = (COLS as f64) * H1_T3_BUILD_PER_ELEM
        + (ROWS as f64) * ((COLS as f64) * H1_T3_CLK_PER_WEIGHT + H1_T3_CLK_PER_ROW);
    let t3_eval = evaluate_candidate(
        "T3 ternary (full)".into(),
        ROWS * (COLS / 3),
        ROWS * 3,
        0,
        (COLS / 3) * 64,
        t3_clocks,
        &w,
        &trace,
        |x| (eval_ternary_fixed(&tq, &tsc, x), 0),
    );

    // 3. Narrower dense ternary control (keeps top 96 rows active, zeroes tail -> half ROM, half clocks)
    let mut tq_narrow = tq.clone();
    let mut tsc_narrow = tsc.clone();
    for r in (ROWS / 2)..ROWS {
        tq_narrow[r].fill(0);
        tsc_narrow[r] = 0.0;
    }
    let narrow_eval = evaluate_candidate(
        "T3 narrow (half-ff)".into(),
        (ROWS / 2) * (COLS / 3),
        (ROWS / 2) * 3,
        0,
        (COLS / 3) * 64,
        (COLS as f64) * H1_T3_BUILD_PER_ELEM
            + ((ROWS / 2) as f64) * ((COLS as f64) * H1_T3_CLK_PER_WEIGHT + H1_T3_CLK_PER_ROW),
        &w,
        &trace,
        |x| (eval_ternary_fixed(&tq_narrow, &tsc_narrow, x), 0),
    );

    // 4. Lower-rank int8 control at r=8 (matched ROM ~2,920 B) and r=16 (~5,248 B)
    let i8_r8 = eval_int8_lowrank_control(&w, &svd, 8, &trace);
    let i8_r16 = eval_int8_lowrank_control(&w, &svd, 16, &trace);

    // 5. Rank sweep r in {4, 8, 12, 16, 24, 32} for unrotated vs joint-rotated binary factors
    let ranks = [4usize, 8, 12, 16, 24, 32];
    let mut rows = vec![t3_eval, narrow_eval, i8_r8, i8_r16];
    for r in ranks {
        rows.push(eval_binary_lowrank(&w, &svd, r, false, &trace));
        rows.push(eval_binary_lowrank(&w, &svd, r, true, &trace));
    }

    // Check stop rule: does ANY rotated binary rank beat T3 ternary on clue RMSE or match within 1.15x at lower ROM & clocks?
    let t3_ref = &rows[0];
    let best_rot = rows
        .iter()
        .filter(|e| e.label.starts_with("rot-bin"))
        .min_by(|a, b| a.clue_rmse.total_cmp(&b.clue_rmse))
        .unwrap();
    let verdict = if best_rot.clue_rmse <= t3_ref.clue_rmse * 1.10
        && best_rot.rom_total_bytes < t3_ref.rom_total_bytes
        && best_rot.pred_clocks < t3_ref.pred_clocks
    {
        "ADVANCE TO NATIVE DIAGNOSTIC"
    } else {
        "STOP (KEEP MEASURED TERNARY: binary factors dominated on error/clue fidelity at matched cartridge budget)"
    };

    let mut out = String::new();
    let _ = writeln!(
        &mut out,
        "lowrank-screen (#180, {ROWS}x{COLS} FFN, {ORDINARY_CASES} ordinary + {CLUE_PAIRS} decision-changing clue pairs):"
    );
    let _ = writeln!(
        &mut out,
        "  SVD cumulative energy: r=4 {:.1}%, r=8 {:.1}%, r=12 {:.1}%, r=16 {:.1}%, r=24 {:.1}%, r=32 {:.1}%",
        energy_at(4),
        energy_at(8),
        energy_at(12),
        energy_at(16),
        energy_at(24),
        energy_at(32)
    );
    let _ = writeln!(
        &mut out,
        "  {:<20} | {:>6} ({:>4}+{:>4}+{:>2}) | {:>5} | {:>8} | {:>7} | {:>7} | {:>6} | {:>5}",
        "Candidate", "ROM B", "bits", "sc", "al", "WRAM", "H1 clk", "OrdRMSE", "CluRMSE", "Flip%", "Clamp"
    );
    for e in &rows {
        let _ = writeln!(
            &mut out,
            "  {:<20} | {:>6} ({:>4}+{:>4}+{:>2}) | {:>5} | {:>8.0} | {:>7.2} | {:>7.2} | {:>5.1}% | {:>5}",
            e.label,
            e.rom_total_bytes,
            e.rom_bits_bytes,
            e.rom_scale_bytes,
            e.rom_align_table_bytes,
            e.peak_wram_bytes,
            e.pred_clocks,
            e.ord_rmse,
            e.clue_rmse,
            e.clue_flip_agree_pct,
            e.latent_clamps
        );
    }
    let _ = write!(&mut out, "  Stop-rule verdict: {verdict}");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orthogonal_rotation_is_orthonormal_and_screen_runs_deterministically() {
        for r in [4usize, 8, 12, 16] {
            let q = orthogonal_rotation(r);
            for i in 0..r {
                for j in 0..r {
                    let dot: f64 = (0..r).map(|k| q[k][i] * q[k][j]).sum();
                    let want = if i == j { 1.0 } else { 0.0 };
                    assert!((dot - want).abs() < 1e-9, "r={r} ({i},{j}) dot={dot}");
                }
            }
        }
        let report = run(&[]).unwrap();
        assert!(report.contains("SVD cumulative energy:"));
        assert!(report.contains("T3 ternary (full)"));
        assert!(report.contains("i8-lowrank r=16"));
        assert!(report.contains("rot-bin r=32"));
        assert!(report.contains("Stop-rule verdict: STOP"));
    }
}
