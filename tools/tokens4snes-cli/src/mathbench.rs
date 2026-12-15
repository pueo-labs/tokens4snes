//! Assemble the scalar math bench and check it against the integer reference.
//!
//! The ROM holds no model and chooses no bank. LUTs are generated into a temp
//! directory and included at assemble time. Clock totals are not a speed claim.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::convert;
use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::{IntTransformer, rshift_round_signed};
use crate::sfc;

const MARKER: &[u8] = b"TOKENS4SNES-MATHBENCH\0";

pub fn check(repo: &Path) -> Result<String, String> {
    let luts = convert::build_luts();
    let rom = link_bench(repo, &luts)?;
    sfc::inspect(&rom)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let n = check_results(&rom, &cpu.wram, &luts)?;
    Ok(format!(
        "math-check: {n} kernel results match the integer reference on the 65816 core (div, mul, rshift, softmax, SwiGLU, RoPE, RMSNorm, sampler)"
    ))
}

/// Check the three-product candidate against the unrounded four-product oracle.
/// This host experiment reads the converter's emitted signed Q14 words.
pub(crate) fn rope_study() -> Result<String, String> {
    let model = IntTransformer::from_luts(&convert::build_luts())?;
    if model.rope_cos[..4] != [16384; 4] || model.rope_sin[..4] != [0; 4] {
        return Err("position-zero RoPE coefficients are not the identity".into());
    }
    let edges = [i16::MIN, -32767, -16384, -8192, -1, 0, 1, 8192, 16384, 32766, i16::MAX];
    let mut cases = 0;
    let mut saturated = 0;
    let mut halfway = 0;
    let mut peak_coefficient = 0;
    let mut peak_raw = 0;
    let mut broken = 0;
    for (&c, &s) in model.rope_cos.iter().zip(&model.rope_sin) {
        let (c, s) = (i32::from(c), i32::from(s));
        peak_coefficient = peak_coefficient.max((c+s).abs()).max((c-s).abs());
        if peak_coefficient > 23171 { return Err("RoPE coefficient exceeds the Q14 bound".into()); }
        for &a in &edges {
            for &b in &edges {
                let opposite = (a ^ b) < 0;
                let selected = if opposite { a.checked_add(b) } else { a.checked_sub(b) }
                    .ok_or("selected RoPE input does not fit i16")?;
                let (a,b) = (i32::from(a), i32::from(b));
                let t = c * i32::from(selected);
                let result = if opposite {
                    [t.checked_sub((c+s)*b), t.checked_add((s-c)*a)]
                } else {
                    [t.checked_add((c-s)*b), ((s+c)*a).checked_sub(t)]
                };
                let (a64,b64,c64,s64) = (i64::from(a), i64::from(b), i64::from(c), i64::from(s));
                let oracle = [a64*c64-b64*s64, a64*s64+b64*c64];
                for (got, raw) in result.into_iter().zip(oracle) {
                    let value = got.ok_or("factored RoPE partial exceeds i32")?;
                    if i64::from(value) != raw { return Err("raw RoPE output differs".into()); }
                    peak_raw = peak_raw.max(raw.abs());
                    halfway += usize::from(raw.unsigned_abs() % 16384 == 8192);
                    saturated += usize::from(i16::try_from(rshift_round_signed(raw,14)).is_err());
                }
                let truncated = i64::from((a as i16).wrapping_sub(b as i16));
                broken += usize::from(c64*truncated + (c64-s64)*b64 != oracle[0]);
                cases += 1;
            }
        }
    }
    if halfway == 0 || saturated == 0 || broken == 0 {
        return Err("RoPE directed study missed rounding, saturation or the broken control".into());
    }
    Ok(format!("RoPE host study: {cases} input pairs, maximum absolute c+s or c-s {peak_coefficient}, maximum absolute raw output {peak_raw}, {halfway} half-way outputs, {saturated} saturated outputs, {broken} differences with an unconditional wrapping subtraction. Raw pairs matched before the common final Q14 rounding."))
}

