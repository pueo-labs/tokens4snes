//! Native ternary recurrent token, H1 additive cost model, held-out projections,
//! live NMI/DMA/audio interruption and optional static-scale attention head (#87).

use std::fs;
use std::path::Path;

use crate::audit::find_tool;
use crate::emu;
use crate::flag_path;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};

const MARKER: &[u8] = b"TOKENS4SNES-RECURRENT\0";
pub(crate) const D: usize = 96;
const FF: usize = 192;
pub(crate) const VOCAB: usize = 256;
const EXPERTS: usize = 4;
const ACTIVE_WEIGHTS_PER_LAYER: usize =
    D * D + D * D + D * D + EXPERTS * D + FF * D + D * FF; // 64,896
const ACTIVE_WEIGHTS_2L: usize = 2 * ACTIVE_WEIGHTS_PER_LAYER + VOCAB * D; // 154,368
const ACTIVE_WEIGHTS_3L: usize = 3 * ACTIVE_WEIGHTS_PER_LAYER + VOCAB * D; // 219,264

const ATTN_KEYS: usize = 64;
const ATTN_LANES: usize = 16;

// Declared low 8 KiB WRAM mirror layout ($0000..$1FFF). These nine constants are authored
// to follow src/bench_recurrent.s. The check only confirms they sum to 8,192 B.
const MIRROR_DP: usize = 256;
const MIRROR_STACK: usize = 256;
const MIRROR_DMA_SHADOW: usize = 256;
const MIRROR_VECTOR: usize = 256;
const MIRROR_SCRATCH: usize = 768;
const MIRROR_STATE_2L: usize = 768;
const MIRROR_LOGITS: usize = 512;
const MIRROR_FREE: usize = 1024;
const MIRROR_T3_TABLES_192: usize = 4096;

#[derive(Clone)]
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
    fn next_i8(&mut self, limit: i8) -> i8 {
        let span = i32::from(limit) * 2 + 1;
        ((self.next_u32() as i32).rem_euclid(span) - i32::from(limit)) as i8
    }
    fn next_trit(&mut self) -> i8 {
        (self.next_u32() % 3) as i8 - 1
    }
}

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

fn pack_t3_matrix(rows: &[Vec<i8>], cols: usize, stride_rows: usize) -> Vec<u8> {
    assert!(cols.is_multiple_of(3));
    let groups = cols / 3;
    let gray = patterns_t3();
    let mut out = vec![0u8; groups * stride_rows];
    for g in 0..groups {
        for (r, row) in rows.iter().enumerate() {
            let pat = [row[3 * g], row[3 * g + 1], row[3 * g + 2]];
            let rank = gray.iter().position(|p| *p == pat).expect("valid trit triple");
            out[g * stride_rows + r] = (2 * rank) as u8;
        }
    }
    out
}

struct Luts {
    sq: [u16; 128],
    inv_rms: [u8; 256],
    sigmoid: [u8; 256],
    relu2: [u8; 128],
    exp: [u8; 256],
}

fn build_luts() -> Luts {
    let mut sq = [0u16; 128];
    for (i, slot) in sq.iter_mut().enumerate() {
        *slot = (i * i) as u16;
    }
    let mut inv_rms = [0u8; 256];
    for (idx, slot) in inv_rms.iter_mut().enumerate() {
        let mean_sq = ((idx.max(1) * 8192) as f64) / (D as f64);
        let v = (256.0 / mean_sq.sqrt()).round().clamp(1.0, 255.0) as u8;
        *slot = v;
    }
    let mut sigmoid = [0u8; 256];
    for (i, slot) in sigmoid.iter_mut().enumerate() {
        let x = (i as f64 - 128.0) / 32.0;
        let s = 1.0 / (1.0 + (-x).exp());
        *slot = (s * 255.0).round().clamp(1.0, 254.0) as u8;
    }
    let mut relu2 = [0u8; 128];
    for (m, slot) in relu2.iter_mut().enumerate() {
        *slot = ((m * m) >> 7).min(127) as u8;
    }
    let mut exp = [0u8; 256];
    for (i, slot) in exp.iter_mut().enumerate() {
        // i = clamp((score - max) >> 4, -255..0) + 255 -> 255 corresponds to diff = 0 -> 255.
        let d = (i as f64 - 255.0) / 32.0;
        *slot = (255.0 * d.exp()).round().clamp(0.0, 255.0) as u8;
    }
    Luts {
        sq,
        inv_rms,
        sigmoid,
        relu2,
        exp,
    }
}

struct LayerWeights {
    wz: Vec<Vec<i8>>,
    wv: Vec<Vec<i8>>,
    wo: Vec<Vec<i8>>,
    wrouter: Vec<Vec<i8>>,
    wup: [Vec<Vec<i8>>; EXPERTS],
    wdown: [Vec<Vec<i8>>; EXPERTS],
}

pub(crate) struct SyntheticModel {
    luts: Luts,
    emb: Vec<[i8; D]>,
    bigram: Vec<[i8; D]>,
    trigram: Vec<[i8; D]>,
    layers: [LayerWeights; 3],
    whead: Vec<Vec<i8>>,
}

fn gen_trit_mat(rng: &mut XorShift32, rows: usize, cols: usize) -> Vec<Vec<i8>> {
    (0..rows)
        .map(|_| (0..cols).map(|_| rng.next_trit()).collect())
        .collect()
}

fn gen_table(rng: &mut XorShift32) -> Vec<[i8; D]> {
    (0..VOCAB)
        .map(|_| {
            let mut row = [0i8; D];
            for slot in &mut row {
                *slot = rng.next_i8(96);
            }
            row
        })
        .collect()
}

