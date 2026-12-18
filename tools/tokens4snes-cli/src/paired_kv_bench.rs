//! Native 65816 paired query-head shared K/V load benchmark and parity verifier (#45).
//!
//! Compares serial 2-head attention against paired shared-K/V 2-head attention on
//! canonical 68-byte packed KV slots in stock WRAM ($7E:4000+) using the exact
//! 1,600-byte paired workspace ($7F:D600..$7F:DC3F). Exercises tied scores,
//! zero-scale V slots (`mv = 0`), exponent spread (`ev - min_ev`), and negative
//! rounding boundaries across n = 1, 50, and 256 positions on SlowROM ($20),
//! FastROM ($30), and live Mode 1 + VBlank NMI + joypad polling.

use std::fs;
use std::path::Path;

use crate::audit::find_tool;
use crate::emu;
use crate::flag_path;
use crate::macbench::run_tool;
use crate::ref_model::{av_pw, clamp_i16, qk_score_q6, rshift_round_signed, softmax_u8_lut};
use crate::scratch::Scratch;
use crate::sfc::{self, RomMap};

const MARKER: &[u8] = b"TOKENS4SNES-PAIRED-KV\0";
const Q_RES: i32 = 11;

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
}

fn build_stock_exp_lut() -> Vec<u16> {
    (0..768usize)
        .map(|k| (65535.0 * (-(k as f64) / 64.0).exp()).round().clamp(0.0, 65535.0) as u16)
        .collect()
}

struct PairedFixture {
    group: usize,
    query: [i8; 64],
    mq: u8,
    eq: u8,
    exp_lut: Vec<u16>,
    kv_slots: Vec<[u8; 68]>,
}

fn build_fixture() -> PairedFixture {
    let mut rng = XorShift32(0x0045_5A22);
    let mut query = [0i8; 64];
    for slot in &mut query {
        *slot = rng.next_i8(110);
    }
    let mq = 193u8;
    let eq = 14u8;
    let mut kv_slots: Vec<[u8; 68]> = Vec::with_capacity(256);
    for pos in 0..256usize {
        let mut slot = [0u8; 68];
        for b in slot.iter_mut().take(32) {
            *b = rng.next_i8(110) as u8;
        }
        // Include explicit boundary cases: zero-scale mk/mv, tied slots, exponent spread!
        let (mk, ek, mv, ev) = match pos {
            0 => (181, 14, 160, 14),
            1 => (181, 14, 0, 14),   // zero-scale V slot (mv = 0)
            2 => (0, 14, 144, 15),   // zero-scale K slot (mk = 0)
            3 | 4 => (177, 13, 200, 13),
            5 => (210, 15, 220, 18), // larger exponent difference ev - min_ev
            _ => (
                128 + (rng.next_u32() % 120) as u8,
                13 + (rng.next_u32() % 4) as u8,
                128 + (rng.next_u32() % 120) as u8,
                13 + (rng.next_u32() % 4) as u8,
            ),
        };
        slot[32] = mk;
        slot[33] = ek;
        for b in slot.iter_mut().skip(34).take(32) {
            *b = rng.next_i8(110) as u8;
        }
        slot[66] = mv;
        slot[67] = ev;
        // Make slot 4 an exact K tie with slot 3!
        if pos == 4 {
            let prev = kv_slots[3];
            slot[0..34].copy_from_slice(&prev[0..34]);
        }
        kv_slots.push(slot);
    }
    PairedFixture {
        group: 1, // exercises non-zero group offsets (K+8, V+42, Q+16/+24)
        query,
        mq,
        eq,
        exp_lut: build_stock_exp_lut(),
        kv_slots,
    }
}