pub(crate) fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    link_bench(repo, &convert::build_luts())
}

/// Word count at `$0400` once this WRAM matches the integer reference.
pub(crate) fn prove(rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    check_results(rom, wram, &convert::build_luts())
}

fn link_bench(repo: &Path, luts: &[u8]) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let temp = crate::scratch::Scratch::new("mathbench")?;
    let scratch = temp.path();
    fs::write(scratch.join("luts.bin"), luts).map_err(|e| format!("write luts: {e}"))?;
    fs::write(
        scratch.join("math_luts.inc"),
        "luts:\n.incbin \"luts.bin\"\n",
    )
    .map_err(|e| format!("write lut include: {e}"))?;
    let src = repo.join("src/bench_math.s");
    let obj = scratch.join("bench_math.o");
    let linked = scratch.join("bench.sfc");
    let src_s = src.to_str().ok_or("source path is not UTF-8")?;
    let obj_s = obj.to_str().ok_or("object path is not UTF-8")?;
    let cfg_s = repo
        .join("cfg/lorom32.cfg")
        .to_str()
        .ok_or("cfg path is not UTF-8")?
        .to_string();
    let inc = repo.join("src");
    let inc_s = inc.to_str().ok_or("src path is not UTF-8")?;
    let scratch_s = scratch.to_str().ok_or("scratch path is not UTF-8")?;
    run_tool(
        &ca65,
        &[
            "--cpu", "65816", "-I", scratch_s, "-I", inc_s, "-o", obj_s, src_s,
        ],
    )?;
    let link_s = linked.to_str().ok_or("link path is not UTF-8")?;
    run_tool(&ld65, &["-C", &cfg_s, "-o", link_s, obj_s])?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked bench ROM is missing the TOKENS4SNES-MATHBENCH marker".to_string());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

fn run_tool(bin: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    Err(format!("{} failed:\n{stdout}{err}", bin.display()))
}