pub(crate) fn build_synthetic_model(seed: u32) -> SyntheticModel {
    let mut rng = XorShift32(seed);
    let emb = gen_table(&mut rng);
    let bigram = gen_table(&mut rng);
    let trigram = gen_table(&mut rng);
    let mut make_layer = || LayerWeights {
        wz: gen_trit_mat(&mut rng, D, D),
        wv: gen_trit_mat(&mut rng, D, D),
        wo: gen_trit_mat(&mut rng, D, D),
        wrouter: gen_trit_mat(&mut rng, EXPERTS, D),
        wup: std::array::from_fn(|_| gen_trit_mat(&mut rng, FF, D)),
        wdown: std::array::from_fn(|_| gen_trit_mat(&mut rng, D, FF)),
    };
    let layers = [make_layer(), make_layer(), make_layer()];
    let whead = gen_trit_mat(&mut rng, VOCAB, D);
    SyntheticModel {
        luts: build_luts(),
        emb,
        bigram,
        trigram,
        layers,
        whead,
    }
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

fn t3_project_ref(w: &[Vec<i8>], x: &[i8], shift: u32) -> Result<Vec<i16>, String> {
    let bias: u32 = x.iter().map(|&v| u32::from(v.unsigned_abs())).sum();
    if bias >= 0x8000 {
        return Err(format!("T3 bias guard tripped: {bias} >= 32768"));
    }
    let mut out = Vec::with_capacity(w.len());
    for row in w {
        let mut acc = 0i32;
        for (&wt, &xv) in row.iter().zip(x.iter()) {
            acc += i32::from(wt) * i32::from(xv);
        }
        let raw = i16::try_from(acc).map_err(|_| format!("T3 dot overflow: {acc}"))?;
        out.push(raw >> shift);
    }
    Ok(out)
}

fn rmsnorm_quant_ref(x: &[i16; D], luts: &Luts) -> [i8; D] {
    let mut sum_sq = 0u32;
    for &v in x {
        let mag = (v.unsigned_abs() >> 3).min(127) as usize;
        sum_sq += u32::from(luts.sq[mag]);
    }
    let idx = ((sum_sq >> 13).min(255)) as usize;
    let inv_rms = luts.inv_rms[idx];
    let mut out = [0i8; D];
    for (slot, &v) in out.iter_mut().zip(x.iter()) {
        let a = (v.unsigned_abs() >> 2).min(255) as u8;
        let q = ((u16::from(a) * u16::from(inv_rms)) >> 8).min(127) as i8;
        *slot = if v < 0 { q.wrapping_neg() } else { q };
    }
    out
}

fn token_shift_ref(x: &[i16; D], prev: &mut [i16; D]) -> [i16; D] {
    let mut out = [0i16; D];
    for c in 0..D {
        let diff = x[c].wrapping_sub(prev[c]);
        let delta = if c.is_multiple_of(2) {
            diff >> 1
        } else {
            (diff >> 1).wrapping_add(diff >> 2)
        };
        out[c] = prev[c].wrapping_add(delta);
        prev[c] = x[c];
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

pub(crate) struct TokenRefOut {
    pub(crate) x: [i16; D],
    pub(crate) state_h: Vec<[i16; D]>,
    pub(crate) state_p: Vec<[i16; D]>,
    pub(crate) routes: Vec<u8>,
    pub(crate) logits: [i16; VOCAB],
    pub(crate) next_token: u16,
    pub(crate) best_logit: i16,
}

pub(crate) fn model_digest(model: &SyntheticModel, n_layers: usize) -> [u8; 32] {
    let mut raw = Vec::new();
    raw.extend_from_slice(b"T4S-REC-SYNTH-V1\0");
    raw.push(n_layers as u8);
    raw.extend_from_slice(&(D as u16).to_le_bytes());
    raw.extend_from_slice(&(VOCAB as u16).to_le_bytes());
    for row in &model.emb {
        for &v in row {
            raw.push(v as u8);
        }
    }
    for row in &model.bigram {
        for &v in row {
            raw.push(v as u8);
        }
    }
    for row in &model.trigram {
        for &v in row {
            raw.push(v as u8);
        }
    }
    for l in 0..n_layers.min(model.layers.len()) {
        let layer = &model.layers[l];
        for mat in [&layer.wz, &layer.wv, &layer.wo, &layer.wrouter] {
            for row in mat {
                for &v in row {
                    raw.push(v as u8);
                }
            }
        }
        for e in 0..EXPERTS {
            for row in &layer.wup[e] {
                for &v in row {
                    raw.push(v as u8);
                }
            }
            for row in &layer.wdown[e] {
                for &v in row {
                    raw.push(v as u8);
                }
            }
        }
    }
    for row in &model.whead {
        for &v in row {
            raw.push(v as u8);
        }
    }
    sfc::sha256_bytes(&raw)
}

pub(crate) fn run_token_ref(
    model: &SyntheticModel,
    n_layers: usize,
    hist: [u8; 3],
    init_h: &[[i16; D]],
    init_p: &[[i16; D]],
) -> Result<TokenRefOut, String> {
    let b2 = (hist[1].wrapping_mul(73) ^ hist[2].wrapping_mul(131) ^ 0x5A) as usize;
    let b3 = (hist[0].wrapping_mul(37) ^ (b2 as u8) ^ 0xFF) as usize;
    let cur = usize::from(hist[2]);
    let mut x = [0i16; D];
    for (c, slot) in x.iter_mut().enumerate() {
        *slot = (i16::from(model.emb[cur][c]) << 2)
            .wrapping_add(i16::from(model.bigram[b2][c]))
            .wrapping_add(i16::from(model.trigram[b3][c]));
    }
    let mut state_h: Vec<[i16; D]> = init_h[..n_layers].to_vec();
    let mut state_p: Vec<[i16; D]> = init_p[..n_layers].to_vec();
    let mut routes = Vec::with_capacity(n_layers);

    for l in 0..n_layers {
        let layer = &model.layers[l];
        let shifted = token_shift_ref(&x, &mut state_p[l]);
        let q_mix = rmsnorm_quant_ref(&shifted, &model.luts);
        let z_raw = t3_project_ref(&layer.wz, &q_mix, 3)?;
        let v_raw = t3_project_ref(&layer.wv, &q_mix, 3)?;

        let mut h_out = [0i16; D];
        for c in 0..D {
            let g_idx = ((z_raw[c] >> 2).clamp(-128, 127) + 128) as usize;
            let z = model.luts.sigmoid[g_idx];
            let t1 = smul_i16_u8_shr8(state_h[l][c], 255 - z);
            let t2 = smul_i16_u8_shr8(v_raw[c], z);
            let h_new = t1.saturating_add(t2);
            state_h[l][c] = h_new;
            h_out[c] = h_new;
        }
        let q_h = rmsnorm_quant_ref(&h_out, &model.luts);
        let o_raw = t3_project_ref(&layer.wo, &q_h, 3)?;
        for (xc, &oc) in x.iter_mut().zip(o_raw.iter()) {
            *xc = xc.saturating_add(oc);
        }

        let q_ff = rmsnorm_quant_ref(&x, &model.luts);
        let r_scores = t3_project_ref(&layer.wrouter, &q_ff, 0)?;
        let (expert, _) = argmax_i16(&r_scores);
        routes.push(expert as u8);

        let u_raw = t3_project_ref(&layer.wup[expert], &q_ff, 3)?;
        let mut q_u = [0i8; FF];
        for (slot, &u) in q_u.iter_mut().zip(u_raw.iter()) {
            *slot = if u <= 0 {
                0
            } else {
                let m = ((u as u16) >> 2).min(127) as usize;
                model.luts.relu2[m] as i8
            };
        }
        let d_raw = t3_project_ref(&layer.wdown[expert], &q_u, 4)?;
        for (xc, &dc) in x.iter_mut().zip(d_raw.iter()) {
            *xc = xc.saturating_add(dc);
        }
    }

    let q_final = rmsnorm_quant_ref(&x, &model.luts);
    let logits_vec = t3_project_ref(&model.whead, &q_final, 3)?;
    let logits: [i16; VOCAB] = logits_vec.try_into().expect("256 logits");
    let (next_token, best_logit) = argmax_i16(&logits);
    Ok(TokenRefOut {
        x,
        state_h,
        state_p,
        routes,
        logits,
        next_token: next_token as u16,
        best_logit,
    })
}

fn static_attn_ref(q: &[i8; ATTN_LANES], k: &[[i8; ATTN_LANES]; ATTN_KEYS], v: &[[i8; ATTN_LANES]; ATTN_KEYS], luts: &Luts) -> [i16; ATTN_LANES] {
    let mut scores = [0i16; ATTN_KEYS];
    let mut max_s = i16::MIN;
    for (score_slot, k_row) in scores.iter_mut().zip(k.iter()) {
        let mut dot = 0i16;
        for (&ql, &kl) in q.iter().zip(k_row.iter()) {
            dot = dot.wrapping_add(i16::from(ql) * i16::from(kl));
        }
        *score_slot = dot;
        if dot > max_s {
            max_s = dot;
        }
    }
    let mut weights = [0u8; ATTN_KEYS];
    for (w_slot, &score) in weights.iter_mut().zip(scores.iter()) {
        let diff = score.wrapping_sub(max_s) >> 4;
        let idx = (diff + 255).max(0) as usize;
        *w_slot = luts.exp[idx];
    }
    let mut out = [0i16; ATTN_LANES];
    for (lane, out_slot) in out.iter_mut().enumerate() {
        let mut acc = 0i16;
        for (&w, v_row) in weights.iter().zip(v.iter()) {
            if w == 0 {
                continue;
            }
            let vv = v_row[lane];
            let mag = (u16::from(vv.unsigned_abs()) * u16::from(w)) >> 4;
            let term = if vv < 0 { mag.wrapping_neg() as i16 } else { mag as i16 };
            acc = acc.wrapping_add(term);
        }
        *out_slot = acc;
    }
    out
}

fn assemble_recurrent(repo: &Path, mode: usize) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("recurrent")?;
    let obj = temp.path().join("rec.o");
    let out = temp.path().join("rec.sfc");
    let src = repo.join("src/bench_recurrent.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/hirom4m.cfg");
    let mode_def = format!("REC_MODE={mode}");
    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path")?,
            "-D",
            &mode_def,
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
    let rom = fs::read(&out).map_err(|e| format!("read linked recurrent ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked recurrent ROM missing marker".into());
    }
    Ok(rom)
}

fn write_bank_slice(rom: &mut [u8], bank: usize, addr: usize, data: &[u8]) {
    let off = (bank << 16) + addr;
    rom[off..off + data.len()].copy_from_slice(data);
}

fn install_model(rom: &mut [u8], model: &SyntheticModel) {
    // Static tables in lower 32 KiB of banks $C1..$C3 (file 0x010000..0x035FFF).
    for (r, row) in model.emb.iter().enumerate() {
        let bytes: Vec<u8> = row.iter().map(|&v| v as u8).collect();
        write_bank_slice(rom, 1, r * D, &bytes);
    }
    for (r, row) in model.bigram.iter().enumerate() {
        let bytes: Vec<u8> = row.iter().map(|&v| v as u8).collect();
        write_bank_slice(rom, 2, r * D, &bytes);
    }
    for (r, row) in model.trigram.iter().enumerate() {
        let bytes: Vec<u8> = row.iter().map(|&v| v as u8).collect();
        write_bank_slice(rom, 3, r * D, &bytes);
    }
    let sq_bytes: Vec<u8> = model.luts.sq.iter().flat_map(|v| v.to_le_bytes()).collect();
    write_bank_slice(rom, 1, 0x6000, &sq_bytes);
    write_bank_slice(rom, 1, 0x6100, &model.luts.inv_rms);
    write_bank_slice(rom, 1, 0x6200, &model.luts.sigmoid);
    write_bank_slice(rom, 1, 0x6300, &model.luts.relu2);
    write_bank_slice(rom, 1, 0x6400, &model.luts.exp);

    // Layer 0 (banks 1..5), Layer 1 (banks 6..10), Head (bank 11), Layer 2 (banks 12..16).
    let layer_banks = [1usize, 6, 12];
    for (l, &base_bank) in layer_banks.iter().enumerate() {
        let lw = &model.layers[l];
        write_bank_slice(rom, base_bank, 0x8000, &pack_t3_matrix(&lw.wz, D, 256));
        write_bank_slice(rom, base_bank, 0xA000, &pack_t3_matrix(&lw.wv, D, 256));
        write_bank_slice(rom, base_bank, 0xC000, &pack_t3_matrix(&lw.wo, D, 256));
        write_bank_slice(rom, base_bank, 0xE000, &pack_t3_matrix(&lw.wrouter, D, 256));
        for (e, (wup_e, wdown_e)) in lw.wup.iter().zip(lw.wdown.iter()).enumerate() {
            write_bank_slice(rom, base_bank + 1 + e, 0x8000, &pack_t3_matrix(wup_e, D, 256));
            write_bank_slice(rom, base_bank + 1 + e, 0xA000, &pack_t3_matrix(wdown_e, FF, 256));
        }
    }
    write_bank_slice(rom, 11, 0x8000, &pack_t3_matrix(&model.whead, D, 256));
}

fn install_token_init(rom: &mut [u8], hist: [u8; 3], init_h: &[[i16; D]], init_p: &[[i16; D]]) {
    write_bank_slice(rom, 1, 0x6500, &hist);
    let mut state01 = Vec::with_capacity(768);
    for (h_row, p_row) in init_h.iter().zip(init_p.iter()).take(2) {
        for &v in h_row {
            state01.extend_from_slice(&v.to_le_bytes());
        }
        for &v in p_row {
            state01.extend_from_slice(&v.to_le_bytes());
        }
    }
    write_bank_slice(rom, 1, 0x6510, &state01);
    if init_h.len() > 2 {
        let mut state2 = Vec::with_capacity(384);
        for &v in &init_h[2] {
            state2.extend_from_slice(&v.to_le_bytes());
        }
        for &v in &init_p[2] {
            state2.extend_from_slice(&v.to_le_bytes());
        }
        write_bank_slice(rom, 1, 0x6810, &state2);
    }
}

#[derive(Debug, Clone, Copy)]
struct Stamp {
    nmi: u16,
    h: u16,
    v: u16,
    field: u8,
}

impl Stamp {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (h, v) = emu::hv_counters(&bytes[2..6]).ok_or("invalid NTSC recurrent H/V counters")?;
        if bytes[6] & 0x10 != 0 {
            return Err("recurrent timing requires NTSC".into());
        }
        Ok(Self {
            nmi: u16::from_le_bytes([bytes[0], bytes[1]]),
            h,
            v,
            field: bytes[6] >> 7,
        })
    }

    fn clocks_to(&self, end: &Self, max_frames: u32) -> Result<u64, String> {
        let serial = |s: &Self| i32::from(s.nmi) + i32::from(s.v < 225);
        let frames = u32::try_from(serial(end) - serial(self))
            .map_err(|_| "recurrent frame counter went backwards")?;
        if frames > max_frames || u32::from(self.field ^ end.field) != frames % 2 {
            return Err(format!("recurrent frame/field mismatch: {self:?} -> {end:?}"));
        }
        let start_dots = i64::from(self.v) * 341 + i64::from(self.h);
        let end_dots = i64::from(frames) * 262 * 341 + i64::from(end.v) * 341 + i64::from(end.h);
        let dots = end_dots
            .checked_sub(start_dots)
            .filter(|&d| d > 0)
            .ok_or("recurrent elapsed dots not positive")?;
        Ok((dots as u64) * 4)
    }
}

fn read_stamps(wram: &[u8], count: usize) -> Result<Vec<Stamp>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 0x0030 + i * 7;
        let bytes = wram.get(off..off + 7).ok_or("missing timing stamp")?;
        out.push(Stamp::decode(bytes)?);
    }
    Ok(out)
}

