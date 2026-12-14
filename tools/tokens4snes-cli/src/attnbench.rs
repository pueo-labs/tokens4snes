//! Assemble the attention bench and check it against the integer reference.
//!
//! The length-8 dot uses the textbook PPU form. That is not a choice of the
//! packed-ROM kernel. One head is walked at positions 1, 50, and 255. The
//! bytes come from the same LFSR on both sides. Clock totals are the host
//! bus model, not a seconds-per-token figure.

use crate::macbench::run_tool;
use std::fs;
use std::path::Path;

use crate::convert;
use crate::cpu::{Cpu, RunOptions};
use crate::ref_model::{HeadIn, attend_head, lfsr16_next, qk_score_q6};
use crate::sfc;

const MARKER: &[u8] = b"TOKENS4SNES-ATTN\0";
const RESULT: usize = 0x1200;
/// 128 KiB WRAM minus the 16 KiB reserve in math.md section 3.
const WRAM_BUDGET: usize = 114_688;
const PACKED_BYTES: usize = 340;
const WORD_BYTES: usize = 660;

pub fn check(repo: &Path) -> Result<String, String> {
    let luts = convert::build_luts();
    let rom = link_bench(repo, &luts, &[])?;
    sfc::inspect(&rom)?;
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if cpu.wram[0x0010] != 1 {
        return Err(format!(
            "attn bench did not finish (fault {})",
            cpu.wram[0x0011]
        ));
    }
    if cpu.wram[0x0011] != 0 {
        return Err("attn bench set the fault flag".to_string());
    }
    let exp = exp_table(&luts);
    let n = check_results(&cpu.wram, &exp)?;
    let controls = mix_image(rom)?;
    let control_cpu = Cpu::run(
        &controls,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    prove_mix(&controls, &control_cpu.wram)?;
    let packed_pos = WRAM_BUDGET / PACKED_BYTES;
    let word_pos = WRAM_BUDGET / WORD_BYTES;
    if packed_pos < 256 || word_pos >= 256 {
        return Err(format!(
            "KV budget changed: packed {packed_pos}, words {word_pos}"
        ));
    }
    Ok(format!(
        "attn-check: {n} kernel results match the integer reference on the 65816 core (textbook qk, one head at positions 1, 50, and 255, SlowROM {} host clocks, bus model only). Separate 256-key width and exponent controls match. Packed int8 holds {packed_pos} positions in the 112 KiB budget. Word KV holds {word_pos} and is not chosen",
        cpu.clocks
    ))
}

fn exp_table(luts: &[u8]) -> Vec<u16> {
    let start = 2048;
    (0..768)
        .map(|i| u16::from_le_bytes([luts[start + 2 * i], luts[start + 2 * i + 1]]))
        .collect()
}

pub(crate) fn linked_rom(repo: &Path) -> Result<Vec<u8>, String> {
    link_bench(repo, &convert::build_luts(), &[])
}

/// Word count at `$1200` once this WRAM matches `attend_head`.
pub(crate) fn prove(_rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    let luts = convert::build_luts();
    check_results(wram, &exp_table(&luts))
}

fn link_bench(repo: &Path, luts: &[u8], defines: &[&str]) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let temp = crate::scratch::Scratch::new("attn")?;
    let scratch = temp.path();
    fs::write(scratch.join("luts.bin"), luts).map_err(|e| format!("write luts: {e}"))?;
    fs::write(
        scratch.join("attn_luts.inc"),
        "luts:\n.incbin \"luts.bin\"\n",
    )
    .map_err(|e| format!("write lut include: {e}"))?;
    let src = repo.join("src/bench_attn.s");
    let obj = scratch.join("bench_attn.o");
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
    let mut args = vec!["--cpu", "65816", "-I", scratch_s, "-I", inc_s, "-o", obj_s];
    for &define in defines {
        args.extend(["-D", define]);
    }
    args.push(src_s);
    run_tool(&ca65, &args)?;
    let link_s = linked.to_str().ok_or("link path is not UTF-8")?;
    run_tool(&ld65, &["-C", &cfg_s, "-o", link_s, obj_s])?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked bench: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked bench ROM is missing the TOKENS4SNES-ATTN marker".to_string());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

const REPLAY_MARKER: &[u8] = b"5A22-CACHE-HEAD\0";

fn replay_image(base: &[u8], head: usize, query: &[u8], records: &[u8]) -> Result<Vec<u8>, String> {
    let count = records.len() / 68;
    if !(1..=256).contains(&count) || records.len() != count * 68 || query.len() != 66 || head >= 8
    {
        return Err("invalid packed attention shape".into());
    }
    let mut rom = base.to_vec();
    let start = rom
        .windows(REPLAY_MARKER.len())
        .position(|w| w == REPLAY_MARKER)
        .ok_or("missing attention replay directory")?
        + REPLAY_MARKER.len();
    let dst = rom
        .get_mut(start..start + 69 + records.len())
        .ok_or("attention fixture outside image")?;
    dst[..2].copy_from_slice(&(count as u16).to_le_bytes());
    dst[2] = head as u8;
    dst[3..69].copy_from_slice(query);
    dst[69..].copy_from_slice(records);
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

fn verify_replay(wram: &[u8], records: &[u8], want: &[i16]) -> Result<(), String> {
    if wram.get(0x10..0x12) != Some(&[1, 0])
        || wram.get(0x18) != Some(&16)
        || wram.get(0x4000..0x4000 + records.len()) != Some(records)
    {
        return Err("attention replay cache or mailbox mismatch".into());
    }
    for (i, &v) in want.iter().enumerate() {
        let actual = word(wram, RESULT + i * 2)? as i16;
        if actual != v {
            return Err(format!("attention lane {i}: got {actual}, expected {v}"));
        }
    }
    Ok(())
}

pub(crate) fn cutoffs(args: &[String]) -> Result<(&'static str, &'static [&'static str]), String> {
    let mode = match args.iter().position(|s| s == "--cutoffs") {
        Some(i) => args.get(i + 1).ok_or("--cutoffs needs a mode")?.as_str(),
        None => "both",
    };
    match mode {
        "both" => Ok(("both", &[])),
        "probability" => Ok(("probability", &["STUDY_GAP_SIXTEEN"])),
        "gap" => Ok(("gap", &["STUDY_ALWAYS_DIVIDE"])),
        "neither" => Ok(("neither", &["STUDY_GAP_SIXTEEN", "STUDY_ALWAYS_DIVIDE"])),
        _ => Err("--cutoffs expects both, probability, gap or neither".into()),
    }
}

pub fn checkpoint(repo: &Path, args: &[String]) -> Result<String, String> {
    let dir = crate::scratch::Scratch::new("attention-replay")?;
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    convert::convert_stock(&model, &tok, dir.path(), false, false)?;
    let tokenizer = crate::ref_model::Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
    let prompt = tokenizer.encode("Once upon a time", true, false);
    let mut model = crate::ref_model::IntTransformer::load(dir.path())?;
    let luts = convert::build_luts();
    let (label, flags) = cutoffs(args)?;
    let mut defines = vec!["CACHE_REPLAY"];
    defines.extend_from_slice(flags);
    let base = link_bench(repo, &luts[..2048 + 768 * 2], &defines)?;
    let mut token = prompt[0];
    let mut lines = Vec::new();
    for pos in 0..256 {
        let logits = model.forward(token, pos);
        if [1, 50, 255].contains(&pos) {
            let [q, _] = model.projection_inputs(token, pos);
            let cache = model.pack_prefix_kv(pos + 1)?;
            let records: Vec<u8> = cache
                .as_chunks::<340>()
                .0
                .iter()
                .flat_map(|r| r[..68].iter().copied())
                .collect();
            let mut clocks = 0;
            for head in 0..8 {
                let rom = replay_image(&base, head, &q.packed_query, &records)?;
                let lanes = &q.attention_mix[head * 8..head * 8 + 8];
                let cpu = Cpu::run(
                    &rom,
                    &RunOptions {
                        fast: false,
                        nmi_at: None,
                        bad_nmi: false,
                    },
                )?;
                verify_replay(&cpu.wram, &records, lanes)
                    .map_err(|e| format!("position {pos} head {head}: {e}"))?;
                clocks += cpu.clocks;
                if args.iter().any(|arg| arg == "--emu") {
                    let mut cores = 0;
                    for &(name, path) in crate::emu::CORES {
                        if !Path::new(path).is_file() {
                            continue;
                        }
                        let run = crate::emu::run_core(
                            Path::new(path),
                            &rom,
                            0x10,
                            1,
                            600,
                            name == "snes9x",
                        )?;
                        if run.wram.is_empty() {
                            continue;
                        }
                        verify_replay(&run.wram, &records, lanes)
                            .map_err(|e| format!("{name} position {pos} head {head}: {e}"))?;
                        cores += 1;
                    }
                    if cores < 2 {
                        return Err("need two independent WRAM receipts".into());
                    }
                }
            }
            if args.iter().any(|s| s == "--cutoffs") {
                lines.push(format!(
                    "cutoffs {label}, position {pos}: {clocks} host bus-model clocks across eight matched scalar-head ROMs including setup"
                ));
            }
            lines.push(format!("position {pos}, token {token}: {} resident records, 8 heads and 64 mixed Q11 words match",pos+1));
        }
        token = prompt
            .get(pos + 1)
            .copied()
            .unwrap_or_else(|| model.sample_next(&logits, 1, 16, 0, &[], false).0);
    }
    Ok(lines.join("\n"))
}

fn word(wram: &[u8], off: usize) -> Result<u16, String> {
    let lo = *wram.get(off).ok_or("attn result is outside WRAM")?;
    let hi = *wram.get(off + 1).ok_or("attn result is outside WRAM")?;
    Ok(u16::from_le_bytes([lo, hi]))
}

fn check_results(wram: &[u8], exp: &[u16]) -> Result<usize, String> {
    let mut expect = Vec::new();
    expect.extend(fixed_row(&[127; 8], &[127; 8]));
    let mut q = [0_i8; 8];
    let mut k = [0_i8; 8];
    q[0] = 1;
    k[0] = 1;
    expect.extend(fixed_row(&q, &k));
    for pos in [1_usize, 50, 255] {
        let head = synth_head(pos);
        let out = attend_head(
            &HeadIn {
                q: &head.q,
                mq: head.mq,
                eq: head.eq,
                keys: &head.keys,
                mk: &head.mk,
                ek: &head.ek,
                vals: &head.vals,
                mv: &head.mv,
                ev: &head.ev,
            },
            exp,
        );
        for lane in out {
            expect.push(lane as u16);
        }
    }
    for (i, want) in expect.iter().enumerate() {
        let got = word(wram, RESULT + 2 * i)?;
        if got != *want {
            return Err(format!(
                "attn result {i}: core ${got:04X}, reference ${want:04X}"
            ));
        }
    }
    let cursor = usize::from(wram[0x0018]);
    if cursor != expect.len() * 2 {
        return Err(format!(
            "attn cursor {cursor} does not match {} result bytes",
            expect.len() * 2
        ));
    }
    Ok(expect.len())
}

fn mix_image(mut rom: Vec<u8>) -> Result<Vec<u8>, String> {
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing attention marker")?;
    rom[at + MARKER.len()] = 1;
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

pub(crate) fn linked_mix(repo: &Path) -> Result<Vec<u8>, String> {
    mix_image(linked_rom(repo)?)
}

pub(crate) fn prove_mix(_rom: &[u8], wram: &[u8]) -> Result<usize, String> {
    if wram.get(0x10..0x12) != Some(&[1, 0]) || wram.get(0x18) != Some(&32) {
        return Err("AV control failed to finish both rows".into());
    }
    let mut expect = Vec::new();
    expect.extend([130; 8]);
    expect.extend([24_257; 8]);
    let acc = i32::from_le_bytes(
        wram.get(0x1400..0x1404)
            .ok_or("missing AV accumulator")?
            .try_into()
            .unwrap(),
    );
    if acc != 48_514 {
        return Err(format!("AV width witness: accumulator {acc}"));
    }
    for (i, want) in expect.iter().enumerate() {
        if word(wram, RESULT + 2 * i)? != *want {
            return Err(format!("AV control word {i} disagrees with {want}"));
        }
    }
    Ok(expect.len())
}

fn fixed_row(q: &[i8], k: &[i8]) -> [u16; 3] {
    let mut dot = 0_i64;
    for d in 0..8 {
        dot += i64::from(q[d]) * i64::from(k[d]);
    }
    let mut sat = 0_usize;
    let score = qk_score_q6(dot, 128, 8, 128, 8, &mut sat) as u16;
    let bits = dot as u32;
    [bits as u16, (bits >> 16) as u16, score]
}

struct SynthHead {
    q: [i8; 8],
    mq: u8,
    eq: u8,
    keys: Vec<[i8; 8]>,
    mk: Vec<u8>,
    ek: Vec<u8>,
    vals: Vec<[i8; 8]>,
    mv: Vec<u8>,
    ev: Vec<u8>,
}

fn lfsr_byte(state: &mut u16) -> u8 {
    *state = lfsr16_next(*state);
    *state as u8
}

fn exp_byte(state: &mut u16) -> u8 {
    (lfsr_byte(state) & 7) + 6
}

/// Same stream the ROM consumes. Each head starts from LFSR state 0.
fn synth_head(pos: usize) -> SynthHead {
    let mut state = 0_u16;
    let mut q = [0_i8; 8];
    for b in &mut q {
        *b = lfsr_byte(&mut state) as i8;
    }
    let mq = lfsr_byte(&mut state);
    let eq = exp_byte(&mut state);
    let n = pos + 1;
    let mut keys = Vec::with_capacity(n);
    let mut mk = Vec::with_capacity(n);
    let mut ek = Vec::with_capacity(n);
    let mut vals = Vec::with_capacity(n);
    let mut mv = Vec::with_capacity(n);
    let mut ev = Vec::with_capacity(n);
    for _ in 0..n {
        let mut key = [0_i8; 8];
        for b in &mut key {
            *b = lfsr_byte(&mut state) as i8;
        }
        keys.push(key);
        mk.push(lfsr_byte(&mut state));
        ek.push(exp_byte(&mut state));
        let mut val = [0_i8; 8];
        for b in &mut val {
            *b = lfsr_byte(&mut state) as i8;
        }
        vals.push(val);
        mv.push(lfsr_byte(&mut state));
        ev.push(exp_byte(&mut state));
    }
    SynthHead {
        q,
        mq,
        eq,
        keys,
        mk,
        ek,
        vals,
        mv,
        ev,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rombuild::repo_root_from_manifest;

    #[test]
    fn fixed_rows_and_the_wram_budget() {
        let mut sat = 0_usize;
        assert_eq!(qk_score_q6(8 * 127 * 127, 128, 8, 128, 8, &mut sat), 32767);
        assert_eq!(qk_score_q6(1, 128, 8, 128, 8, &mut sat), 6);
        assert_eq!(qk_score_q6(40, 0, 8, 128, 8, &mut sat), 0);
        assert_eq!(crate::ref_model::av_pw(10, 0, 8, 6), 0);
        assert_eq!(crate::ref_model::av_pw(10, 20, 30, 6), 0);
        assert_eq!(WRAM_BUDGET / PACKED_BYTES, 337);
        assert_eq!(WRAM_BUDGET / WORD_BYTES, 173);
        const {
            assert!(256 * PACKED_BYTES <= WRAM_BUDGET);
            assert!(256 * WORD_BYTES > WRAM_BUDGET);
        }
    }

    #[test]
    fn native_attention_rounds_wide_scores_on_both_sides_of_half() {
        let luts = convert::build_luts();
        let base = link_bench(&repo_root_from_manifest(), &luts[..2048 + 768 * 2], &["CACHE_REPLAY"]).unwrap();
        // m_q=128 and m_k=181 give m_sc=64. With q[0]=64, each
        // nonzero key contributes k[0] * 4096 before the Q6 shift.
        for (eq, ek, half) in [(15u8, 14u8, 8i8), (15, 15, 16), (15, 16, 32), (15, 17, 64), (23, 23, 64)] {
            let mut query = [0u8; 66];
            query[0] = 64;
            query[64] = 128;
            query[65] = eq;
            let keys = [half - 1, half, half + 1, 1 - half, -half, -half - 1];
            let mut records = vec![0; 68 * keys.len()];
            for (slot, k) in records.as_chunks_mut::<68>().0.iter_mut().zip(keys) {
                slot[0] = k as u8;
                slot[32] = 181;
                slot[33] = ek;
                slot[66] = 128;
                slot[67] = 11;
            }
            let rom = replay_image(&base, 0, &query, &records).unwrap();
            let cpu = Cpu::run(&rom, &RunOptions { fast: false, nmi_at: None, bad_nmi: false }).unwrap();
            verify_replay(&cpu.wram, &records, &[0; 8]).unwrap();
            let shift = eq + ek - 13;
            for (i, k) in keys.into_iter().enumerate() {
                let expected = if shift == 33 { 0 } else { [0, 1, 1, 0, -1, -1][i] };
                let score = qk_score_q6(64 * i64::from(k), 128, eq, 181, ek, &mut 0);
                assert_eq!(score, expected, "reference shift {shift}, k={k}");
                let actual = word(&cpu.wram, 0x0200 + 2 * i).unwrap() as i16;
                assert_eq!(actual, expected, "native shift {shift}, k={k}");
            }
        }
    }

    #[test]
    fn replay_reads_last_slot_and_the_selected_head_pair() {
        let luts = convert::build_luts();
        let base = link_bench(&repo_root_from_manifest(), &luts[..2048 + 768 * 2], &["CACHE_REPLAY"]).unwrap();
        let mut query = [0u8; 66];
        query[64] = 128;
        query[65] = 10;
        let mut records = vec![0; 68 * 256];
        // Only the last slot has a nonzero V scale. Give its four KV heads
        // different lane values so a wrong GQA head or stride is observable.
        let slot = &mut records[255 * 68..];
        slot[66] = 255;
        slot[67] = 6;
        for (lane, b) in slot[34..66].iter_mut().enumerate() {
            *b = (lane + 1) as u8;
        }
        for h in 0..8 {
            let rom = replay_image(&base, h, &query, &records).unwrap();
            let cpu = Cpu::run(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )
            .unwrap();
            // Uniform scores over 256 slots round to probability 1.
            let want: Vec<_> = (0..8).map(|i| ((1 + h / 2 * 8 + i) * 32) as i16).collect();
            verify_replay(&cpu.wram, &records, &want).unwrap();
            let mut damaged = cpu.wram;
            damaged[RESULT + 14] ^= 1;
            assert!(verify_replay(&damaged, &records, &want).is_err());
        }
        assert!(replay_image(&base, 8, &query, &records).is_err());
    }
    #[test]
    fn attn_bench_matches_the_integer_reference() {
        let repo = repo_root_from_manifest();
        let msg = check(&repo).unwrap();
        assert!(msg.contains("attn-check:"), "{msg}");
        assert!(msg.contains("positions 1, 50, and 255"), "{msg}");
        assert!(msg.contains("bus model only"), "{msg}");
    }
}

#[cfg(test)]
mod arithmetic_controls {
    use super::*;
    use crate::ref_model::{av_pw, softmax_u8_lut};

    #[test]
    fn exhaustive_byte_weights_keep_halfway_products() {
        for gap in 0..32 {
            let divisor = 256_u64 << gap;
            for p in 0..=255 {
                for m in 0..=255 {
                    let product = p * m;
                    let quotient = product / divisor;
                    let round_up = 2 * (product % divisor) >= divisor;
                    let want = quotient + u64::from(round_up);
                    let got = av_pw(p as i64, m as u8, gap, 0);
                    assert_eq!(got, want as i64);
                    assert_eq!(got == 0, 2 * product < divisor);
                    if gap >= 9 {
                        assert_eq!(got, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_probability_cutoff_matches_division_at_odd_and_even_boundaries() {
        for w in 0..=u16::MAX {
            let product = u32::from(w) * 255;
            let halfway = product * 2;
            for z in [halfway.saturating_sub(1), halfway, halfway + 1, 256 * 65535] {
                if z == 0 { continue; }
                let numerator = product + z / 2;
                assert_eq!(numerator < z, halfway < z);
                assert_eq!(numerator < z, numerator / z == 0);
            }
        }
    }

    #[test]
    fn quantized_attention_controls_match_converter_lut() {
        let exp = exp_table(&convert::build_luts());
        assert_eq!((exp[0], exp[354]), (65_535, 260));
        assert_eq!(softmax_u8_lut(&[0, 768], &exp), [0, 255]);
        assert_eq!(av_pw(255, 130, 11, 10) * 2, 130);
        assert_eq!(av_pw(255, 130, 11, 11), 129);
        let mut scores = [-354; 256];
        scores[0] = 0;
        let p = softmax_u8_lut(&scores, &exp);
        assert_eq!(p[0], 127);
        assert!(p[1..].iter().all(|&v| v == 1));
        let sum: i64 = p
            .into_iter()
            .map(|v| av_pw(i64::from(v), 255, 12, 12) * 127)
            .sum();
        assert_eq!(sum, 48_514);
        assert_eq!(sum / 2, 24_257);
    }
}