fn check_results(rom: &[u8], wram: &[u8], luts: &[u8]) -> Result<usize, String> {
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("math marker missing")?;
    let mut rest = &rom[at + MARKER.len()..];
    let mut model = IntTransformer::from_luts(luts)?;
    let mut expect = Vec::new();

    let n_div = take(&mut rest)?;
    for _ in 0..n_div {
        let num = take32(&mut rest)?;
        let den = take32(&mut rest)?;
        if den == 0 {
            return Err("math directory divides by zero".to_string());
        }
        let q = num / den;
        push_u32(&mut expect, q);
    }
    let n_mul = take(&mut rest)?;
    for _ in 0..n_mul {
        let a = take16(&mut rest)? as i16;
        let b = take16(&mut rest)? as i16;
        push_u32(&mut expect, (i32::from(a) * i32::from(b)) as u32);
    }
    let n_shift = take(&mut rest)?;
    for _ in 0..n_shift {
        let val = take32(&mut rest)? as i32;
        let shift = take(&mut rest)? as i8;
        let out = rshift_round_signed(i64::from(val), i32::from(shift)) as i32;
        push_u32(&mut expect, out as u32);
    }
    let n_soft = take(&mut rest)?;
    for _ in 0..n_soft {
        let n = usize::from(take(&mut rest)?);
        let mut scores = Vec::with_capacity(n);
        for _ in 0..n {
            scores.push(take16(&mut rest)? as i16);
        }
        for byte in model.softmax_u8(&scores) {
            expect.push(u16::from(byte));
        }
    }
    let n_sw = take(&mut rest)?;
    for _ in 0..n_sw {
        let n = usize::from(take(&mut rest)?);
        let mut hb = Vec::with_capacity(n);
        let mut hb2 = Vec::with_capacity(n);
        for _ in 0..n {
            hb.push(take16(&mut rest)? as i16);
        }
        for _ in 0..n {
            hb2.push(take16(&mut rest)? as i16);
        }
        model.other_sat = 0;
        for v in model.swiglu_q11(&hb, &hb2) {
            expect.push(v as u16);
        }
    }
    let n_rope = take(&mut rest)?;
    for _ in 0..n_rope {
        let pos = usize::from(take16(&mut rest)?);
        let n_heads = usize::from(take(&mut rest)?);
        let mut vec = Vec::with_capacity(n_heads * 8);
        for _ in 0..n_heads * 8 {
            vec.push(take16(&mut rest)? as i16);
        }
        model.other_sat = 0;
        model.rope_inplace(&mut vec, n_heads, pos);
        for v in vec {
            expect.push(v as u16);
        }
    }
    let n_rms = take(&mut rest)?;
    for _ in 0..n_rms {
        let n = usize::from(take(&mut rest)?);
        if n > 8 {
            return Err("rms directory vector is longer than 8".to_string());
        }
        let mut x = Vec::with_capacity(n);
        let mut gain = Vec::with_capacity(n);
        for _ in 0..n {
            x.push(take16(&mut rest)? as i16);
        }
        for _ in 0..n {
            gain.push(take16(&mut rest)? as i16);
        }
        model.other_sat = 0;
        let (q, m, e) = model.rmsnorm_quant(&x, &gain);
        if q.len() != n {
            return Err("rmsnorm length mismatch".to_string());
        }
        for byte in q {
            expect.push(u16::from(byte as u8));
        }
        expect.push(u16::from(m));
        expect.push(u16::from(e));
    }
    let n_sample = take(&mut rest)?;
    for _ in 0..n_sample {
        let n = usize::from(take(&mut rest)?);
        if n == 0 || n > 8 {
            return Err("sample directory vector length is outside 1..=8".to_string());
        }
        let top_k = usize::from(take(&mut rest)?);
        let inv_temp = i32::from(take16(&mut rest)?);
        let lfsr = take16(&mut rest)?;
        let rep = take(&mut rest)? != 0;
        let n_recent = usize::from(take(&mut rest)?);
        if n_recent > 8 {
            return Err("sample directory has more than 8 recent tokens".to_string());
        }
        let mut recent = Vec::with_capacity(n_recent);
        for _ in 0..n_recent {
            recent.push(usize::from(take(&mut rest)?));
        }
        let mut logits = Vec::with_capacity(n);
        for _ in 0..n {
            logits.push(take16(&mut rest)? as i16);
        }
        let (id, state) = model.sample_next(&logits, top_k, inv_temp, lfsr, &recent, rep);
        expect.push(id as u16);
        expect.push(state);
    }
    let n_quant = take(&mut rest)?;
    for _ in 0..n_quant {
        let n = usize::from(take(&mut rest)?);
        if n == 0 || n > 8 {
            return Err("quantize directory vector length is outside 1..=8".to_string());
        }
        let mut vals = Vec::with_capacity(n);
        for _ in 0..n {
            vals.push(take16(&mut rest)? as i16);
        }
        let (q, m, e) = model.quantize_vec_i16(&vals, 11);
        for byte in q {
            expect.push(u16::from(byte as u8));
        }
        expect.push(u16::from(m));
        expect.push(u16::from(e));
    }
    if expect.is_empty() {
        return Err("math directory has no results".to_string());
    }
    for (i, want) in expect.iter().enumerate() {
        let off = 0x0400 + i * 2;
        let got = u16::from_le_bytes([
            *wram.get(off).ok_or("math result is outside WRAM")?,
            *wram.get(off + 1).ok_or("math result is outside WRAM")?,
        ]);
        if got != *want {
            return Err(format!(
                "math result {i}: core ${got:04X}, reference ${want:04X}"
            ));
        }
    }
    let end = 0x0400 + expect.len() * 2;
    if wram[end] != 0 || wram[end + 1] != 0 {
        return Err("math bench wrote a result past the directory".to_string());
    }
    Ok(expect.len())
}

fn push_u32(expect: &mut Vec<u16>, value: u32) {
    expect.push(value as u16);
    expect.push((value >> 16) as u16);
}