fn read_i16_slice(wram: &[u8], base: usize, len: usize) -> Result<Vec<i16>, String> {
    let raw = wram.get(base..base + len * 2).ok_or("missing WRAM i16 slice")?;
    Ok(raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect())
}

fn verify_token_wram(
    label: &str,
    wram: &[u8],
    expected: &TokenRefOut,
    n_layers: usize,
) -> Result<(), String> {
    if wram.get(0x10..0x13) != Some(&[1, 0, 0x80]) {
        return Err(format!(
            "{label}: status mismatch done={:?} fault={:?} pbr={:?}",
            wram.get(0x10),
            wram.get(0x11),
            wram.get(0x12)
        ));
    }
    if wram.get(0x01B0..0x01B2) != Some(&0xAC35u16.to_le_bytes()) {
        return Err(format!("{label}: stack canary corrupted"));
    }
    let got_x = read_i16_slice(wram, 0x0400, D)?;
    if got_x != expected.x {
        return Err(format!("{label}: final residual X mismatch"));
    }
    for (l, &(h_addr, p_addr)) in [(0x0700usize, 0x07C0usize), (0x0880, 0x0940)]
        .iter()
        .enumerate()
    {
        if read_i16_slice(wram, h_addr, D)? != expected.state_h[l] {
            return Err(format!("{label}: layer {l} recurrent state h mismatch"));
        }
        if read_i16_slice(wram, p_addr, D)? != expected.state_p[l] {
            return Err(format!("{label}: layer {l} token-shift x_prev mismatch"));
        }
    }
    if n_layers == 3 {
        if read_i16_slice(wram, 0x2800, D)? != expected.state_h[2] {
            return Err(format!("{label}: layer 2 recurrent state h mismatch"));
        }
        if read_i16_slice(wram, 0x28C0, D)? != expected.state_p[2] {
            return Err(format!("{label}: layer 2 token-shift x_prev mismatch"));
        }
    }
    let route_addrs = [0x1Cusize, 0x1D, 0x20];
    for (l, (&addr, &want)) in route_addrs
        .iter()
        .zip(expected.routes.iter())
        .enumerate()
        .take(n_layers)
    {
        if wram.get(addr) != Some(&want) {
            return Err(format!(
                "{label}: layer {l} router selected {:?}, expected {want}",
                wram.get(addr),
            ));
        }
    }
    let got_logits = read_i16_slice(wram, 0x0A00, VOCAB)?;
    if got_logits != expected.logits {
        return Err(format!("{label}: 256-entry output logits mismatch"));
    }
    let got_tok = u16::from_le_bytes([wram[0x18], wram[0x19]]);
    let got_best = i16::from_le_bytes([wram[0x1A], wram[0x1B]]);
    if got_tok != expected.next_token || got_best != expected.best_logit {
        return Err(format!(
            "{label}: argmax ({got_tok}, {got_best}) != ({}, {})",
            expected.next_token, expected.best_logit
        ));
    }
    Ok(())
}