fn ref_pair(fix: &PairedFixture, n_keys: usize) -> ([i16; 8], [i16; 8]) {
    let g = fix.group;
    let mut scores = [Vec::with_capacity(n_keys), Vec::with_capacity(n_keys)];
    let mut min_ev = 255u8;
    let mut clips = 0usize;
    for slot in fix.kv_slots.iter().take(n_keys) {
        let mk = slot[32];
        let ek = slot[33];
        let mv = slot[66];
        let ev = slot[67];
        if mv != 0 {
            min_ev = min_ev.min(ev);
        }
        let mut dot = [0i64; 2];
        for lane in 0..8 {
            let k = i64::from(slot[8 * g + lane] as i8);
            dot[0] += k * i64::from(fix.query[g * 16 + lane]);
            dot[1] += k * i64::from(fix.query[g * 16 + 8 + lane]);
        }
        scores[0].push(qk_score_q6(dot[0], fix.mq, fix.eq, mk, ek, &mut clips));
        scores[1].push(qk_score_q6(dot[1], fix.mq, fix.eq, mk, ek, &mut clips));
    }
    let probs = [
        softmax_u8_lut(&scores[0], &fix.exp_lut),
        softmax_u8_lut(&scores[1], &fix.exp_lut),
    ];
    let mut acc = [[0i32; 8]; 2];
    for (i, slot) in fix.kv_slots.iter().take(n_keys).enumerate() {
        let mv = slot[66];
        let ev = slot[67];
        let wl = av_pw(i64::from(probs[0][i]), mv, ev, min_ev) as i32;
        let wr = av_pw(i64::from(probs[1][i]), mv, ev, min_ev) as i32;
        for lane in 0..8 {
            let v = i32::from(slot[34 + 8 * g + lane] as i8);
            acc[0][lane] = acc[0][lane].wrapping_add(wl * v);
            acc[1][lane] = acc[1][lane].wrapping_add(wr * v);
        }
    }
    let mut out = [[0i16; 8]; 2];
    if min_ev != 255 {
        for side in 0..2 {
            for lane in 0..8 {
                out[side][lane] = clamp_i16(
                    rshift_round_signed(i64::from(acc[side][lane]), i32::from(min_ev) - Q_RES),
                    &mut clips,
                );
            }
        }
    }
    (out[0], out[1])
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
        let (h, v) = emu::hv_counters(&bytes[2..6]).ok_or("invalid paired-kv H/V counters")?;
        if bytes[6] & 0x10 != 0 {
            return Err("paired-kv timing requires NTSC".into());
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
            .map_err(|_| "paired-kv frame counter went backwards")?;
        if frames > max_frames || u32::from(self.field ^ end.field) != frames % 2 {
            return Err(format!("paired-kv frame/field mismatch: {self:?} -> {end:?}"));
        }
        let start_dots = i64::from(self.v) * 341 + i64::from(self.h);
        let end_dots = i64::from(frames) * 262 * 341 + i64::from(end.v) * 341 + i64::from(end.h);
        let dots = end_dots
            .checked_sub(start_dots)
            .filter(|&d| d > 0)
            .ok_or("paired-kv elapsed dots not positive")?;
        Ok((dots as u64) * 4)
    }
}

fn read_stamps(wram: &[u8], count: usize) -> Result<Vec<Stamp>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 0x0080 + i * 7;
        out.push(Stamp::decode(
            wram.get(off..off + 7).ok_or("missing paired-kv stamp")?,
        )?);
    }
    Ok(out)
}

fn read_i16_8(wram: &[u8], base: usize) -> Result<[i16; 8], String> {
    let raw = wram.get(base..base + 16).ok_or("missing WRAM i16[8]")?;
    let mut out = [0i16; 8];
    for (dst, b) in out.iter_mut().zip(raw.as_chunks::<2>().0.iter()) {
        *dst = i16::from_le_bytes(*b);
    }
    Ok(out)
}

fn assemble_paired(repo: &Path, fast_rom: bool, live_nmi: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("paired-kv")?;
    let obj = temp.path().join("pkv.o");
    let out = temp.path().join("pkv.sfc");
    let src = repo.join("src/bench_paired_kv.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/lorom256.cfg");
    let f_def = format!("FAST_ROM={}", usize::from(fast_rom));
    let l_def = format!("LIVE_NMI={}", usize::from(live_nmi));
    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("src path")?,
            "-D",
            &f_def,
            "-D",
            &l_def,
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
    let rom = fs::read(&out).map_err(|e| format!("read linked paired-kv ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked paired-kv ROM missing marker".into());
    }
    Ok(rom)
}