fn take(rest: &mut &[u8]) -> Result<u8, String> {
    if rest.is_empty() {
        return Err("math directory truncated".to_string());
    }
    let b = rest[0];
    *rest = &rest[1..];
    Ok(b)
}

fn take16(rest: &mut &[u8]) -> Result<u16, String> {
    let lo = take(rest)?;
    let hi = take(rest)?;
    Ok(u16::from_le_bytes([lo, hi]))
}

fn take32(rest: &mut &[u8]) -> Result<u32, String> {
    let lo = take16(rest)?;
    let hi = take16(rest)?;
    Ok(u32::from(lo) | (u32::from(hi) << 16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn rotates_compare_add_and_indirect_match_integer_arithmetic() {
        let mut rom = vec![0u8; 32 * 1024];
        let prog = [
            0x78, 0x18, 0xFB, // SEI CLC XCE
            0xC2, 0x20, // REP #$20
            0xA9, 0x00, 0x80, // LDA #$8000
            0x38, // SEC
            0x2A, // ROL
            0x8D, 0x00, 0x04, // STA $0400
            0x2A, // ROL
            0x8D, 0x02, 0x04, // STA $0402
            0xB0, 0x05, // BCS
            0xA9, 0x00, 0x00, // LDA #$0000
            0x80, 0x03, // BRA
            0xA9, 0x01, 0x00, // LDA #$0001
            0x8D, 0x04, 0x04, // STA $0404
            0xA9, 0x81, 0xAB, // LDA #$AB81
            0xE2, 0x20, // SEP #$20
            0x38, // SEC
            0x2A, // ROL
            0x8D, 0x06, 0x04, // STA $0406
            0xC2, 0x20, // REP #$20
            0x8D, 0x08, 0x04, // STA $0408
            0xA9, 0x01, 0x00, // LDA #$0001
            0x38, // SEC
            0x6A, // ROR
            0x8D, 0x0A, 0x04, // STA $040A
            0x18, // CLC
            0x6A, // ROR
            0x8D, 0x0C, 0x04, // STA $040C
            0xA9, 0x10, 0x00, // LDA #$0010
            0xC9, 0x10, 0x00, // CMP #$0010
            0x8D, 0x0E, 0x04, // STA $040E
            0xB0, 0x05, 0xA9, 0x00, 0x00, 0x80, 0x03, 0xA9, 0x01, 0x00, 0x8D, 0x10, 0x04, 0xA9,
            0x01, 0x00, // LDA #$0001
            0xC9, 0x02, 0x00, // CMP #$0002
            0xB0, 0x05, 0xA9, 0x00, 0x00, 0x80, 0x03, 0xA9, 0x01, 0x00, 0x8D, 0x12, 0x04,
            0x18, // CLC
            0xA9, 0x01, 0x00, // LDA #$0001
            0x69, 0x02, 0x00, // ADC #$0002
            0x8D, 0x14, 0x04, // STA $0414
            0xA9, 0xFF, 0xFF, // LDA #$FFFF
            0x38, // SEC
            0x69, 0x00, 0x00, // ADC #$0000
            0x8D, 0x16, 0x04, // STA $0416
            0xB0, 0x05, 0xA9, 0x00, 0x00, 0x80, 0x03, 0xA9, 0x01, 0x00, 0x8D, 0x18, 0x04, 0xA9,
            0x05, 0x00, // LDA #$0005
            0x8D, 0x00, 0x02, // STA $0200
            0x18, // CLC
            0xA9, 0x01, 0x00, // LDA #$0001
            0x6D, 0x00, 0x02, // ADC $0200
            0x8D, 0x1A, 0x04, // STA $041A
            0xA9, 0xAB, 0x12, // LDA #$12AB
            0x8D, 0x00, 0x03, // STA $0300
            0xA9, 0x00, 0x03, // LDA #$0300
            0x8D, 0x12, 0x00, // STA $0012
            0xB2, 0x12, // LDA ($12)
            0x8D, 0x1C, 0x04, // STA $041C
            0xA9, 0x02, 0x03, // LDA #$0302
            0x8D, 0x12, 0x00, // STA $0012
            0xA9, 0x5A, 0x00, // LDA #$005A
            0x8D, 0x02, 0x03, // STA $0302
            0xA9, 0xFF, 0xAB, // LDA #$ABFF
            0xE2, 0x20, // SEP #$20
            0xB2, 0x12, // LDA ($12)
            0x8D, 0x1E, 0x04, // STA $041E
            0xC2, 0x20, // REP #$20
            0x8D, 0x20, 0x04, // STA $0420
            0xA9, 0xFF, 0xAB, // LDA #$ABFF
            0xE2, 0x20, // SEP #$20
            0x18, // CLC
            0x69, 0x01, // ADC #$01
            0x8D, 0x22, 0x04, // STA $0422
            0xC2, 0x20, // REP #$20
            0x8D, 0x24, 0x04, // STA $0424
            0xA9, 0x00, 0x10, // LDA #$1000
            0x8D, 0x40, 0x02, // STA $0240
            0xA2, 0x40, // LDX #$40
            0xA9, 0x00, 0x50, // LDA #$5000
            0x38, // SEC
            0xFD, 0x00, 0x02, // SBC $0200,X
            0x8D, 0x26, 0x04, // STA $0426
            0x0D, 0x40, 0x02, // ORA $0240
            0x8D, 0x28, 0x04, // STA $0428
            0x2D, 0x40, 0x02, // AND $0240
            0x8D, 0x2A, 0x04, // STA $042A
            0xE2, 0x20, // SEP #$20
            0xA9, 0x01, // LDA #$01
            0x8D, 0x10, 0x00, // STA $0010
            0x80, 0xFE, // BRA *
        ];
        rom[..prog.len()].copy_from_slice(&prog);
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        let cpu = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        let word = |off: usize| u16::from_le_bytes([cpu.wram[off], cpu.wram[off + 1]]);
        assert_eq!(word(0x0400), 0x0001);
        assert_eq!(word(0x0402), 0x0003);
        assert_eq!(word(0x0404), 0);
        assert_eq!(cpu.wram[0x0406], 0x03);
        assert_eq!(word(0x0408), 0xAB03);
        assert_eq!(word(0x040A), 0x8000);
        assert_eq!(word(0x040C), 0x4000);
        assert_eq!(word(0x040E), 0x0010);
        assert_eq!(word(0x0410), 1);
        assert_eq!(word(0x0412), 0);
        assert_eq!(word(0x0414), 3);
        assert_eq!(word(0x0416), 0);
        assert_eq!(word(0x0418), 1);
        assert_eq!(word(0x041A), 6);
        assert_eq!(word(0x041C), 0x12AB);
        assert_eq!(cpu.wram[0x041E], 0x5A);
        assert_eq!(word(0x0420), 0xAB5A);
        assert_eq!(cpu.wram[0x0422], 0x00);
        assert_eq!(word(0x0424), 0xAB00);
        assert_eq!(word(0x0426), 0x4000);
        assert_eq!(word(0x0428), 0x5000);
        assert_eq!(word(0x042A), 0x1000);
    }

    #[test]
    fn exp_and_rope_bytes_sit_at_the_bench_offsets() {
        let luts = convert::build_luts();
        assert_eq!(u16::from_le_bytes([luts[2048], luts[2049]]), 65535);
        assert_eq!(i16::from_le_bytes([luts[5632], luts[5633]]), 16384);
    }

    #[test]
    fn math_bench_matches_the_integer_reference() {
        let repo = repo_root_from_manifest();
        let msg = check(&repo).unwrap();
        assert!(msg.contains("math-check:"), "{msg}");
        assert!(msg.contains("SwiGLU"), "{msg}");
        assert!(msg.contains("RMSNorm"), "{msg}");
        assert!(msg.contains("sampler"), "{msg}");
    }
}