struct H1Model {
    c_build_per_elem: f64,
    c_weight_t3: f64,
    c_row_t3: f64,
    c_embed_ngram: u64,
    c_shift_per_ch: f64,
    c_norm_per_ch: f64,
    c_mingru_per_ch: f64,
    c_relu2_per_ch: f64,
    c_argmax_per_tok: f64,
}

impl H1Model {
    fn predict_proj(&self, rows: usize, cols: usize) -> f64 {
        (cols as f64) * self.c_build_per_elem
            + (rows as f64) * ((cols as f64) * self.c_weight_t3 + self.c_row_t3)
    }
}

fn go_nogo_verdict(clk_per_weight: f64) -> &'static str {
    if clk_per_weight <= 40.0 {
        "GO (<= 40 clk/weight, 0 mismatches)"
    } else if clk_per_weight <= 80.0 {
        "CONTINUE WITH SMALLER BUDGETS (40..80 clk/weight)"
    } else {
        "STOP (> 80 clk/weight)"
    }
}

fn gen_init_states(seed: u32, n_layers: usize) -> (Vec<[i16; D]>, Vec<[i16; D]>) {
    let mut rng = XorShift32(seed);
    let mut hs = Vec::with_capacity(n_layers);
    let mut ps = Vec::with_capacity(n_layers);
    for _ in 0..n_layers {
        let mut h = [0i16; D];
        let mut p = [0i16; D];
        for (hc, pc) in h.iter_mut().zip(p.iter_mut()) {
            *hc = i16::from(rng.next_i8(110)) * 3;
            *pc = i16::from(rng.next_i8(110)) * 3;
        }
        hs.push(h);
        ps.push(p);
    }
    (hs, ps)
}