fn install_fixture(rom: &mut [u8], fix: &PairedFixture) {
    // Bank 1 ($01:8000 / $81:8000) maps to file offset 0x008000 on LoROM.
    let base = 0x008000usize;
    rom[base] = fix.group as u8;
    for (i, &q) in fix.query.iter().enumerate() {
        rom[base + 2 + i] = q as u8;
    }
    rom[base + 2 + 64] = fix.mq;
    rom[base + 2 + 65] = fix.eq;

    // exp_lut at $8100 (file 0x008100, 768 x 2 = 1536 B)
    let lut_base = base + 0x0100;
    for (i, &w) in fix.exp_lut.iter().enumerate() {
        rom[lut_base + i * 2..lut_base + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
    }

    // 256 x 68 = 17,408 B KV cache at $8800 (file 0x008800)
    let kv_base = base + 0x0800;
    for (pos, slot) in fix.kv_slots.iter().enumerate() {
        let off = kv_base + pos * 68;
        rom[off..off + 68].copy_from_slice(slot);
    }
}

const VARIANTS: [(&str, bool, bool); 3] = [
    ("LoROM SlowROM ($20) quiet", false, false),
    ("LoROM FastROM ($30) quiet", true, false),
    ("LoROM FastROM ($30) live Mode1+NMI+joypad", true, true),
];

fn build_rom(
    repo: &Path,
    fix: &PairedFixture,
    fast_rom: bool,
    live_nmi: bool,
) -> Result<Vec<u8>, String> {
    let mut rom = assemble_paired(repo, fast_rom, live_nmi)?;
    install_fixture(&mut rom, fix);
    sfc::fix_checksum(&mut rom, RomMap::Lo)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Labelled SHA-256 digests of the three cartridges `paired-kv-bench` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let fix = build_fixture();
    VARIANTS
        .iter()
        .map(|&(label, fast_rom, live_nmi)| {
            let rom = build_rom(repo, &fix, fast_rom, live_nmi)?;
            Ok((label.to_string(), sfc::sha256_hex(&rom)))
        })
        .collect()
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("paired-kv-bench requires --core <libretro.so>")?;
    let fix = build_fixture();
    let ref_n1 = ref_pair(&fix, 1);
    let ref_n50 = ref_pair(&fix, 50);
    let ref_n256 = ref_pair(&fix, 256);

    let mut lines = Vec::new();
    for (label, fast_rom, live_nmi) in VARIANTS {
        let rom = build_rom(repo, &fix, fast_rom, live_nmi)?;

        let run = emu::run_core(&core, &rom, 0x0200, 1, 240, false)?;
        let want_pbr = if fast_rom { 0x80 } else { 0x00 };
        if run.wram.get(0x0200..0x0203) != Some(&[1, 0, want_pbr]) {
            return Err(format!(
                "{label}: status mismatch done={:?} fault={:?} pbr={:?}",
                run.wram.get(0x0200),
                run.wram.get(0x0201),
                run.wram.get(0x0202)
            ));
        }
        if run.wram.get(0x01B0..0x01B2) != Some(&0xAC35u16.to_le_bytes()) {
            return Err(format!("{label}: stack canary corrupted"));
        }

        // Verify bit-for-bit parity between Rust reference, 65816 serial, and 65816 paired at n = 1, 50, 256.
        for (tag, ser_base, par_base, (want_l, want_r)) in [
            ("n=1", 0x0250usize, 0x0270usize, ref_n1),
            ("n=50", 0x0290, 0x02B0, ref_n50),
            ("n=256", 0x0210, 0x0230, ref_n256),
        ] {
            let sl = read_i16_8(&run.wram, ser_base)?;
            let sr = read_i16_8(&run.wram, ser_base + 16)?;
            let pl = read_i16_8(&run.wram, par_base)?;
            let pr = read_i16_8(&run.wram, par_base + 16)?;
            if sl != want_l || sr != want_r {
                return Err(format!(
                    "{label} {tag}: serial mismatch got=({sl:?}, {sr:?}) want=({want_l:?}, {want_r:?})"
                ));
            }
            if pl != want_l || pr != want_r {
                return Err(format!(
                    "{label} {tag}: paired mismatch got=({pl:?}, {pr:?}) want=({want_l:?}, {want_r:?})"
                ));
            }
        }

        let reads_s = u32::from_le_bytes(run.wram[0x0208..0x020C].try_into().unwrap());
        let reads_p = u32::from_le_bytes(run.wram[0x020C..0x0210].try_into().unwrap());
        if reads_s != 10_240 || reads_p != 5_120 {
            return Err(format!(
                "{label}: logical KV byte reads unexpected serial={reads_s} (want 10240) paired={reads_p} (want 5120)"
            ));
        }
        let nmis = u16::from_le_bytes([run.wram[0x0204], run.wram[0x0205]]);
        if live_nmi && nmis == 0 {
            return Err(format!("{label}: live variant observed zero VBlank NMIs"));
        }

        let s = read_stamps(&run.wram, 10)?;
        let mf = run.frames + 4;
        let ser_50 = s[3].clocks_to(&s[4], mf)?;
        let par_50 = s[4].clocks_to(&s[5], mf)?;
        let ser_256 = s[6].clocks_to(&s[7], mf)?;
        let par_256 = s[8].clocks_to(&s[9], mf)?;
        let pct_256 = ((par_256 as f64) - (ser_256 as f64)) * 100.0 / (ser_256 as f64);

        lines.push(format!(
            "{label}: n=1/50/256 T0 exact (serial==paired==Rust, KV reads {reads_s}->{reads_p} B = 2.00x fewer, workspace 1,600 B at $7F:D600..DC3F as declared in src/bench_paired_kv.s whose ca65 build asserts the span, nmis={nmis}): n=50 serial={ser_50} paired={par_50} clk; n=256 serial={ser_256} paired={par_256} clk ({pct_256:+.2}%), SHA-256 {}",
            sfc::sha256_hex(&rom)
        ));
    }

    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_fixture_covers_ties_zero_scales_and_exponent_spread() {
        let fix = build_fixture();
        assert_eq!(fix.kv_slots[1][66], 0); // zero-scale V
        assert_eq!(fix.kv_slots[2][32], 0); // zero-scale K
        assert_eq!(fix.kv_slots[3][0..34], fix.kv_slots[4][0..34]); // exact K tie
        let (l1, r1) = ref_pair(&fix, 1);
        let (l50, r50) = ref_pair(&fix, 50);
        let (l256, r256) = ref_pair(&fix, 256);
        assert_eq!(l1, r1); // at n=1 softmax probability is [255] for both heads
        assert_ne!(l50, r50);
        assert_ne!(l256, r256);
    }
}