const MODEL_SEED: u32 = 0x8701_5A22;
const INIT_SEED: u32 = 0x5A22_1337;
const HIST_2L: [u8; 3] = [17, 42, 119];
const HIST_3L: [u8; 3] = [201, 88, 53];

/// A complete-token cartridge (`REC_MODE` 1, 2, 3 or 6) with the model and the
/// initial state installed.
fn build_token_rom(
    repo: &Path,
    mode: usize,
    model: &SyntheticModel,
    hist: [u8; 3],
    init_h: &[[i16; D]],
    init_p: &[[i16; D]],
) -> Result<Vec<u8>, String> {
    let mut rom = assemble_recurrent(repo, mode)?;
    install_model(&mut rom, model);
    install_token_init(&mut rom, hist, init_h, init_p);
    sfc::fix_checksum(&mut rom, RomMap::Hi)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// `REC_MODE=4` page alignment cartridge and its expected 128 outputs.
fn build_align_rom(repo: &Path) -> Result<(Vec<u8>, Vec<i16>), String> {
    let mut rng4 = XorShift32(0x4444_1289);
    let act4: Vec<i8> = (0..D).map(|_| rng4.next_i8(110)).collect();
    let mat4 = gen_trit_mat(&mut rng4, 128, D);
    let exp4 = t3_project_ref(&mat4, &act4, 0)?;
    let packed4 = pack_t3_matrix(&mat4, D, 256);
    let mut rom4 = assemble_recurrent(repo, 4)?;
    let act4_u8: Vec<u8> = act4.iter().map(|&v| v as u8).collect();
    write_bank_slice(&mut rom4, 1, 0x6500, &act4_u8);
    write_bank_slice(&mut rom4, 17, 0xA000, &packed4);
    for g in 0..(D / 3) {
        let src = g * 256;
        write_bank_slice(&mut rom4, 17, 0xC0FF + g * 256, &packed4[src..src + 128]);
    }
    sfc::fix_checksum(&mut rom4, RomMap::Hi)?;
    sfc::preflight(&rom4)?;
    Ok((rom4, exp4))
}

/// `REC_MODE=5` held-out projection cartridge and its three expected outputs.
fn build_heldout_rom(repo: &Path) -> Result<(Vec<u8>, [Vec<i16>; 3]), String> {
    let mut rng5 = XorShift32(0x5555_9911);
    let act_p0: Vec<i8> = (0..D).map(|_| rng5.next_i8(120)).collect();
    let mat_p0 = gen_trit_mat(&mut rng5, 64, D);
    let exp_p0 = t3_project_ref(&mat_p0, &act_p0, 0)?;

    let act_p1: Vec<i8> = (0..D).map(|_| rng5.next_i8(120)).collect();
    let mat_p1 = gen_trit_mat(&mut rng5, 128, D);
    let exp_p1 = t3_project_ref(&mat_p1, &act_p1, 0)?;

    let act_p2: Vec<i8> = (0..FF).map(|_| rng5.next_i8(120)).collect();
    let mat_p2 = gen_trit_mat(&mut rng5, 192, FF);
    let exp_p2 = t3_project_ref(&mat_p2, &act_p2, 0)?;

    let mut rom5 = assemble_recurrent(repo, 5)?;
    write_bank_slice(&mut rom5, 1, 0x6500, &act_p0.iter().map(|&v| v as u8).collect::<Vec<_>>());
    write_bank_slice(&mut rom5, 1, 0x6600, &act_p1.iter().map(|&v| v as u8).collect::<Vec<_>>());
    write_bank_slice(&mut rom5, 1, 0x6700, &act_p2.iter().map(|&v| v as u8).collect::<Vec<_>>());
    write_bank_slice(&mut rom5, 17, 0x8000, &pack_t3_matrix(&mat_p0, D, 256));
    write_bank_slice(&mut rom5, 17, 0xA000, &pack_t3_matrix(&mat_p1, D, 256));
    write_bank_slice(&mut rom5, 18, 0x8000, &pack_t3_matrix(&mat_p2, FF, 256));
    sfc::fix_checksum(&mut rom5, RomMap::Hi)?;
    sfc::preflight(&rom5)?;
    Ok((rom5, [exp_p0, exp_p1, exp_p2]))
}

/// `REC_MODE=7` static-scale attention cartridge and its expected lanes.
fn build_attn_rom(repo: &Path, luts: &Luts) -> Result<(Vec<u8>, [i16; ATTN_LANES]), String> {
    let mut rng7 = XorShift32(0x7777_4242);
    let mut q = [0i8; ATTN_LANES];
    for slot in &mut q {
        *slot = rng7.next_i8(40);
    }
    let mut k = [[0i8; ATTN_LANES]; ATTN_KEYS];
    let mut v = [[0i8; ATTN_LANES]; ATTN_KEYS];
    for (k_row, v_row) in k.iter_mut().zip(v.iter_mut()) {
        for (kc, vc) in k_row.iter_mut().zip(v_row.iter_mut()) {
            *kc = rng7.next_i8(40);
            *vc = rng7.next_i8(45);
        }
    }
    let exp_attn = static_attn_ref(&q, &k, &v, luts);
    let mut rom7 = assemble_recurrent(repo, 7)?;
    write_bank_slice(&mut rom7, 1, 0x6400, &luts.exp);
    write_bank_slice(&mut rom7, 1, 0x6500, &q.map(|x| x as u8));
    let mut kv_bytes = Vec::with_capacity(2048);
    for row in &k {
        kv_bytes.extend(row.iter().map(|&x| x as u8));
    }
    for row in &v {
        kv_bytes.extend(row.iter().map(|&x| x as u8));
    }
    write_bank_slice(&mut rom7, 1, 0x6520, &kv_bytes);
    sfc::fix_checksum(&mut rom7, RomMap::Hi)?;
    sfc::preflight(&rom7)?;
    Ok((rom7, exp_attn))
}

/// Labelled SHA-256 digests of the seven cartridges `recurrent-bench` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let model = build_synthetic_model(MODEL_SEED);
    let (init_h, init_p) = gen_init_states(INIT_SEED, 3);
    let token = |mode: usize, hist: [u8; 3]| {
        build_token_rom(repo, mode, &model, hist, &init_h, &init_p).map(|rom| sfc::sha256_hex(&rom))
    };
    Ok(vec![
        ("REC_MODE=1 clean 2L".to_string(), token(1, HIST_2L)?),
        ("REC_MODE=2 live 2L".to_string(), token(2, HIST_2L)?),
        ("REC_MODE=3 SlowROM weights".to_string(), token(3, HIST_2L)?),
        ("REC_MODE=4 page alignment".to_string(), sfc::sha256_hex(&build_align_rom(repo)?.0)),
        (
            "REC_MODE=5 held-out projections".to_string(),
            sfc::sha256_hex(&build_heldout_rom(repo)?.0),
        ),
        ("REC_MODE=6 held-out 3L".to_string(), token(6, HIST_3L)?),
        (
            "REC_MODE=7 static-scale attention".to_string(),
            sfc::sha256_hex(&build_attn_rom(repo, &model.luts)?.0),
        ),
    ])
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("recurrent-bench requires --core <libretro.so>")?;
    let model = build_synthetic_model(MODEL_SEED);
    let hist_2l = HIST_2L;
    let (init_h, init_p) = gen_init_states(INIT_SEED, 3);
    let ref_2l = run_token_ref(&model, 2, hist_2l, &init_h, &init_p)?;

    let mirror_used = MIRROR_DP
        + MIRROR_STACK
        + MIRROR_DMA_SHADOW
        + MIRROR_VECTOR
        + MIRROR_SCRATCH
        + MIRROR_STATE_2L
        + MIRROR_LOGITS
        + MIRROR_T3_TABLES_192;
    assert_eq!(mirror_used + MIRROR_FREE, 8192);
    let mut lines = vec![format!(
        "Declared layout, low 8 KiB WRAM mirror ($0000..$1FFF; nine host constants checked only to sum to 8,192 B, not read back from the ROM): DP {MIRROR_DP} B, stack {MIRROR_STACK} B (canary $01B0), DMA shadow {MIRROR_DMA_SHADOW} B, vector {MIRROR_VECTOR} B, scratch {MIRROR_SCRATCH} B, 2-layer state {MIRROR_STATE_2L} B, logits {MIRROR_LOGITS} B, T3 tables {MIRROR_T3_TABLES_192} B ($1000..$1FFF), free headroom {MIRROR_FREE} B ($0C00..$0FFF)"
    )];

    // 1. REC_MODE=1: Clean 2-layer complete recurrent token (154,368 weights), FastROM HiROM ($31).
    let rom1 = build_token_rom(repo, 1, &model, hist_2l, &init_h, &init_p)?;
    BoardProfile::HiRom4M.verify(&rom1)?;
    let run1 = emu::run_core(&core, &rom1, 0x10, 1, 180, false)?;
    verify_token_wram("Clean 2L FastROM", &run1.wram, &ref_2l, 2)?;
    let s1 = read_stamps(&run1.wram, 17)?;
    let mf1 = run1.frames + 4;
    let c_embed_ngram = s1[0].clocks_to(&s1[1], mf1)?;
    let c_shift_96 = s1[1].clocks_to(&s1[2], mf1)?;
    let c_norm_96 = s1[2].clocks_to(&s1[3], mf1)?;
    let c_build_96 = s1[3].clocks_to(&s1[4], mf1)?;
    let c_wz = s1[4].clocks_to(&s1[5], mf1)?;
    let c_wv = s1[5].clocks_to(&s1[6], mf1)?;
    let c_mingru_96 = s1[6].clocks_to(&s1[7], mf1)?;
    let c_router = s1[8].clocks_to(&s1[9], mf1)?;
    let c_wup = s1[9].clocks_to(&s1[10], mf1)?;
    let c_relu2_192 = s1[10].clocks_to(&s1[11], mf1)?;
    let c_build_192 = s1[11].clocks_to(&s1[12], mf1)?;
    let c_wdown = s1[12].clocks_to(&s1[13], mf1)?;
    let c_head = s1[14].clocks_to(&s1[15], mf1)?;
    let c_argmax = s1[15].clocks_to(&s1[16], mf1)?;
    let c_total_2l = s1[0].clocks_to(&s1[16], mf1)?;
    let clk_w_clean = c_total_2l as f64 / ACTIVE_WEIGHTS_2L as f64;

    // Fit H1 additive constants strictly from Variant 1 isolated stamps.
    let c_w_t3 = ((c_wdown as f64) - (c_wz as f64)) / ((D * D) as f64);
    let c_row_t3 = (c_wz as f64 / D as f64) - (D as f64) * c_w_t3;
    let h1 = H1Model {
        c_build_per_elem: c_build_96 as f64 / D as f64,
        c_weight_t3: c_w_t3,
        c_row_t3,
        c_embed_ngram,
        c_shift_per_ch: c_shift_96 as f64 / D as f64,
        c_norm_per_ch: c_norm_96 as f64 / D as f64,
        c_mingru_per_ch: c_mingru_96 as f64 / D as f64,
        c_relu2_per_ch: c_relu2_192 as f64 / FF as f64,
        c_argmax_per_tok: c_argmax as f64 / VOCAB as f64,
    };
    lines.push(format!(
        "Clean 2L FastROM token (seeded random weights, cost only; {ACTIVE_WEIGHTS_2L} weights, Mode-7 safe): {c_total_2l} master clocks ({clk_w_clean:.3} clk/weight, {:.3} s/tok -> {:.2} tok/s), next={} best={} routes={:?}, cost verdict={}, SHA-256 {}",
        c_total_2l as f64 / 21_477_273.0,
        21_477_273.0 / c_total_2l as f64,
        ref_2l.next_token,
        ref_2l.best_logit,
        ref_2l.routes,
        go_nogo_verdict(clk_w_clean),
        sfc::sha256_hex(&rom1)
    ));
    lines.push(format!(
        "  H1 fitted constants: T3 weight={:.3} clk/w, T3 row={:.1} clk/row, T3 build={:.1} clk/elem (96={c_build_96}, 192={c_build_192}), embed+ngram={} clk, shift={:.1} clk/ch, norm+quant={:.1} clk/ch, minGRU={:.1} clk/ch, router={c_router} clk, ReLU2={:.1} clk/ch, Wz={c_wz} Wv={c_wv} Wup={c_wup} Wdown={c_wdown} Head={c_head}, argmax={:.1} clk/tok",
        h1.c_weight_t3,
        h1.c_row_t3,
        h1.c_build_per_elem,
        h1.c_embed_ngram,
        h1.c_shift_per_ch,
        h1.c_norm_per_ch,
        h1.c_mingru_per_ch,
        h1.c_relu2_per_ch,
        h1.c_argmax_per_tok
    ));

    // 2. REC_MODE=2: Live Mode 1 display + VBlank NMI + 256 B VRAM DMA + joypad + SPC700 port + B cancel.
    let rom2 = build_token_rom(repo, 2, &model, hist_2l, &init_h, &init_p)?;
    BoardProfile::HiRom4M.verify(&rom2)?;
    let run2 = emu::run_core(&core, &rom2, 0x10, 1, 200, false)?;
    verify_token_wram("Live 2L NMI+DMA+Audio", &run2.wram, &ref_2l, 2)?;
    let live_dmas = u16::from_le_bytes([run2.wram[0x16], run2.wram[0x17]]);
    if live_dmas == 0 {
        return Err("Live 2L variant ran zero VBlank DMA/audio NMIs".into());
    }
    let s2 = read_stamps(&run2.wram, 2)?;
    let c_live_2l = s2[0].clocks_to(&s2[1], run2.frames + 4)?;
    let f_live = c_live_2l as f64 / c_total_2l as f64;
    let clk_w_live = c_live_2l as f64 / ACTIVE_WEIGHTS_2L as f64;

    // Live B-button cancellation check: hold B (bit 0 = 1 in libretro joypad) during frames 4..=9.
    let cancel_run = emu::drive_pad(&core, &rom2, Some((0x10, 2)), 40, |f| if (4..=9).contains(&f) { 1 } else { 0 })?;
    if cancel_run.wram.get(0x10) != Some(&2)
        || cancel_run.wram.get(0x11) != Some(&0)
        || cancel_run.wram.get(0x1F).copied().unwrap_or(0) == 0
        || cancel_run.wram.get(0x01B0..0x01B2) != Some(&0xAC35u16.to_le_bytes())
    {
        return Err(format!(
            "Live 2L B-cancel failed: done={:?} fault={:?} cancelled_at={:?}",
            cancel_run.wram.get(0x10),
            cancel_run.wram.get(0x11),
            cancel_run.wram.get(0x1F)
        ));
    }
    lines.push(format!(
        "Live 2L Mode1+NMI+DMA+Audio (seeded random weights, cost only; {live_dmas} live VBlanks): {c_live_2l} master clocks ({clk_w_live:.3} clk/weight, f_live={f_live:.4}x, {:.3} s/tok -> {:.2} tok/s), cost verdict={}, B-cancel stopped cleanly at sub-step {}, SHA-256 {}",
        c_live_2l as f64 / 21_477_273.0,
        21_477_273.0 / c_live_2l as f64,
        go_nogo_verdict(clk_w_live),
        cancel_run.wram[0x1F],
        sfc::sha256_hex(&rom2)
    ));

    // 3. REC_MODE=3: FastROM code + SlowROM weights ($01-$0B) + long WRAM ($7E) stores.
    let rom3 = build_token_rom(repo, 3, &model, hist_2l, &init_h, &init_p)?;
    let run3 = emu::run_core(&core, &rom3, 0x10, 1, 220, false)?;
    verify_token_wram("SlowROM-weights+LongWRAM 2L", &run3.wram, &ref_2l, 2)?;
    let s3 = read_stamps(&run3.wram, 2)?;
    let c_slow_2l = s3[0].clocks_to(&s3[1], run3.frames + 4)?;
    let clk_w_slow = c_slow_2l as f64 / ACTIVE_WEIGHTS_2L as f64;
    lines.push(format!(
        "SlowROM-weights+LongWRAM 2L: {c_slow_2l} master clocks ({clk_w_slow:.3} clk/weight, {:+.3} clk/w vs FastROM clean), SHA-256 {}",
        clk_w_slow - clk_w_clean,
        sfc::sha256_hex(&rom3)
    ));

    // 4. REC_MODE=4: Page alignment comparison (128x96 aligned $A000 vs +$FF unaligned $C0FF crossing 127/128 rows).
    let (rom4, exp4) = build_align_rom(repo)?;
    let run4 = emu::run_core(&core, &rom4, 0x10, 1, 60, false)?;
    if run4.wram.get(0x10..0x12) != Some(&[1, 0]) {
        return Err("Page alignment check failed status".into());
    }
    if read_i16_slice(&run4.wram, 0x0A00, 128)? != exp4
        || read_i16_slice(&run4.wram, 0x0B00, 128)? != exp4
    {
        return Err("Page alignment aligned/unaligned outputs mismatched reference".into());
    }
    let s4 = read_stamps(&run4.wram, 3)?;
    let c_aligned = s4[0].clocks_to(&s4[1], run4.frames + 4)?;
    let c_unaligned = s4[1].clocks_to(&s4[2], run4.frames + 4)?;
    if c_unaligned <= c_aligned {
        return Err(format!("Unaligned ({c_unaligned}) did not exceed aligned ({c_aligned})"));
    }
    lines.push(format!(
        "Page alignment (128x96, 12,288 weights): aligned {c_aligned} clk ({:.3}/w) vs unaligned {c_unaligned} clk ({:.3}/w, {:+.3} clk/w penalty across 4,064 crossings), SHA-256 {}",
        c_aligned as f64 / 12288.0,
        c_unaligned as f64 / 12288.0,
        (c_unaligned as f64 - c_aligned as f64) / 12288.0,
        sfc::sha256_hex(&rom4)
    ));

    // 5. REC_MODE=5: 3 held-out full projections on independent activation & weight traces (H1 validation).
    let (rom5, [exp_p0, exp_p1, exp_p2]) = build_heldout_rom(repo)?;
    let run5 = emu::run_core(&core, &rom5, 0x10, 1, 90, false)?;
    if run5.wram.get(0x10..0x12) != Some(&[1, 0]) {
        return Err("Held-out projections failed status".into());
    }
    if read_i16_slice(&run5.wram, 0x0A00, 64)? != exp_p0
        || read_i16_slice(&run5.wram, 0x2000, 128)? != exp_p1
        || read_i16_slice(&run5.wram, 0x2400, 192)? != exp_p2
    {
        return Err("Held-out projection output mismatch".into());
    }
    let s5 = read_stamps(&run5.wram, 6)?;
    let mf5 = run5.frames + 4;
    let heldout_cases = [
        ("64x96", 64usize, D, s5[0].clocks_to(&s5[1], mf5)?),
        ("128x96", 128, D, s5[2].clocks_to(&s5[3], mf5)?),
        ("192x192", 192, FF, s5[4].clocks_to(&s5[5], mf5)?),
    ];
    let mut ho_parts = Vec::new();
    for (name, r, c, actual) in heldout_cases {
        let pred = h1.predict_proj(r, c);
        let pct = (pred - actual as f64) * 100.0 / (actual as f64);
        if pct.abs() > 8.0 {
            return Err(format!("H1 held-out residual on {name} exceeded 8%: {pct:+.2}%"));
        }
        ho_parts.push(format!("{name}: actual={actual} pred={pred:.0} ({pct:+.2}%)"));
    }
    lines.push(format!(
        "H1 held-out projections (T0 exact, independent traces): {}, SHA-256 {}",
        ho_parts.join("; "),
        sfc::sha256_hex(&rom5)
    ));

    // 6. REC_MODE=6: Held-out complete 3-layer recurrent token (219,264 weights) on a distinct input history.
    let hist_3l = HIST_3L;
    let ref_3l = run_token_ref(&model, 3, hist_3l, &init_h, &init_p)?;
    let rom6 = build_token_rom(repo, 6, &model, hist_3l, &init_h, &init_p)?;
    let run6 = emu::run_core(&core, &rom6, 0x10, 1, 240, false)?;
    verify_token_wram("Held-out 3L FastROM", &run6.wram, &ref_3l, 3)?;
    let s6 = read_stamps(&run6.wram, 2)?;
    let c_3l = s6[0].clocks_to(&s6[1], run6.frames + 4)?;
    let layer_cost_est = (c_total_2l as f64 - c_embed_ngram as f64 - c_norm_96 as f64 - c_build_96 as f64 - c_head as f64 - c_argmax as f64) / 2.0;
    let pred_3l = c_total_2l as f64 + layer_cost_est;
    let pct_3l = (pred_3l - c_3l as f64) * 100.0 / (c_3l as f64);
    if pct_3l.abs() > 5.0 {
        return Err(format!("H1 held-out 3-layer residual exceeded 5%: {pct_3l:+.2}%"));
    }
    lines.push(format!(
        "H1 held-out 3L token ({ACTIVE_WEIGHTS_3L} weights, routes={:?}): actual={c_3l} ({:.3} clk/w) pred={pred_3l:.0} ({pct_3l:+.2}% residual), SHA-256 {}",
        ref_3l.routes,
        c_3l as f64 / ACTIVE_WEIGHTS_3L as f64,
        sfc::sha256_hex(&rom6)
    ));

    // 7. REC_MODE=7: Optional static-scale int8 attention head (64 keys x 16 lanes = 1,024 lane products).
    let (rom7, exp_attn) = build_attn_rom(repo, &model.luts)?;
    let run7 = emu::run_core(&core, &rom7, 0x10, 1, 90, false)?;
    if run7.wram.get(0x10..0x12) != Some(&[1, 0]) {
        return Err("Static-scale attention head failed status".into());
    }
    if read_i16_slice(&run7.wram, 0x0A00, ATTN_LANES)? != exp_attn {
        return Err("Static-scale attention head output mismatch".into());
    }
    let s7 = read_stamps(&run7.wram, 2)?;
    let c_attn = s7[0].clocks_to(&s7[1], run7.frames + 4)?;
    lines.push(format!(
        "Static-scale int8 attention head (64 keys x 16 lanes = 1,024 products, Mode-7 safe): {c_attn} master clocks ({:.1} clk/key, {:.1} clk/lane-prod), SHA-256 {}",
        c_attn as f64 / ATTN_KEYS as f64,
        c_attn as f64 / (ATTN_KEYS * ATTN_LANES) as f64,
        sfc::sha256_hex(&rom7)
    ));

    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t3_gray_patterns_cover_all_27_triples_with_single_lane_steps() {
        let pats = patterns_t3();
        assert_eq!(pats[0], [-1, -1, -1]);
        assert_eq!(pats[26], [1, 1, 1]);
        for pair in pats.windows(2) {
            let diffs: usize = (0..3).filter(|&i| pair[0][i] != pair[1][i]).count();
            assert_eq!(diffs, 1, "expected Gray step between {:?} and {:?}", pair[0], pair[1]);
        }
        let unique: std::collections::BTreeSet<[i8; 3]> = pats.into_iter().collect();
        assert_eq!(unique.len(), 27);
    }

    #[test]
    fn t3_bias_guard_rejects_overflowing_vector_and_reference_runs_2l_and_3l() {
        let too_wide = vec![127i8; 259]; // 259 * 127 = 32,893 >= 32,768
        let err = t3_project_ref(&[vec![1i8; 259]], &too_wide, 0).unwrap_err();
        assert!(err.contains("bias guard"), "{err}");

        let model = build_synthetic_model(0x8701_5A22);
        let (h, p) = gen_init_states(0x5A22_1337, 3);
        let r2 = run_token_ref(&model, 2, [17, 42, 119], &h, &p).unwrap();
        let r3 = run_token_ref(&model, 3, [201, 88, 53], &h, &p).unwrap();
        assert!(usize::from(r2.next_token) < VOCAB);
        assert!(usize::from(r3.next_token) < VOCAB);
        assert_eq!(r2.routes.len(), 2);
        assert_eq!(r3.routes.len(), 3);
    }

    #[test]
    fn mirror_budget_fits_exact_8192_bytes() {
        let total = MIRROR_DP
            + MIRROR_STACK
            + MIRROR_DMA_SHADOW
            + MIRROR_VECTOR
            + MIRROR_SCRATCH
            + MIRROR_STATE_2L
            + MIRROR_LOGITS
            + MIRROR_FREE
            + MIRROR_T3_TABLES_192;
        assert_eq!(total, 8192);
    }
}
