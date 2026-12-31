//! Cartridge probes for checkpoint projections and the complete first position.
use crate::midnight::Language;
use crate::{
    audit::find_tool,
    convert,
    cpu::{Cpu, RunOptions},
    emu, flag_path, layout, mac,
    macbench::run_tool,
    ref_model::IntTransformer,
    scratch::Scratch,
    sfc,
};
use std::{fs, path::Path};

#[path = "scene_words.rs"]
mod scene_words;
#[path = "club_live.rs"]
pub(crate) mod club_live;
#[path = "turtle_live.rs"]
pub(crate) mod turtle_live;
#[path = "notice_live.rs"]
pub(crate) mod notice_live;
#[path = "comet_live.rs"]
pub(crate) mod comet_live;
#[path = "museum_live.rs"]
pub(crate) mod museum_live;

const MARKER: &[u8] = b"TOKENS4SNES-PROJECTIONS\0";

#[derive(Clone, Copy, PartialEq)]
enum Kernel {
    Textbook,
    Word,
    Chain,
}

pub fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let temp = Scratch::new("projection")?;
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    convert::convert_stock(&model, &tok, temp.path(), false, false)?;
    let mut reference = IntTransformer::load(temp.path())?;
    let pos = if let Some(i) = args.iter().position(|a| a == "--position") {
        args.get(i + 1)
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&p| p < 256)
            .ok_or("--position expects a lineage position from 0 through 255")?
    } else {
        0
    };
    let tokenizer = crate::ref_model::Tokenizer::load(&temp.path().join("tokenizer.bin"))?;
    let prompt = tokenizer.encode("Once upon a time", true, false);
    let mut token = prompt[0];
    for i in 0..pos {
        let logits = reference.forward(token, i);
        token = if i + 1 < prompt.len() {
            prompt[i + 1]
        } else {
            reference.sample_next(&logits, 1, 16, 0xACE1, &[], false).0
        };
    }
    let [xq, x2] = reference.projection_inputs(token, pos);
    let mut embedding_sat = 0;
    let embedding = reference.emb.embedding_q11(token, &mut embedding_sat);
    let layer = &reference.layers[0];
    let matrices = [
        (&layer.wq.w[..], &xq.bytes[..]),
        (&layer.w2.w[..], &x2.bytes[..]),
    ];
    let mut lines = Vec::new();
    let timed = args.iter().any(|arg| arg == "--timing");
    let phase = if let Some(i) = args.iter().position(|a| a == "--phase") {
        if !timed {
            return Err("--phase requires --timing".into());
        }
        Some(
            args.get(i + 1)
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|&n| n > 0 && n <= 4096)
                .ok_or("--phase expects 1 through 4096 delay iterations")?,
        )
    } else {
        None
    };
    let requested = args.iter().position(|a| a == "--kernel");
    let kernel = match requested.map(|i| args.get(i + 1).map(String::as_str)) {
        None | Some(Some("textbook")) => Kernel::Textbook,
        Some(Some("word")) => Kernel::Word,
        Some(Some("chain")) => Kernel::Chain,
        _ => return Err("--kernel requires textbook, word or chain".into()),
    };
    let direct_page = args.iter().position(|v| v == "--direct-page");
    let wram_dp = match direct_page.map(|i| args.get(i + 1).map(String::as_str)) {
        None | Some(Some("ppu")) => false,
        Some(Some("wram")) => true,
        _ => return Err("--direct-page requires ppu or wram".into()),
    };
    let display = args.iter().any(|v| v == "--display");
    if display && !timed {
        return Err("--display requires --timing".into());
    }
    let from_token = args.iter().any(|arg| arg == "--from-token");
    let scaled = from_token || args.iter().any(|arg| arg == "--scaled");
    let caller_state = args.iter().any(|arg| arg == "--caller-state");
    let packed = if scaled || args.iter().any(|a| a == "--banked") {
        if kernel == Kernel::Word {
            return Err("word weights exceed the compact allocation".into());
        }
        Some(layout::from_tables(temp.path())?)
    } else {
        None
    };
    if caller_state && (!timed || packed.is_none() || from_token) {
        return Err("--caller-state requires --timing and --banked or --scaled, with host projection inputs".into());
    }
    for fast in [false, true] {
        let (rom, sums) = build(
            repo,
            temp.path(),
            &Build {
                fast,
                wram_dp,
                caller_state,
                from_token,
                display,
                timed,
                phase,
                kernel,
                packed: packed.as_ref(),
                token,
                position: pos,
                scales: scaled.then_some([xq.scale, x2.scale]),
            },
            matrices,
        )?;
        let opts = RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        };
        let cpu = if let Some(pack) = &packed {
            let traced = Cpu::run_traced(&rom, &opts)?;
            check_banks(
                &traced,
                pack,
                fast,
                scaled,
                from_token,
                from_token && pos == 0,
            )?;
            if scaled {
                check_embedding_reads(&traced, pack, fast, token)?;
            }
            traced
        } else {
            Cpu::run(&rom, &opts)?
        };
        compare(&cpu.wram, &sums)?;
        if caller_state {
            check_caller(&cpu.wram)?;
        }
        let verify_scale = |wram: &[u8]| -> Result<(), String> {
            if from_token {
                compare_norm(wram, &xq.bytes, xq.scale)?;
                compare_kv(wram, &xq.keys, &xq.values, xq.kv_saturation)?;
                compare_rope(wram, &xq.rotated_q, &xq.rotated_k, xq.rope_saturation)?;
                compare_packed(wram, &xq.packed_query, &xq.packed_kv)?;
                if pos == 0 {
                    compare_ff(wram, &x2)?;
                    compare_bos(
                        wram,
                        [&xq.attention_mix, &xq.wo, &xq.post_attention],
                        xq.attention_clamps,
                    )?;
                }
            }
            if scaled {
                compare_embedding(wram, &embedding, embedding_sat)?;
                compare_scaled(wram, &xq.output, &x2.output, xq.saturated + x2.saturated)?;
            }
            Ok(())
        };
        verify_scale(&cpu.wram)?;
        let mode = if fast { "FastROM" } else { "SlowROM" };
        lines.push(format!(
            "{mode} {}: 128 raw projection sums match the Rust reference at position {pos}, token {token}",
            sfc::sha256_hex(&rom)
        ));
        if from_token {
            lines.push(format!("{mode}: all 64 RMSNorm bytes and both scale bytes match; all 32 keys, 32 values, 96 rotated Q/K words and packed query/KV bytes match from the same cartridge input"));
        }
        if from_token && pos == 0 {
            lines.push(format!("{mode}: BOS layer zero matches through attention, W1, W3, SwiGLU, W2 and the final residual. The cartridge receives only the token ID"));
        }
        if timed || args.iter().any(|arg| arg == "--emu") {
            let mut matches = 0;
            for (name, path) in emu::installed_cores() {
                let run = emu::run_core(&path, &rom, 0x10, 1, 600, name == "snes9x")?;
                if run.wram.is_empty() {
                    continue;
                }
                if display {
                    emu::projection_backdrop(
                        run.frame.as_ref().ok_or("missing projection framebuffer")?,
                    )?;
                }
                compare(&run.wram, &sums).map_err(|e| format!("{name} {mode}: {e}"))?;
                verify_scale(&run.wram)?;
                if caller_state {
                    check_caller(&run.wram)?;
                    lines.push(format!("{name} {mode}: Wq and W2 each returned D=$0200 and DBR=$81"));
                }
                if scaled {
                    lines.push(format!("{name} {mode}: 64 embedding words, 128 rescaled outputs and saturation counts match the full forward pass"));
                }
                if timed {
                    let marks = run.wram.get(0x30..0x4c).ok_or("missing projection marks")?;
                    let first = Stamp::decode(&marks[..7])?;
                    let last = Stamp::decode(&marks[14..21])?;
                    // Scaling (when enabled) runs after the last matrix mark.
                    // Keep the frame witness running until the done mailbox.
                    let final_nmi = u16::from_le_bytes([run.wram[0x20], run.wram[0x21]]);
                    if first.nmi != 0
                        || last.nmi > final_nmi
                        || u32::from(final_nmi).abs_diff(run.frames) > 1
                    {
                        return Err(format!(
                            "projection NMI count {} disagrees with {} emulator frames",
                            final_nmi, run.frames
                        ));
                    }
                    for (label, start, end) in [
                        (
                            if from_token {
                                "embedding+RMSNorm+Wq"
                            } else {
                                "Wq"
                            },
                            0,
                            7,
                        ),
                        (
                            if from_token && pos == 0 {
                                "K/V, attention and feed-forward"
                            } else {
                                "W2"
                            },
                            if caller_state { 21 } else { 7 },
                            14,
                        ),
                    ] {
                        let a = Stamp::decode(&marks[start..start + 7])?;
                        let b = Stamp::decode(&marks[end..end + 7])?;
                        let span = a.span(&b, run.frames)?;
                        lines.push(format!("{name} {mode} {label}: {a:?} to {b:?}, elapsed scanline boundaries {span}"));
                    }
                }
                matches += 1;
                lines.push(format!("{name} {mode}: all 128 sums match"));
            }
            if matches < 2 {
                return Err(format!(
                    "only {matches} independent cores returned projection results"
                ));
            }
        }
    }
    Ok(lines.join("\n"))
}

fn check_banks(
    cpu: &Cpu,
    pack: &layout::Packed,
    fast: bool,
    scaled: bool,
    from_token: bool,
    bos: bool,
) -> Result<(), String> {
    let mirror = if fast { 0x80 } else { 0 };
    let mut reads = cpu.rom_reads.iter().filter(|r| r.op == 0xbd);
    let mut tensors = vec![("l0_wq", 64, 64)];
    if !bos {
        tensors.push(("l0_w2", 64, 172));
    }
    if from_token {
        tensors.extend([("l0_wk", 32, 64), ("l0_wv", 32, 64)]);
    }
    for &(name, rows, width) in &tensors {
        let len = rows * width;
        let key = format!("{name} weights");
        let base = *pack.offsets.get(&key).ok_or("missing weight range")?;
        for off in base..base + len {
            let read = reads.next().ok_or("missing indexed weight read")?;
            let bank = mirror + (off / 32768) as u8;
            let addr = 0x8000 + (off % 32768) as u16;
            if (read.op_bank, read.bank, read.addr) != (mirror, bank, addr) {
                return Err(format!(
                    "{key}: expected data at ${bank:02X}:${addr:04X}, got {read:?}"
                ));
            }
        }
    }
    if scaled {
        for &(name, rows, _) in &tensors {
            let key = format!("{name} scales");
            let base = pack.offsets[&key];
            for i in 0..rows {
                for offset in [base + i, base + rows + i] {
                    let r = reads.next().ok_or("missing scale read")?;
                    if (r.op_bank, r.bank, r.addr)
                        != (
                            mirror,
                            mirror + (offset / 32768) as u8,
                            0x8000 + (offset % 32768) as u16,
                        )
                    {
                        return Err(format!("wrong {key} read {r:?}"));
                    }
                }
            }
        }
    }
    if bos {
        for (name, rows, width) in [
            ("l0_wo", 64, 64),
            ("l0_w1", 172, 64),
            ("l0_w3", 172, 64),
            ("l0_w2", 64, 172),
        ] {
            let weights = pack.offsets[&format!("{name} weights")];
            let scales = pack.offsets[&format!("{name} scales")];
            let offsets = (weights..weights + rows * width)
                .chain((0..rows).flat_map(|i| [scales + i, scales + rows + i]));
            for off in offsets {
                let r = reads
                    .next()
                    .ok_or_else(|| format!("missing {name} ROM read"))?;
                if (r.op_bank, r.bank, r.addr)
                    != (
                        mirror,
                        mirror + (off / 32768) as u8,
                        0x8000 + (off % 32768) as u16,
                    )
                {
                    return Err(format!("wrong {name} ROM read"));
                }
            }
        }
    }
    if reads.next().is_some() {
        return Err("extra indexed weight read".into());
    }
    Ok(())
}

fn check_embedding_reads(
    cpu: &Cpu,
    pack: &layout::Packed,
    fast: bool,
    token: usize,
) -> Result<(), String> {
    let mirror = if fast { 128 } else { 0 };
    let base = pack.offsets["emb weights"] + 64 * token;
    let scale = pack.offsets["emb scales"] + token;
    let expected = [scale, scale + 512]
        .into_iter()
        .chain(base..base + 64)
        .map(|offset| {
            (
                mirror,
                mirror + (offset / 32768) as u8,
                0x8000 + (offset % 32768) as u16,
            )
        });
    let reads = cpu
        .rom_reads
        .iter()
        .filter(|r| r.op == 0xb9 && r.bank != mirror)
        .filter(|r| {
            let offset = usize::from(r.bank & 0x7f) * 32768 + usize::from(r.addr & 0x7fff);
            ![
                ("norms", convert::NORM_BYTES),
                ("lookup tables", convert::LUT_BYTES),
            ]
            .iter()
            .any(|&(key, len)| (pack.offsets[key]..pack.offsets[key] + len).contains(&offset))
        })
        .map(|r| (r.op_bank, r.bank, r.addr));
    if !reads.eq(expected) {
        return Err(format!("wrong indexed embedding reads for token {token}"));
    }
    Ok(())
}

// A frame serial referenced to line zero, derived from the VBlank NMI.
#[derive(Debug)]
struct Stamp {
    nmi: u16,
    h: u16,
    v: u16,
    field: u8,
}

impl Stamp {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (h, v) = emu::hv_counters(&bytes[2..6]).ok_or("invalid NTSC projection counters")?;
        if bytes[6] & 0x10 != 0 {
            return Err("projection timing requires NTSC".into());
        }
        if matches!(v, 0 | 224 | 225 | 261) {
            return Err(format!(
                "projection latch at ambiguous field or VBlank edge H{h} V{v}"
            ));
        }
        Ok(Self {
            nmi: u16::from_le_bytes([bytes[0], bytes[1]]),
            h,
            v,
            field: bytes[6] >> 7,
        })
    }

    fn span(&self, end: &Self, max_frames: u32) -> Result<u32, String> {
        let serial = |s: &Self| i32::from(s.nmi) + i32::from(s.v < 225);
        let frames = u32::try_from(serial(end) - serial(self))
            .map_err(|_| "projection frame counter went backwards")?;
        if frames > max_frames || u32::from(self.field ^ end.field) != frames % 2 {
            return Err(format!("frame and field disagree: {self:?} to {end:?}"));
        }
        let lines = (frames * 262 + u32::from(end.v))
            .checked_sub(u32::from(self.v))
            .ok_or("projection latch went backwards")?;
        if lines == 0 && self.h >= end.h {
            return Err("projection interval is empty or reversed".into());
        }
        Ok(lines)
    }
}

fn check_caller(wram: &[u8]) -> Result<(), String> {
    if wram.get(0x60..0x66) != Some(&[0, 2, 0x81, 0, 2, 0x81]) {
        return Err("matrix call failed to restore caller D/DBR".into());
    }
    Ok(())
}

struct Build<'a> {
    caller_state: bool,
    from_token: bool,
    display: bool,
    wram_dp: bool,
    fast: bool,
    timed: bool,
    phase: Option<u16>,
    kernel: Kernel,
    packed: Option<&'a layout::Packed>,
    token: usize,
    position: usize,
    scales: Option<[(u8, u8); 2]>,
}

fn assemble(
    repo: &Path,
    scratch: &Path,
    options: &Build<'_>,
    layer: Option<usize>,
    tools_only: bool,
    positions: u16,
    startup: Startup,
) -> Result<Vec<u8>, String> {
    let Build {
        from_token,
        display,
        wram_dp,
        caller_state,
        fast,
        timed,
        phase,
        kernel,
        packed,
        scales,
        token,
        position,
    } = *options;
    let ca = find_tool("ca65")?;
    let ld = find_tool("ld65")?;
    let src = repo.join("src/bench_projection.s");
    let inc = repo.join("src");
    let cfg = repo.join("cfg/lorom32.cfg");
    let obj = scratch.join("projection.o");
    let out = scratch.join("projection.sfc");
    fn path(p: &Path) -> Result<&str, String> {
        p.to_str()
            .ok_or_else(|| "projection path is not UTF-8".to_string())
    }
    let mut args = vec!["--cpu", "65816", "-I", path(&inc)?, "-o", path(&obj)?];
    if let Startup::Station(policy) = startup {
        args.extend(["-D", "STATION_PLAY", "-D", policy.define()]);
    }
    if matches!(startup, Startup::PadPhrases | Startup::Station(_)) {
        if layer == Some(0) { args.extend(["-D", "ACTION_INPUT"]); }
        if layer == Some(4) { args.extend(["-D", "ACTION_UI"]); }
    }
    if matches!(startup, Startup::Phrases | Startup::PadPhrases) && layer == Some(4) {
        args.extend(["-D", "SCORE_PHRASES"]);
    }
    let chat_limit=chat_check::limit_define(positions);
    if matches!(startup, Startup::Chat { quick: true, .. }) && layer == Some(0) {
        args.extend(["-D","CHAT_QUICK"]);
    }
    if matches!(startup, Startup::Chat { cast: true, .. }) && layer == Some(0) {
        args.extend(["-D", "CHAT_CAST"]);
    }
    if matches!(startup, Startup::Chat { .. }) && matches!(layer, Some(0 | 4)) {
        args.extend(["-D", "CHAT_V1","-D",&chat_limit]);
    }
    if matches!(startup, Startup::Keyboard(_) | Startup::Chat { .. }) {
        if matches!(layer, Some(0 | 4)) { args.extend(["-D", "TERMINAL_SETTINGS"]); }
        if positions >= WIDE_DRAFT_POSITIONS { args.extend(["-D", "WIDE_DRAFT"]); }
        args.extend(["-D", "INSPECT_CACHE"]);
    }
    if matches!(startup, Startup::Keyboard(_) | Startup::Chat { .. } | Startup::PadPhrases | Startup::Station(_) | Startup::Night(..)) {
        args.extend(["-D", "KEYBOARD_MODEL"]);
    }
    if let Startup::Night(_, flags, _) | Startup::CacheReplay(flags) = startup {
        for &flag in flags { args.extend(["-D", flag]); }
    }
    if matches!(startup, Startup::Night(_, _, true)) { args.extend(["-D", "COLD_RELAY_PREFIX"]); }
    if matches!(startup, Startup::Night(..)) {
        if layer == Some(0) { args.extend(["-D", "NIGHT_ENTRY"]); }
        if layer == Some(4) { args.extend(["-D", "NIGHT_OUTPUT"]); }
    }
    if matches!(startup, Startup::Keyboard(_) | Startup::Chat { .. } | Startup::PadPhrases | Startup::Station(_)) && layer == Some(0) {
        args.extend(["-D", "TERMINAL_INPUT"]);
    }
    if !matches!(startup, Startup::Cold | Startup::CacheReplay(_) | Startup::Dry) && layer == Some(4) {
        args.extend(["-D", "SKIP_PROMPT_LOGITS"]);
    }
    if matches!(startup, Startup::Keyboard(_) | Startup::Chat { .. }) && layer == Some(4) {
        args.extend(["-D", "TERMINAL_OUTPUT"]);
    }
    if matches!(startup, Startup::Keyboard(true) | Startup::Dry) {
        if layer == Some(0) { args.extend(["-D", "DRY_HISTORY"]); }
        if layer == Some(4) { args.extend(["-D", "DRY_OUTPUT"]); }
    }
    if tools_only {
        args.extend(["-D", "TOOL_ONLY"]);
    }
    if fast {
        args.extend(["-D", "FASTPATH"]);
    }
    if from_token {
        args.extend(["-D", "FROM_TOKEN"]);
    }
    if display {
        args.extend(["-D", "DISPLAY"]);
    }
    if caller_state {
        args.extend(["-D", "CALLER_STATE"]);
    }
    if wram_dp {
        args.extend(["-D", "WRAM_DP"]);
    }
    if timed {
        args.extend(["-D", "TIMED"]);
    }
    match kernel {
        Kernel::Textbook => {}
        Kernel::Word => args.extend(["-D", "WORDMAC"]),
        Kernel::Chain => args.extend(["-D", "CHAIN"]),
    }
    let delay = phase.map(|n| format!("START_DELAY={n}"));
    if let Some(ref def) = delay {
        args.extend(["-D", def]);
    }
    let mut bank_defs = Vec::new();
    if let Startup::Resident(len) | Startup::Night(len, _, _) = startup && layer == Some(0) {
        bank_defs.push(format!("PREFIX_LENGTH={len}"));
    }
    let layer_key = |key: &str| key.replacen("l0_", &format!("l{}_", layer.unwrap_or(0)), 1);
    if positions > 1 {
        bank_defs.extend([
            "SEQUENCE".into(),
            "CACHE_REPLAY".into(),
            format!("SEQ_COUNT={positions}"),
        ]);
    }
    if tools_only {
        bank_defs.push(format!(
            "TOOL_BANK={}",
            FIRST_CODE_BANKS[4] + if fast { 128 } else { 0 }
        ));
    }
    if let Some(n) = layer {
        bank_defs.push(format!("FIRST_LAYER={n}"));
        if let Some(next) = FIRST_CODE_BANKS.get(n + 1) {
            bank_defs.push(format!("NEXT_BANK={}", next + if fast { 128 } else { 0 }));
        }
    }
    if let Some(pack) = packed {
        bank_defs.push("BANKED".to_string());
        for (name, key) in [
            ("WQ", "l0_wq weights"),
            ("W2", "l0_w2 weights"),
            ("WK", "l0_wk weights"),
            ("WV", "l0_wv weights"),
            ("WO", "l0_wo weights"),
            ("W1", "l0_w1 weights"),
            ("W3", "l0_w3 weights"),
        ] {
            let key = layer_key(key);
            let off = *pack.offsets.get(&key).ok_or("missing packed projection")?;
            bank_defs.push(format!(
                "{name}_BANK={}",
                off / 32768 + if fast { 128 } else { 0 }
            ));
            bank_defs.push(format!("{name}_ADDR={}", 32768 + off % 32768));
        }
    }
    if let Some([q, f]) = scales {
        let pack = packed.ok_or("rescale requires the scale bank")?;
        if token >= 512 {
            return Err("embedding token outside vocabulary".into());
        }
        if position >= 256 {
            return Err("position exceeds stock context".into());
        }
        if from_token && position == 0 {
            bank_defs.push("BOS_LAYER".into());
        }
        bank_defs.push(format!("TOKEN_POSITION={position}"));
        bank_defs.push(format!("INPUT_TOKEN={token}"));
        bank_defs.push("SCALED".into());
        for (key, tag) in [
            ("l0_wq scales", "SQ"),
            ("l0_w2 scales", "S2"),
            ("l0_wk scales", "SK"),
            ("l0_wv scales", "SV"),
            ("l0_wo scales", "SO"),
            ("l0_w1 scales", "S1"),
            ("l0_w3 scales", "S3"),
            ("emb weights", "EW"),
            ("emb scales", "ES"),
            ("norms", "NG"),
            ("lookup tables", "NL"),
        ] {
            let offset = pack.offsets[&layer_key(key)]
                + if tag == "NG" {
                    layer.unwrap_or(0) * 256
                } else {
                    0
                };
            bank_defs.push(format!(
                "{tag}_BANK={}",
                offset / 32768 + if fast { 128 } else { 0 }
            ));
            bank_defs.push(format!("{tag}_ADDR={}", 0x8000 + offset % 32768));
        }
        if !from_token {
            bank_defs.extend([format!("Q_M={}", q.0), format!("Q_E={}", q.1)]);
        }
        bank_defs.extend([format!("F_M={}", f.0), format!("F_E={}", f.1)]);
    }
    for def in &bank_defs {
        args.extend(["-D", def]);
    }
    args.push(path(&src)?);
    run_tool(&ca, &args)?;
    run_tool(&ld, &["-C", path(&cfg)?, "-o", path(&out)?, path(&obj)?])?;
    fs::read(out).map_err(|e| e.to_string())
}

fn build(
    repo: &Path,
    scratch: &Path,
    options: &Build<'_>,
    matrices: [(&[i8], &[i8]); 2],
) -> Result<(Vec<u8>, Vec<i32>), String> {
    let Build {
        from_token,
        fast,
        kernel,
        packed,
        position,
        ..
    } = *options;
    let mut rom = assemble(repo, scratch, options, None, false, 1, Startup::Cold)?;
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing projection directory")?;
    let mut cursor = at + MARKER.len();
    let mut sums = Vec::new();
    for ((weights, input), width) in matrices.into_iter().zip([64, 172]) {
        if weights.len() != 64 * width || input.len() != width {
            return Err("projection shape mismatch".into());
        }
        for (index, (data, stride)) in [
            (weights, if kernel == Kernel::Word { 2 } else { 1 }),
            (input, 1),
        ]
        .into_iter()
        .enumerate()
        {
            if (packed.is_some() && index == 0)
                || (from_token && (width == 64 || position == 0) && index == 1)
            {
                continue;
            }
            let end = cursor + stride * data.len();
            if end > 0x7fc0 {
                return Err("projection payload crosses the header".into());
            }
            let dest = rom
                .get_mut(cursor..end)
                .ok_or("projection payload outside ROM")?;
            for (item, &value) in dest.chunks_exact_mut(stride).zip(data) {
                item.fill(0);
                item[stride - 1] = value as u8;
            }
            cursor = end;
        }
        sums.extend(weights.chunks_exact(width).map(|row| mac::dot(row, input)));
    }
    if let Some(pack) = packed {
        rom.extend_from_slice(&pack.image[32768..]);
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    if sfc::inspect(&rom)?.fastrom != fast {
        return Err("projection speed header mismatch".into());
    }
    Ok((rom, sums))
}

const FIRST_CODE_BANKS: [usize; 5] = [0, 10, 11, 12, 13];

#[derive(Clone, Copy)]
enum Startup {
    Cold,
    CacheReplay(&'static [&'static str]),
    Keyboard(bool),
    Chat { quick: bool, cast: bool },
    Dry,
    Phrases,
    PadPhrases,
    Station(station_play::Policy),
    Resident(usize),
    Night(usize, &'static [&'static str], bool),
    SceneCold,
}

#[derive(Clone, Copy)]
struct RadioScript<'a> {
    cold_prefix: bool,
    cutoffs: &'static [&'static str],
    repo: &'a Path,
    tokenizer: &'a crate::ref_model::Tokenizer,
    language: Language,
}

enum ForwardMode<'a> {
    CacheReplay { positions: u16, prompt: &'a [usize], flags: &'static [&'static str] },
    First { tools_only: bool },
    ActionDesk { policy: Option<station_play::Policy>, tokenizer: &'a crate::ref_model::Tokenizer, actions: &'a [Vec<usize>;5] },
    Phrases { positions: u16, prompt: &'a [usize], actions: &'a [Vec<usize>; 5] },
    Keyboard { dry: bool, positions: u16, tokenizer: &'a crate::ref_model::Tokenizer },
    Chat { positions: u16, tokenizer: &'a crate::ref_model::Tokenizer, quick: bool, cast: bool },
    Sequence { dry: bool, positions: u16, prompt: &'a [usize] },
    SceneCold { positions: u16, prompt: &'a [usize] },
    Resident { positions: u16, prompt: &'a [usize], blob: &'a [u8], model_sha: &'a str, night: Option<RadioScript<'a>> },
}

fn install_observations(pad: &mut [u8], tok: &crate::ref_model::Tokenizer) -> Result<(), String> {
    let marker = b"STATION-OBSERVATIONS\0";
    let at = pad.windows(marker.len()).position(|w| w == marker)
        .ok_or("missing observation bank")? + marker.len();
    let rows = pad.get_mut(at..at + 70).ok_or("observation bank truncated")?;
    for (row, ids) in rows.as_chunks_mut::<14>().0.iter_mut().zip(crate::tools::observation_ids(tok)) {
        if !(1..=6).contains(&ids.len()) || ids.iter().any(|&id| id >= 512) {
            return Err("observation outside vocabulary or budget".into());
        }
        for (dst, word) in row.as_chunks_mut::<2>().0.iter_mut().zip(std::iter::once(ids.len()).chain(ids)) {
            dst.copy_from_slice(&(word as u16).to_le_bytes());
        }
    }
    Ok(())
}

fn forward_image(
    repo: &Path,
    scratch: &Path,
    pack: &layout::Packed,
    fast: bool,
    dispatch: &[usize; 5],
    mode: ForwardMode<'_>,
) -> Result<Vec<u8>, String> {
    let keyboard = match mode {
        ForwardMode::Keyboard { tokenizer, .. } | ForwardMode::Chat{tokenizer,..} | ForwardMode::ActionDesk { tokenizer, .. } => Some(tokenizer),
        _ => None,
    };
    let (tools_only, positions, prompt) = match mode {
        ForwardMode::Keyboard { positions, .. } | ForwardMode::Chat{positions,..} => (false, positions, &[][..]),
        ForwardMode::First { tools_only } => (tools_only, 1, &[][..]),
        ForwardMode::ActionDesk { .. } => (false, 16, &[][..]),
        ForwardMode::CacheReplay { positions, prompt, .. } | ForwardMode::Sequence { positions, prompt, .. } | ForwardMode::Phrases { positions, prompt, .. } | ForwardMode::SceneCold { positions, prompt } | ForwardMode::Resident { positions, prompt, .. } => {
            if !(2..=256).contains(&positions)
                || prompt.len() > 16
                || prompt.len() > usize::from(positions)
                || prompt.first() != Some(&1)
                || prompt.iter().any(|&id| id >= 512)
            {
                return Err(
                    "sequence requires a BOS prefix fitting the position and vocabulary budget"
                        .into(),
                );
            }
            (false, positions, prompt)
        }
    };
    let opts = Build {
        fast,
        kernel: Kernel::Chain,
        packed: Some(pack),
        token: 1,
        position: 0,
        scales: Some([(0, 0); 2]),
        wram_dp: false,
        caller_state: false,
        from_token: true,
        display: false,
        timed: false,
        phase: None,
    };
    let mut rom = pack.image.clone();
    let startup = match mode {
        ForwardMode::Resident { blob, prompt, model_sha, night, .. } => {
            let decoded = crate::prefix::decode_blob(blob)?;
            if crate::prefix::scene_blob(prompt, decoded.packed, model_sha)? != blob {
                return Err("resident prefix differs from the pinned model or prompt".into());
            }
            let bank = &mut rom[14 * 32768..15 * 32768];
            if bank.iter().any(|&b| b != 0xff) || pack.offsets.values().any(|&off| off / 32768 == 14) {
                return Err("resident prefix would overlap bank 14".into());
            }
            bank.get_mut(..blob.len()).ok_or("prefix exceeds bank 14")?.copy_from_slice(blob);
            if let Some(script) = night {
                crate::radio::install_thresholds(bank, blob.len(), pack)?;
                let scene_flags: &[&str] = if script.cutoffs.contains(&"CAPE_HV_TRACE") {
                    &["CAPE_HV_TRACE"]
                } else {
                    &[]
                };
                let game = crate::midnight::scene_image(repo, Some(script.tokenizer), script.language, scene_flags)?;
                let slot = &mut rom[15*32768..16*32768];
                if slot.iter().any(|&b| b != 0xff) || pack.offsets.values().any(|&off| off / 32768 == 15) {
                    return Err("night watch overlaps bank 15".into());
                }
                slot.copy_from_slice(&game);
                Startup::Night(prompt.len(), script.cutoffs, script.cold_prefix)
            } else {
                Startup::Resident(prompt.len())
            }
        }
        ForwardMode::CacheReplay { flags, .. } => Startup::CacheReplay(flags),
        ForwardMode::SceneCold { .. } => Startup::SceneCold,
        ForwardMode::Phrases { .. } => Startup::Phrases,
        ForwardMode::ActionDesk { policy: Some(p), .. } => Startup::Station(p),
        ForwardMode::ActionDesk { .. } => Startup::PadPhrases,
        ForwardMode::Keyboard { dry, .. } => Startup::Keyboard(dry),
        ForwardMode::Chat { quick, cast, .. } => Startup::Chat { quick: quick || cast, cast },
        ForwardMode::Sequence { dry: true, .. } => Startup::Dry,
        _ => Startup::Cold,
    };
    if let Some(tok) = keyboard {
        if !(6..=256).contains(&positions) {
            return Err("live keyboard needs 6 to 256 positions".into());
        }
        let mut defines = vec!["LIVE_PAD", "LIVE_COMPOSE", "TERMINAL_INPUT"];
        let chat = matches!(mode, ForwardMode::Chat { .. });
        let cast = matches!(mode, ForwardMode::Chat { cast: true, .. });
        let quick = cast || matches!(mode, ForwardMode::Chat { quick: true, .. });
        if quick { defines.push("CHAT_QUICK"); }
        if cast { defines.push("CHAT_CAST"); }
        let chat_limit=chat_check::limit_define(positions);
        if chat {
            if positions < 18 { return Err("chat needs at least 18 positions".into()); }
            defines.push("CHAT_V1");
            defines.push(&chat_limit);
        }
        if matches!(mode, ForwardMode::Keyboard { .. }) { defines.push("TERMINAL_SETTINGS"); }
        if matches!(mode,ForwardMode::ActionDesk { .. }) { defines.push("ACTION_PANEL"); }
        if let ForwardMode::ActionDesk { policy: Some(policy), .. } = mode { defines.extend(["STATION_PLAY", policy.define()]); }
        if positions > 16 {
            defines.push("LONG_TERMINAL");
        }
        let wide = (chat || matches!(mode, ForwardMode::Keyboard { .. })) && positions >= WIDE_DRAFT_POSITIONS;
        if wide { defines.push("WIDE_DRAFT"); }
        let capacity = format!("TERMINAL_CAPACITY={positions}");
        defines.push(&capacity);
        let mut pad = crate::padbench::link_screen(repo, &defines)?;
        if chat {
            crate::chat_font::install(&mut pad)?;
            crate::padbench::install_cased_pieces(&mut pad,tok,crate::chat_font::tile)?;
            chat_check::install_line_ends(&mut pad,tok)?;
            if quick {
                chat_check::quick::install(&mut pad)?;
                chat_check::prefix::install(&mut pad, scratch, tok)?;
            }
        } else {
            crate::padbench::install_display_pieces(&mut pad, tok, matches!(mode, ForwardMode::Keyboard { .. }))?;
        }
        if matches!(mode, ForwardMode::ActionDesk { .. }) {
            install_observations(&mut pad, tok)?;
        }
        let encoder = crate::tokenizer_cart::live_image(repo, tok, wide, chat.then_some(chat_limit.as_str()))?;
        for (bank, code) in [(14, pad), (15, encoder)] {
            let block = &mut rom[bank * 32768..(bank + 1) * 32768];
            if pack.offsets.values().any(|&offset| offset / 32768 == bank)
                || block.iter().any(|&b| b != 0xff)
            {
                return Err(format!("keyboard code overlaps data bank {bank}"));
            }
            block.copy_from_slice(&code);
        }
    }
    for (layer, bank) in FIRST_CODE_BANKS.into_iter().enumerate() {
        if pack.offsets.values().any(|&offset| offset / 32768 == bank) {
            return Err(format!("layer code overlaps payload in bank {bank}"));
        }
        let mut code = assemble(
            repo,
            scratch,
            &opts,
            Some(layer),
            tools_only && layer == 4,
            positions,
            startup,
        )?;
        let len = if layer == 0 {
            32768
        } else {
            code.windows(MARKER.len())
                .position(|w| w == MARKER)
                .ok_or("missing layer directory")?
                + MARKER.len()
        };
        if layer == 0 && positions > 1 && keyboard.is_none() {
            let marker = code
                .windows(MARKER.len())
                .position(|w| w == MARKER)
                .ok_or("missing prompt directory")?;
            let dst = &mut code[marker - 34..marker];
            dst[..2].copy_from_slice(&(prompt.len() as u16).to_le_bytes());
            for (&id, slot) in prompt
                .iter()
                .zip(dst[2..].as_chunks_mut::<2>().0.iter_mut())
            {
                slot.copy_from_slice(&(id as u16).to_le_bytes());
            }
        }
        if layer == 4 && let ForwardMode::Phrases { actions, .. } | ForwardMode::ActionDesk {actions, policy: None, ..} = mode {
            if !fast || actions.iter().any(|a| a.len()!=6 || a.first()!=actions[0].first() || a.iter().any(|&id|id>=512)) { return Err("phrase bench requires FastROM and five six-piece legal candidates sharing the first piece".into()); }
            let marker=b"TOKENS4SNES-ACTION-SCORES\0";
            let at=code.windows(marker.len()).position(|w|w==marker).ok_or("missing phrase table")?+marker.len();
            let words=actions.iter().flatten().map(|&v|v as i16).chain(crate::phrase::table());
            for (dst, v) in code[at..at+950].as_chunks_mut::<2>().0.iter_mut().zip(words) { dst.copy_from_slice(&v.to_le_bytes()); }
        }
        if layer == 4 && let ForwardMode::ActionDesk { policy: Some(_), .. } = mode { station_play::install_ids(&mut code, dispatch)?; }
        if layer == 4 {
            let row_offsets = len - MARKER.len() - 2 * dispatch.len();
            let scale_start = row_offsets - 2 * dispatch.len();
            let weights_start = scale_start - 64 * dispatch.len();
            for (i, &row) in dispatch.iter().enumerate() {
                if row >= 512 {
                    return Err("tool dispatch row outside vocabulary".into());
                }
                let offset = if tools_only {
                    let src = pack.offsets["emb weights"] + row * 64;
                    let dst = weights_start + i * 64;
                    code[dst..dst + 64].copy_from_slice(&pack.image[src..src + 64]);
                    let scale = pack.offsets["emb scales"] + row;
                    code[scale_start + i] = pack.image[scale];
                    code[scale_start + dispatch.len() + i] = pack.image[scale + 512];
                    i
                } else {
                    row
                };
                let dst = row_offsets + i * 2;
                code[dst..dst + 2].copy_from_slice(&(offset as u16 * 2).to_le_bytes());
            }
        }
        rom[bank * 32768..bank * 32768 + len].copy_from_slice(&code[..len]);
        if layer == 4 && matches!(mode, ForwardMode::Keyboard { .. } | ForwardMode::Chat { .. }) {
            crate::radio::install_thresholds(&mut rom[bank*32768..(bank+1)*32768], len, pack)?;
        }
    }
    if matches!(mode, ForwardMode::Chat { cast: true, .. }) {
        chat_check::cast::install(repo, &mut rom)?;
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    if sfc::inspect(&rom)?.fastrom != fast {
        return Err("first-position header mismatch".into());
    }
    pack.verify_cartridge(&rom, fast)?;
    Ok(rom)
}

fn verify_first(
    wram: &[u8],
    logits: &[i16],
    kv: &[u8],
    token: usize,
    dispatch: &[usize; 5],
    tools_only: bool,
) -> Result<(), String> {
    if wram.get(0x10) != Some(&1) || wram.get(4) != Some(&5) {
        return Err("incomplete first position".into());
    }
    for (layer, base) in [0x4000, 0x8400, 0x10000, 0x14400, 0x18800]
        .into_iter()
        .enumerate()
    {
        if wram.get(base..base + 68) != kv.get(layer * 68..(layer + 1) * 68) {
            return Err(format!("first-position layer {layer} KV mismatch"));
        }
    }
    let rows = if tools_only {
        dispatch.len()
    } else {
        logits.len()
    };
    for i in 0..rows {
        let value = logits[if tools_only { dispatch[i] } else { i }];
        if wram.get(0x1800 + 2 * i..0x1802 + 2 * i) != Some(&value.to_le_bytes()) {
            return Err(format!(
                "first-position classifier row {i} differs from {value}"
            ));
        }
    }
    if !tools_only && wram.get(0x1c00..0x1c02) != Some(&(token as u16).to_le_bytes()) {
        return Err("first-position greedy token mismatch".into());
    }
    let (best, gap) = crate::tools::rank_dispatch(logits, dispatch)?;
    for (addr, value) in [
        (0x1c04, best as u16),
        (0x1c0a, gap as u16),
        (0x1c0c, u16::from(gap >= crate::tools::HALF_NAT_Q9)),
    ] {
        if wram.get(addr..addr + 2) != Some(&value.to_le_bytes()) {
            return Err(format!("tool dispatch mismatch at ${addr:04X}"));
        }
    }
    Ok(())
}

pub(crate) fn verify_sequence(wram: &[u8], ids: &[usize], cache: &[u8], logits: &[i16], skipped: usize, restored: usize) -> Result<(), String> {
    verify_sequence_capacity(wram, ids, cache, logits, skipped, restored, ids.len())
}

// The compiled capacity selects the WRAM layout even when chat ends early.
fn verify_sequence_capacity(wram: &[u8], ids: &[usize], cache: &[u8], logits: &[i16], skipped: usize, restored: usize, capacity: usize) -> Result<(), String> {
    if ids.len() > capacity { return Err("sequence exceeds cartridge capacity".into()); }
    if wram.get(4..6) != Some(&(((ids.len() - restored) * 6) as u16).to_le_bytes()) || wram.get(0x10) != Some(&1) {
        return Err("incomplete cartridge sequence".into());
    }
    for (pos, &id) in ids.iter().enumerate() {
        let dst = (if capacity > 16 { 0x3000 } else { 0x1f50 }) + 2 * pos;
        let expected = if pos < skipped { u16::MAX } else { id as u16 };
        if pos >= restored && wram.get(dst..dst + 2) != Some(&expected.to_le_bytes()) {
            return Err(format!("greedy sequence differs at position {pos}"));
        }
    }
    verify_cached_positions(wram, cache, ids.len())?;
    for (i, &v) in logits.iter().enumerate() {
        let off = 0x1800 + 2 * i;
        if wram.get(off..off + 2) != Some(&v.to_le_bytes()) {
            return Err(format!("final logit {i} differs"));
        }
    }
    Ok(())
}

fn verify_cached_positions(wram: &[u8], cache: &[u8], count: usize) -> Result<(), String> {
    if cache.len() != count * 340 {
        return Err("incomplete reference cache".into());
    }
    for (pos, record) in cache.as_chunks::<340>().0.iter().enumerate() {
        for (layer, base) in [0x4000, 0x8400, 0x10000, 0x14400, 0x18800].into_iter().enumerate() {
            let off = base + 68 * pos;
            if wram.get(off..off + 68) != Some(&record[68 * layer..68 * (layer + 1)]) {
                return Err(format!("KV differs at position {pos}, layer {layer}"));
            }
        }
    }
    Ok(())
}

pub(crate) fn verify_layer_trace(
    wram: &[u8],
    residuals: &[i16],
    ids: &[usize],
    prompt_len: usize,
    restored: usize,
) -> Result<u16, String> {
    verify_layer_capacity(wram, residuals, ids, prompt_len, restored, ids.len())
}

fn verify_layer_capacity(
    wram: &[u8],
    residuals: &[i16],
    ids: &[usize],
    prompt_len: usize,
    restored: usize,
    capacity: usize,
) -> Result<u16,String> {
    if residuals.len() != ids.len() * 5 * 64 {
        return Err("incomplete reference layer trace".into());
    }
    for (index, layer) in residuals.as_chunks::<64>().0.iter().enumerate().skip(restored * 5) {
        let pos = index / 5;
        let layer_id = index % 5;
        let slot = if capacity > 16 {
            let crc = layer.iter().fold(0xffff, |crc, word| crate::ref_model::crc16_update_token(crc, *word as u16));
            let at = 0x1cc00 + 2 * index;
            if wram.get(at..at+2) != Some(&crc.to_le_bytes()) {
                return Err(format!("layer CRC differs at position {pos}, layer {layer_id}"));
            }
            match pos {
                0..=15 => pos,
                84 => 16,
                255 => 17,
                _ if pos + 1 == capacity => 18,
                _ => continue,
            }
        } else { pos };
        let start = 0xc800 + (5 * slot + layer_id) * 128;
        for (lane, word) in layer.iter().enumerate() {
            let at = start + 2 * lane;
            if wram.get(at..at+2) != Some(&word.to_le_bytes()) {
                return Err(format!("residual mismatch at position {pos}, layer {layer_id}, lane {lane}"));
            }
        }
    }
    let mut crc = 0xffff;
    for (pos, &id) in ids.iter().enumerate() {
        if pos + 1 >= prompt_len {
            crc = crate::ref_model::crc16_update_token(crc, id as u16);
        }
        let start = (if capacity > 16 { 0x2600 } else { 0x2080 }) + pos * 2;
        if pos >= restored && wram.get(start..start + 2) != Some(&crc.to_le_bytes()) {
            return Err(format!("generated token CRC mismatch at position {pos}"));
        }
    }
    Ok(crc)
}

fn verify_tool_trace(wram: &[u8], choices: &[(usize, i32)], skipped: usize, restored: usize) -> Result<(), String> {
    for (pos, &(best, gap)) in choices.iter().enumerate().skip(restored) {
        let offset = 0x2000 + pos * 6;
        let expected = if pos < skipped { [u16::MAX; 3] } else { [
            best as u16, gap as u16, u16::from(gap >= crate::tools::HALF_NAT_Q9),
        ] };
        for (word, value) in expected.iter().enumerate() {
            let at = offset + word * 2;
            if wram.get(at..at + 2) != Some(&value.to_le_bytes()) {
                return Err(format!(
                    "tool trace mismatch at position {pos}, word {word}"
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn phrase_replay(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("phrase-replay requires --core")?;
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let vocab = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let tmp = Scratch::new("phrase-replay")?;
    convert::convert_stock(&model, &vocab, tmp.path(), false, false)?;
    let tok = crate::ref_model::Tokenizer::load(&tmp.path().join("tokenizer.bin"))?;
    let text = crate::flag_value(args, "--prompt").unwrap_or_else(|| "AQ".into());
    let prompt = tok.encode(&text, true, false);
    if prompt.len() > 16 {
        return Err("phrase replay needs a prefix of at most 16 pieces".into());
    }
    let actions = crate::tools::phrase_ids(&tok);
    let dispatch = crate::tools::dispatch_rows(&tok)?;
    let pack = layout::from_tables(tmp.path())?;
    replay_action_rows(repo, tmp.path(), &pack, &core, &prompt, &actions, &dispatch)
}

fn replay_action_rows(
    repo: &Path,
    tables: &Path,
    pack: &layout::Packed,
    core: &Path,
    prompt: &[usize],
    actions: &[Vec<usize>; 5],
    dispatch: &[usize; 5],
) -> Result<String, String> {
    let image = forward_image(
        repo,
        tables,
        pack,
        true,
        dispatch,
        ForwardMode::Phrases {
            positions: (prompt.len() + 5) as u16,
            prompt,
            actions,
        },
    )?;
    sfc::preflight(&image)?;
    let run = emu::drive(core, &image, Some((0x10, 1)), 60_000, false, None)?;
    if run.wram[0x10] != 1 { return Err("native phrase replay did not finish".into()); }
    verify_action_round(tables, prompt, actions, dispatch, &image, &run)
}

fn verify_action_round(tables: &Path, prompt: &[usize], actions: &[Vec<usize>;5], dispatch: &[usize;5], image: &[u8], run: &emu::EmuRun) -> Result<String,String> {
    let mut oracle = IntTransformer::load(tables)?;
    let (base, pos) = crate::tools::prefill(&mut oracle, prompt)?;
    let prefix_cache = oracle.pack_prefix_kv(pos)?;
    let snap = oracle.snapshot_kv();
    let (first, gap) = crate::tools::rank_dispatch(&base, dispatch)?;
    let mut winner = first;
    let mut best = i32::MAX;
    let mut terms = Vec::new();
    let mut sums = Vec::new();
    let lut = crate::phrase::table();
    let mut float_scores = Vec::new();
    if gap < crate::tools::HALF_NAT_Q9 {
        for (index, action) in actions.iter().enumerate() {
            oracle.restore_kv(&snap)?;
            let mut scores = base.clone();
            let mut cost = 0;
            let mut float = 0.0;
            for (i, &id) in action.iter().enumerate() {
                let term = crate::phrase::score(&scores, id, &lut);
                terms.push(term as i16);
                cost -= term;
                float += crate::tools::token_logp(&scores, id)?;
                if i + 1 < action.len() {
                    scores = oracle.forward(id, pos + i);
                }
            }
            sums.push(cost);
            float_scores.push(float / action.len() as f64);
            if cost < best {
                best = cost;
                winner = index;
            }
        }
    }
    let w = &run.wram;
    verify_cached_positions(w, &prefix_cache, pos)?;
    let word = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
    if usize::from(word(0x381c)) != winner
        || i32::from(word(0x381e)) != gap
        || usize::from(word(0x3820)) != first
        || usize::from(word(0x3822)) != terms.len()
    {
        return Err(format!(
            "native phrase routing differs: winner {} gap {} first {} terms {} done {}",
            word(0x381c),
            word(0x381e),
            word(0x3820),
            word(0x3822),
            w[0x10]
        ));
    }
    for (i, &term) in terms.iter().enumerate() {
        if word(0x3840 + 2 * i) as i16 != term {
            return Err(format!("phrase term {i} differs"));
        }
    }
    for (i, &sum) in sums.iter().enumerate() {
        if w[0x3880 + i * 4..0x3884 + i * 4] != sum.to_le_bytes() {
            return Err(format!("phrase sum {i} differs"));
        }
    }
    let float = if float_scores.is_empty() {
        None
    } else {
        Some(crate::tools::best_index(&float_scores)?)
    };
    Ok(format!(
        "FastROM {}: prompt IDs {prompt:?}, first tool {first}, Q9 margin {gap}, {} checked token scores, costs {sums:?}, selected tool {winner}, floating phrase winner {float:?}, {} preserved prefix KV bytes, {} emulator frames.",
        sfc::sha256_hex(image),
        terms.len(),
        prefix_cache.len(),
        run.frames
    ))
}

pub(crate) const NIGHT_PROMPT: &str = "Lily heard a";
pub(crate) const NIGHT_TOKENS: usize = 8;

#[path = "radio_stack.rs"]
mod radio_stack_probe;
pub(crate) use radio_stack_probe::radio_stack;

pub(crate) fn night_image(repo: &Path, args: &[String]) -> Result<Vec<u8>, String> {
    night_image_with_prefix(repo, args, false)
}

fn night_image_with_prefix(repo: &Path, args: &[String], cold_prefix: bool) -> Result<Vec<u8>, String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let vocab = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let scratch = Scratch::new("night-model")?;
    convert::convert_stock(&model, &vocab, scratch.path(), false, false)?;
    let pack = layout::from_tables(scratch.path())?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let prompt = tok.encode(NIGHT_PROMPT, true, false);
    let mut reference = IntTransformer::load(scratch.path())?;
    for (pos, &id) in prompt.iter().enumerate() {
        reference.forward(id, pos);
    }
    let blob = crate::prefix::scene_blob(
        &prompt,
        reference.pack_prefix_kv(prompt.len())?,
        sfc::EXPECTED_MODEL_SHA256,
    )?;
    let fast = args.iter().any(|s| s == "--fastrom");
    let rom = forward_image(
        repo,
        scratch.path(),
        &pack,
        fast,
        &crate::tools::dispatch_rows(&tok)?,
        ForwardMode::Resident {
            positions: (prompt.len() + NIGHT_TOKENS - 1) as u16,
            prompt: &prompt,
            blob: &blob,
            model_sha: sfc::EXPECTED_MODEL_SHA256,
            night: Some(RadioScript { cold_prefix, repo, tokenizer: &tok, language: Language::parse(args)?, cutoffs: crate::attnbench::cutoffs(args)?.1 }),
        },
    )?;
    sfc::preflight(&rom)?;
    let board = if fast { sfc::MidnightBoard::FastLive } else { sfc::MidnightBoard::Live };
    sfc::midnight_board(&rom, board)?;
    Ok(rom)
}

pub(crate) fn night_check(repo: &Path, args: &[String], core: &Path) -> Result<String, String> {
    let rom = night_image(repo, args)?;
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let vocab = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let scratch = Scratch::new("night-oracle")?;
    convert::convert_stock(&model, &vocab, scratch.path(), false, false)?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let prompt = tok.encode(NIGHT_PROMPT, true, false);
    let script = RadioScript { cold_prefix: false, repo, tokenizer: &tok, language: Language::parse(args)?, cutoffs: crate::attnbench::cutoffs(args)?.1 };
    crate::midnight::verify_filing_routes(repo, core, &rom, script.language)?;
    let greedy = verify_night(
        core,
        &rom,
        IntTransformer::load(scratch.path())?,
        script,
        &prompt,
        NIGHT_TOKENS,
        flag_path(args, "--capture").as_deref(),
    )?;
    let mut lines = vec![greedy];
    let mut distinct = std::collections::BTreeSet::new();
    let mut first_ready = None;
    for tune in [55, 78, 107, 114] {
        let (receipt, text, ready) = verify_radio_draw(core, &rom, IntTransformer::load(scratch.path())?, script, &prompt, NIGHT_TOKENS, (tune, None))?;
        first_ready.get_or_insert(ready);
        distinct.insert(text);
        lines.push(receipt);
    }
    if distinct.len() < 2 {
        return Err("pulse tunings produced fewer than two different visible lines".into());
    }
    let retune = first_ready.ok_or("missing first pulse tuning")? + 60;
    let (again, _, _) = verify_radio_draw(core, &rom, IntTransformer::load(scratch.path())?, script, &prompt, NIGHT_TOKENS, (55, Some(retune)))?;
    lines.push(again);
    Ok(lines.join("\n"))
}

fn verify_radio_draw(core: &Path, rom: &[u8], mut reference: IntTransformer, script: RadioScript<'_>,
                     prompt: &[usize], count: usize, (first_tune, retune): (u32, Option<u32>)) -> Result<(String, String, u32), String> {
    let buttons = |f| match f {
        10..=14 | 30..=34 => 1 << 8,
        20..=24 => 1 << 5,
        _ if (first_tune..first_tune + 4).contains(&f)
            || retune.is_some_and(|t| (t..t + 4).contains(&f)) => 1 << 9,
        _ => 0,
    };
    let idle = emu::drive_pad(core, rom, None, 48, buttons)?;
    let idle = emu::crop_black(idle.frame.as_ref().ok_or("missing pulse tuning hint")?);
    script.language.check(&idle, 19, "X  TUNE TO THE BEAM")?;
    let run = if let Some(tune) = retune {
        // The first turn already set the done byte. Run through the second
        // job and check its entire trace, epoch and the filed record below.
        emu::drive_pad(core, rom, None, tune + 8000, buttons)?
    } else {
        emu::drive_pad(core, rom, Some((0x10, 1)), 12000, buttons)?
    };
    let epoch: u16 = if retune.is_some() { 2 } else { 1 };
    if run.wram[0x0302..0x0304] != epoch.to_le_bytes() || run.wram[0x0306..0x0308] != [0, 0] {
        return Err("retuned radio reused a job epoch or left its fragment unread".into());
    }
    let seed = u16::from_le_bytes([run.wram[0x33e4], run.wram[0x33e5]]);
    let phase = seed ^ 0xace1;
    if phase & 255 >= 128 || phase >> 8 != phase & 255 || run.wram[0x3300] != 1 {
        return Err("pulse clue did not seed the sampler from its tuning phase".into());
    }
    let mut state = seed;
    let mut ids = Vec::new();
    let mut layers = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1;
    let mut text = String::new();
    for pos in 0..prompt.len() + count - 1 {
        let input = prompt.get(pos).copied().unwrap_or(next);
        logits = reference.forward_layers(input, pos, &mut layers);
        if pos + 1 >= prompt.len() {
            (next, state) = reference.sample_next(&logits, 2, 16, state, &[], false);
            if next != 1 && next != 2 { text.push_str(&script.tokenizer.decode(input, next)); }
        }
        ids.push(next);
    }
    let restored = prompt.len() - 1;
    verify_sequence(&run.wram, &ids, &reference.pack_prefix_kv(ids.len())?, &logits, restored, restored)?;
    let crc = verify_layer_trace(&run.wram, &layers, &ids, prompt.len(), restored)?;
    if run.wram[0x33e6..0x33e8] != state.to_le_bytes() {
        return Err("cartridge did not advance the radio sampler once per token".into());
    }
    let shown: String = text.chars().take(23).collect();
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing sampled radio frame")?);
    let caption = if shown.trim().is_empty() { "NO LINE RECEIVED".into() } else { format!("LIVE {shown}") };
    script.language.check(&frame, 19, &caption)?;
    if !shown.trim().is_empty() {
        let mut save = vec![0xff; 32768];
        emu::drive_battery(core, rom, run.frames + 40, |f| {
            if (run.frames + 10..run.frames + 20).contains(&f) { 1 << 8 } else { buttons(f) }
        }, &mut save)?;
        crate::midnight::receipt::check_replay(&save, &ids[restored..])?;
        let record = &save[64..96];
        if record[..4] != [0x42, 0x52, 2, 0] || record[8..10] != seed.to_le_bytes()
            || usize::from(record[10]) != count || record[12..12 + 2 * count] != run.wram[0x33d0..0x33d0 + 2 * count] {
            return Err("filed pulse record lost its format, seed or token IDs".into());
        }
        let before = save.clone();
        let log = emu::drive_battery(core, rom, 25, |f| if (10..15).contains(&f) { 1 << 2 } else { 0 }, &mut save)?;
        if before != save { return Err("reading a sampled night modified SRAM".into()); }
        script.language.check(&emu::crop_black(log.frame.as_ref().ok_or("missing sampled log")?), 19, &caption)?;
    }
    let tune = retune.unwrap_or(first_tune);
    Ok((format!("Pulse tuning at frame {tune}, job {epoch}: seed {seed:04X}, T1/T2 CRC {crc:04X}, IDs {:?}, screen {shown:?}", &ids[restored..]), shown, run.frames))
}

fn verify_night(
    core: &Path,
    rom: &[u8],
    mut reference: IntTransformer,
    script: RadioScript<'_>,
    prompt: &[usize],
    generated: usize,
    capture: Option<&Path>,
) -> Result<String, String> {
    let RadioScript { repo, tokenizer: tok, language, .. } = script;
    crate::midnight::verify_battery(core, rom, language, None)?;
    let mut ids = Vec::new();
    let mut residuals = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1;
    for pos in 0..prompt.len() + generated - 1 {
        logits = reference.forward_layers(
            prompt.get(pos).copied().unwrap_or(next),
            pos,
            &mut residuals,
        );
        next = reference.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
    }
    let mut pending_phases = Vec::new();
    let mut bird_frames = Vec::new();
    let mut probe_tick = 0;
    for (frames, caption) in [
        (48, "X  HEAR THE RELAY"),
        (95, "RECEIVING  B SKIP"),
        (125, "RECEIVING  B SKIP"),
    ] {
        let state = emu::drive(
            core,
            rom,
            None,
            frames,
            false,
            Some(crate::midnight::listen_buttons),
        )?;
        let frame = emu::crop_black(state.frame.as_ref().ok_or("missing station state")?);
        language.check(&frame, 19, caption)?;
        let phase = crate::midnight::verify_beam(&frame, state.wram[0x3310])?;
        if frames >= 95 {
            pending_phases.push(phase);
            // Isolate the birds from the beam and text. Comparing displayed
            // pixels also catches an accidentally blank animation asset.
            let birds: Vec<_> = frame.rgb.as_chunks::<256>().0.iter().skip(48).take(12)
                .flat_map(|row| row[207..231].iter().copied()).collect();
            bird_frames.push(birds);
            language.check(&frame, 20, "Y  LOW HIGH LOW HIGH  LAMP")?;
            language.check(&frame, 26, "PAD  PICK  A  FILE  B  SKIP")?;
            probe_tick = u32::from(state.wram[0x3310]);
        }
    }
    if bird_frames[0] == bird_frames[1] {
        return Err("birds stayed still during live reception".into());
    }
    if pending_phases[0] == pending_phases[1] {
        return Err("relay froze the lighthouse beam".into());
    }
    let run = emu::drive(
        core,
        rom,
        Some((0x10, 1)),
        12000,
        false,
        Some(crate::midnight::listen_buttons),
    )?;
    // Inspect the public ABI at the same completion boundary as the model.
    let abi_word = |wram: &[u8], offset: usize| u16::from_le_bytes([wram[0x0300 + offset], wram[0x0301 + offset]]);
    if abi_word(&run.wram, 0) != 4 || abi_word(&run.wram, 2) != 1
        || abi_word(&run.wram, 6) != 0 || abi_word(&run.wram, 26) as usize != generated
        || abi_word(&run.wram, 22) as usize != prompt.len()
        || abi_word(&run.wram, 24) as usize != generated
    {
        return Err("live radio did not consume the admitted kit job exactly once per token".into());
    }
    let restored = prompt.len() - 1;
    verify_sequence(
        &run.wram,
        &ids,
        &reference.pack_prefix_kv(ids.len())?,
        &logits,
        restored,
        restored,
    )?;
    let crc = verify_layer_trace(&run.wram, &residuals, &ids, prompt.len(), restored)?;
    // Aim in the middle of each 32-field window so either core can poll at
    // either edge of VBlank. Hold Y through several polls to test debouncing.
    let miss = 125 + (160 - probe_tick) % 128;
    let low = miss + 32;
    let flashes = [miss, low, low + 64, low + 128, low + 192];
    let playing = |frame: u32| {
        let held = flashes.iter().any(|&start| (start..start + 8).contains(&frame));
        crate::midnight::listen_buttons(frame) | (u16::from(held) << 1)
    };
    for (index, (state, glyph)) in [
        (10, [0, 0x44, 0x28, 0x10, 0x28, 0x44, 0, 0]),
        (2, [0, 0, 0x80, 0x80, 0x80, 0, 0, 0]),
        (4, [0, 0, 0xa0, 0xa0, 0xa0, 0, 0, 0]),
        (6, [0, 0, 0xa8, 0xa8, 0xa8, 0, 0, 0]),
        (8, [0x10, 0x54, 0x38, 0x7c, 0x38, 0x10, 0x38, 0]),
    ].into_iter().enumerate() {
        let mark = emu::drive_pad(core, rom, None, flashes[index] + 10, playing)?;
        if mark.wram[0x33c6] != state {
            return Err(format!("flash {index} expected {state}, saw {} at beam tick {}", mark.wram[0x33c6], mark.wram[0x3310]));
        }
        let image = emu::crop_black(mark.frame.as_ref().ok_or("missing flash marker")?);
        for (y, mask) in glyph.into_iter().enumerate() {
            for x in 0..8 {
                if (image.rgb[(20 * 8 + y) * 256 + 29 * 8 + x][0] > 160) != (mask & (128 >> x) != 0) {
                    return Err(format!("flash {index} marker differs at {x},{y}"));
                }
            }
        }
    }
    let active = emu::drive_pad(core, rom, Some((0x10, 1)), 12000, playing)?;
    verify_sequence(&active.wram, &ids, &reference.pack_prefix_kv(ids.len())?, &logits, restored, restored)?;
    verify_layer_trace(&active.wram, &residuals, &ids, prompt.len(), restored)?;
    let mut previous = *prompt.last().ok_or("empty scene")?;
    let mut text = String::new();
    let mut first_visible = None;
    let mut first_word = None;
    for &id in &ids[restored..] {
        if id != 1 && id != 2 {
            text.push_str(&tok.decode(previous, id));
            let shown: String = text.chars().take(23).collect();
            if first_visible.is_none() && !shown.trim().is_empty() {
                first_visible = Some(shown.clone());
            }
            if first_word.is_none() && shown.trim_start().contains(char::is_whitespace) {
                first_word = Some(shown);
            }
        }
        previous = id;
    }
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing live radio frame")?);
    let shown: String = text
        .chars()
        .take(23)
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect();
    crate::midnight::verify_saved_broadcast(repo, core, rom, language, run.frames, &ids[restored..], &shown)?;
    let mut first_frame = None;
    let mut word_frame = None;
    if let Some(first) = first_visible {
        language.check(&frame, 19, &format!("LIVE {shown}"))?;
        let check_fragment = |expected: &str| -> Result<u32, String> {
            let mark = emu::drive(core, rom, Some((0x33c4, expected.chars().count() as u8)), run.frames, false,
                Some(crate::midnight::listen_buttons))?;
            let visible = emu::drive(core, rom, None, mark.frames + 2, false, Some(crate::midnight::listen_buttons))?;
            if visible.frames >= run.frames || visible.wram[0x10] != 0 {
                return Err("radio fragment appeared only after model completion".into());
            }
            let partial = emu::crop_black(visible.frame.as_ref().ok_or("missing partial radio line")?);
            language.check(&partial, 19, &format!("LIVE {expected}"))?;
            Ok(visible.frames)
        };
        let visible = check_fragment(&first)?;
        first_frame = Some(visible);
        if let Some(word) = first_word {
            word_frame = Some(check_fragment(&word)?);
        }
        let cancelled = emu::drive_pad(core, rom, None, visible + 80, |frame| {
            if (visible..visible + 10).contains(&frame) { 1 } else { crate::midnight::listen_buttons(frame) }
        })?;
        let screen = emu::crop_black(cancelled.frame.as_ref().ok_or("missing cancelled partial line")?);
        language.check(&screen, 19, "RELAY SKIPPED")?;
        if abi_word(&cancelled.wram, 0) != 5 || abi_word(&cancelled.wram, 6) != 0
            || cancelled.wram[0x33c4] != 0 || cancelled.wram[0x3340..0x3370].iter().any(|&b| b != 0) {
            return Err("cancelled fragment survived in receiver memory".into());
        }
    } else {
        language.check(&frame, 19, "NO LINE RECEIVED")?;
    }
    language.check(&frame, 17, "THE VOICE STAMP PREDATES YOU")?;
    if let Some(path) = capture {
        crate::scene_tiles::publish_capture(&frame, path)?;
    }
    let (_, uninterrupted) = emu::drive_audio(core, rom, 250, crate::midnight::listen_buttons)?;
    crate::sound::verify_windows(&uninterrupted, &[(95, 125, 500), (210, 240, 0)])?;
    let (cancel, audio) = emu::drive_audio(core, rom, 210, crate::midnight::cancelled_buttons)?;
    let cue = crate::sound::verify_windows(&audio, &[(30, 45, 0), (90, 120, 500), (153, 168, 0)])?;
    let frame = emu::crop_black(cancel.frame.as_ref().ok_or("missing cancelled watch")?);
    language.check(&frame, 17, "RAW ENTRY KEPT")?;
    if cancel.wram.get(0x1544) != Some(&0) || cancel.wram.get(0x3306) != Some(&0) {
        return Err("cancelled radio changed the clue or retained generated text".into());
    }
    Ok(format!(
        "Live radio {}: T1/T2 matched, IDs {:?}, CRC {crc:04X}, frame {}, decoded {text:?}, flash challenge completed at matching T1/T2 with final frame {active_frames}, first visible replay frame {first_frame:?}, first word followed by space {word_frame:?}; authored clue and cancelled raw ending matched; stereo before tuning, during inference and after cancel: {cue}",
        sfc::sha256_hex(rom),
        &ids[restored..],
        run.frames,
        active_frames = active.frames
    ))
}

/// The follow-up wait keeps the accepted reply and replaces both hints.
fn follow_up_scoring(frame: &emu::EmuFrame) -> Result<(), String> {
    emu::terminal_text_row(frame, 15, "SCORING     B  EDIT")?;
    emu::terminal_text_row(frame, 17, "")
}

fn accept_as(frame: u32) -> u16 {
    if (3000..=3015).contains(&frame) {
        1 << 8
    } else {
        editor_buttons(frame)
    }
}
fn follow_as(frame: u32) -> u16 {
    if (3060..=3074).contains(&frame) { 1 << 9 } else { accept_as(frame) }
}

fn accept_aq(frame: u32) -> u16 {
    if (16500..=16515).contains(&frame) {
        1 << 8
    } else {
        cancel_buttons(frame)
    }
}

fn follow_aq(frame: u32) -> u16 {
    if (16560..=16574).contains(&frame) { 1 << 9 } else { accept_aq(frame) }
}

pub(crate) fn action_desk(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let vocab = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let temp = Scratch::new("action-desk")?;
    convert::convert_stock(&model, &vocab, temp.path(), false, false)?;
    let pack = layout::from_tables(temp.path())?;
    let tok = crate::ref_model::Tokenizer::load(&temp.path().join("tokenizer.bin"))?;
    let policy = station_play::policy(args)?;
    let rom = forward_image(
        repo,
        temp.path(),
        &pack,
        true,
        &crate::tools::dispatch_rows(&tok)?,
        ForwardMode::ActionDesk {
            policy,
            tokenizer: &tok,
            actions: &crate::tools::phrase_ids(&tok),
        },
    )?;
    sfc::preflight(&rom)?;
    if check {
        let core = flag_path(args, "--core").ok_or("action-desk-check needs --core")?;
        if let Some(p) = policy { return station_play::check(repo, &core, &rom, p, temp.path(), &tok, flag_path(args, "--capture").as_deref()); }
        let mut receipts = Vec::new();
        for (buttons, confirm, at, prompt, route, name, id, observation) in [
            (
                editor_buttons as fn(u32) -> u16,
                accept_as as fn(u32) -> u16,
                3000,
                "AS",
                "CLEAR CHOICE",
                "SEE",
                0,
                "ON",
            ),
            (
                cancel_buttons,
                accept_aq,
                16500,
                "AQ",
                "CLOSE CALL",
                "HOLD",
                2,
                "SET",
            ),
        ] {
            let run = emu::drive(&core, &rom, Some((0x38b0, 1)), 60_000, false, Some(buttons))?;
            if run.wram[0x38b0] != 1 || run.wram[0x38b2] != 0 || run.wram[0x381c] != id {
                return Err(format!("incorrect or already committed {prompt} action"));
            }
            let frame = run.frame.as_ref().ok_or("missing action screen")?;
            for (row, line) in [
                (2, "STATION ACTION DESK"),
                (4, prompt),
                (7, route),
                (10, name),
                (15, "A  ACCEPT   B  EDIT"),
            ] {
                emu::terminal_text_row(frame, row, line)?;
            }
            if run.frames >= at {
                return Err(format!("proposal missed scheduled confirmation at {at}"));
            }
            let accepted = emu::drive(&core, &rom, None, at + 40, false, Some(confirm))?;
            if accepted.wram[0x38b0] != 2 || accepted.wram[0x38b2] != id + 1 {
                return Err(format!("wrong committed {prompt} observation"));
            }
            let frame = accepted
                .frame
                .as_ref()
                .ok_or("missing accepted action screen")?;
            emu::terminal_text_row(frame, 13, &format!("REPLY  {observation}"))?;
            emu::terminal_text_row(frame, 15, "ACCEPTED    B  EDIT")?;
            if prompt == "AQ"
                && let Some(path) = flag_path(args, "--capture")
            {
                crate::scene_tiles::publish_capture(&emu::crop_black(frame), &path)?;
            }
            receipts.push(format!(
                "{prompt}: {name} offered at frame {}, accepted {observation} on input frame {at}",
                run.frames
            ));
        }
        let actions = crate::tools::phrase_ids(&tok);
        let dispatch = crate::tools::dispatch_rows(&tok)?;
        let observations = crate::tools::observation_ids(&tok);
        for (buttons, draft, index, label, x_field) in [
            (follow_as as fn(u32) -> u16, "AS", 0, "ON", 3060),
            (follow_aq, "AQ", 2, "SET", 16560),
        ] {
            // X retires its own hint and says the model is scoring again.
            let scoring = emu::drive(&core, &rom, None, x_field + 30, false, Some(buttons))?;
            follow_up_scoring(scoring.frame.as_ref().ok_or("missing follow-up wait")?)?;
            let follow = emu::drive(&core, &rom, Some((0x38b0, 3)), 60_000, false, Some(buttons))?;
            let mut history = tok.encode(draft, true, false);
            history.extend(&observations[index]);
            if usize::from(follow.wram[0x38b4]) != index + 1 || follow.wram[0x38b2] != 0 {
                return Err("follow-up lost the first observation or committed without A".into());
            }
            let panel = follow.frame.as_ref().ok_or("missing follow-up panel")?;
            emu::terminal_text_row(panel, 5, &format!("REPLY  {label}"))?;
            receipts.push(verify_action_round(temp.path(), &history, &actions, &dispatch, &rom, &follow)?);
        }
        return Ok(format!(
            "Action desk {}, {}",
            sfc::sha256_hex(&rom),
            receipts.join(" / ")
        ));
    }
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/action-desk.sfc"));
    if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("action desk output must end in .sfc".into());
    }
    if !args.iter().any(|s| s == "--dry-run") {
        crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "{}: FastROM action desk {}",
        out.display(),
        sfc::sha256_hex(&rom)
    ))
}

// Eight bytes plus BOS and the tokenizer's synthetic leading space can occupy ten positions.
const WIDE_DRAFT_POSITIONS: u16 = 11;

#[path = "chat_check.rs"]
pub(crate) mod chat_check;

pub(crate) fn chat_image(repo: &Path, tables: &Path, fast: bool, positions: u16, quick: bool, cast: bool) -> Result<Vec<u8>, String> {
    let pack = layout::from_tables(tables)?;
    let tokenizer = crate::ref_model::Tokenizer::load(&tables.join("tokenizer.bin"))?;
    let rows = crate::tools::dispatch_rows(&tokenizer)?;
    let rom = forward_image(repo, tables, &pack, fast, &rows,
        ForwardMode::Chat { positions, tokenizer: &tokenizer, quick, cast })?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_sequence_rom(
    repo: &Path,
    scratch: &Path,
    pack: &layout::Packed,
    fast: bool,
    dispatch: &[usize; 5],
    positions: u16,
    prompt: &[usize],
) -> Result<Vec<u8>, String> {
    forward_image(
        repo,
        scratch,
        pack,
        fast,
        dispatch,
        ForwardMode::Sequence {
            dry: false,
            positions,
            prompt,
        },
    )
}

pub(crate) fn build_keyboard_rom(
    repo: &Path,
    scratch: &Path,
    pack: &layout::Packed,
    fast: bool,
    dispatch: &[usize; 5],
    positions: u16,
    tokenizer: &crate::ref_model::Tokenizer,
) -> Result<Vec<u8>, String> {
    forward_image(
        repo,
        scratch,
        pack,
        fast,
        dispatch,
        ForwardMode::Keyboard {
            dry: false,
            positions,
            tokenizer,
        },
    )
}

pub(crate) fn build_terminal(repo: &Path, args: &[String]) -> Result<String, String> {
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/terminal.sfc"));
    if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("terminal output must end in .sfc".into());
    }
    let board = crate::flag_value(args, "--board");
    let hirom4m = match board.as_deref() {
        None | Some("lorom") => false,
        Some("hirom4m") => true,
        Some(other) => return Err(format!("unknown terminal --board '{other}', expected lorom or hirom4m")),
    };
    let fast = hirom4m || args.iter().any(|s| s == "--fastrom");
    let count = if args.iter().any(|s| s == "--count") {
        crate::flag_value(args, "--count")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|n| (6..=256).contains(n))
            .ok_or("--count expects 6 through 256")?
    } else {
        WIDE_DRAFT_POSITIONS
    };
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    if args.iter().any(|s| s == "--dry-run") {
        convert::convert_stock(&model, &tok, &out, false, true)?;
        return Ok(format!(
            "dry-run terminal{}, {count} positions -> {}",
            if hirom4m { " (4 MiB HiROM)" } else { "" },
            out.display()
        ));
    }
    let temp = Scratch::new("terminal")?;
    convert::convert_stock(&model, &tok, temp.path(), false, false)?;
    let pack = layout::from_tables(temp.path())?;
    let tokenizer = crate::ref_model::Tokenizer::load(&temp.path().join("tokenizer.bin"))?;
    let rows = crate::tools::dispatch_rows(&tokenizer)?;
    let mut rom = forward_image(
        repo,
        temp.path(),
        &pack,
        fast,
        &rows,
        ForwardMode::Keyboard {
            dry: args.iter().any(|a| a == "--dry"),
            positions: count,
            tokenizer: &tokenizer,
        },
    )?;
    if hirom4m {
        rom = crate::boards::wrap_fastrom_lorom_to_hirom4m(&rom)?;
    } else {
        sfc::preflight(&rom)?;
    }
    crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    Ok(format!(
        "{}: {} bytes, {count} positions{}, SHA-256 {}",
        out.display(),
        rom.len(),
        if hirom4m { ", 4 MiB FastROM HiROM ($31)" } else { "" },
        sfc::sha256_hex(&rom)
    ))
}

#[path = "packed_attention.rs"]
mod packed_attention;

#[path = "context_ring.rs"]
pub(crate) mod context_ring;

#[path = "ferry_post.rs"]
pub(crate) mod ferry_post;

#[path = "saved_replay.rs"]
pub(crate) mod saved_replay;

#[path = "station_head.rs"]
pub(crate) mod station_head;
#[path = "terminal_decode.rs"]
pub(crate) mod terminal_decode;
#[path = "terminal_starters.rs"]
mod terminal_starters;
#[path = "station_play.rs"]
mod station_play;
#[path = "cancel_controls.rs"]
pub(crate) mod cancel_controls;
#[path = "boot_check.rs"]
pub(crate) mod boot_check;
#[path = "scene_budget.rs"]
pub(crate) mod scene_budget;
#[path = "playtest_routes.rs"]
pub(crate) mod playtest_routes;

pub fn sequence(repo: &Path, args: &[String]) -> Result<String, String> {
    if args.iter().any(|s|s=="--dialogue-pad") {
        let buttons=|frame|match frame {
            16..=21=>1<<11,
            30..=35=>1<<1,
            44..=49=>(1<<10)|(1<<11),
            80..=85=>1<<3,
            _=>0,
        };
        return sequence_case(repo,args,Some(("OWL",buttons,80)));
    }
    if args.iter().any(|s| s == "--cache-traffic") {
        return packed_attention::run(repo, args);
    }
    if args.iter().any(|s| s == "--phrase-pad") {
        return sequence_case(repo, args, Some(terminal_starters::PHRASE));
    }
    if args.iter().any(|s| s == "--starter-pad") {
        let mut receipts = Vec::new();
        for route in terminal_starters::ROUTES {
            receipts.push(sequence_case(repo, args, Some(route))?);
        }
        return Ok(receipts.join("\n"));
    }
    if args.iter().any(|s| s == "--cancel-pad") {
        return sequence_case(repo, args, Some(("AQ", cancel_buttons, 250)));
    }
    if args.iter().any(|s| s == "--live-pad") {
        // Only A is held across two frames in each cycle. Each new edge
        // commits Q at the initial cursor, exercising held-button debounce.
        let only_a = |frame: u32| match frame {
            15..=22 | 45..=53 => 1 << 8,
            80..=83 => 1 << 3,
            _ => 0,
        };
        let first = sequence_case(repo, args, Some(("AS", editor_buttons, 110)))?;
        let second = sequence_case(repo, args, Some(("QQ", only_a, 80)))?;
        return Ok(format!("{first}\n{second}"));
    }
    sequence_case(repo, args, None)
}

pub(crate) fn editor_buttons(frame: u32) -> u16 {
    match frame {
        15..=19 => 1 << 5,                     // Down to A.
        30..=37 | 60..=65 | 90..=96 => 1 << 8, // Type A, S, then replace S.
        45..=50 => 1 << 7,                     // Right to S.
        75..=80 => 1,                          // B erases the last letter.
        110..=114 => 1 << 3,                   // Start submits.
        _ => 0,
    }
}

fn cancel_buttons(frame: u32) -> u16 {
    match frame {
        150..=163 | 190..=194 => 1, // Cancel inference, then erase S after releasing B.
        215..=220 => 1 << 8,       // Append Q to the retained A.
        250..=254 => 1 << 3,
        _ => editor_buttons(frame),
    }
}

type KeyboardReplay = (&'static str, fn(u32) -> u16, u32);

fn sequence_case(
    repo: &Path,
    args: &[String],
    replay: Option<KeyboardReplay>,
) -> Result<String, String> {
    checked_sequence(repo, args, replay, None)
}

pub(crate) fn probe_cart(
    repo: &Path,
    args: &[String],
    probe: &crate::int_replies::cart::Probe,
) -> Result<String, String> {
    checked_sequence(repo, args, None, Some(probe))
}

fn checked_sequence(
    repo: &Path,
    args: &[String],
    replay: Option<KeyboardReplay>,
    probe: Option<&crate::int_replies::cart::Probe>,
) -> Result<String, String> {
    let live = replay.is_some();
    let dialogue=args.iter().any(|s|s=="--dialogue-pad");
    if live && args.iter().any(|s| s == "--prompt") {
        return Err("--live-pad takes controller input, omit --prompt".into());
    }
    // Live and --emu receipts iterate installed cores and require two independent
    // matches. --core is intentionally unsupported so a single-core CI job cannot
    // look correct while the dual-core gate still fails.
    if flag_path(args, "--core").is_some() {
        return Err(
            "sequence does not take --core; install Snes9x and Mesen-S (for example via TOKENS4SNES_LIBRETRO) so two independent receipts are available"
                .into(),
        );
    }
    let count = match args.iter().position(|a| a == "--count") {
        Some(i) => args
            .get(i + 1)
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|v| (2..=256).contains(v))
            .ok_or("--count expects 2 through 256")?,
        None if dialogue => 47,
        None if args.iter().any(|s| s == "--phrase-pad") => WIDE_DRAFT_POSITIONS,
        None if live => 6,
        None => 4,
    };
    let mappings: &[bool] = match args.iter().position(|a| a == "--mapping") {
        None => &[false, true],
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some("slow") => &[false],
            Some("fast") => &[true],
            _ => return Err("--mapping expects slow or fast".into()),
        },
    };
    let dir = Scratch::new("sequence")?;
    let model =
        crate::flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok =
        crate::flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let expected = crate::flag_value(args,"--model-sha256").unwrap_or_else(||sfc::EXPECTED_MODEL_SHA256.into());
    let receipt = convert::convert_candidate(&model, &tok, dir.path(), &expected)?;
    let pack = layout::from_tables(dir.path())?;
    let tokenizer = crate::ref_model::Tokenizer::load(&dir.path().join("tokenizer.bin"))?;
    if dialogue && count<32 {return Err("dialogue needs at least 32 positions".into());}
    let opening="The owl said, \"";
    let prompt = if let Some((text, _, _)) = replay {
        tokenizer.encode(if dialogue {opening} else {text}, true, false)
    } else if let Some(probe) = probe {
        let encoded = tokenizer.encode(&probe.text, true, false);
        probe.check_prompt(&encoded, count)?;
        encoded
    } else if let Some(i) = args.iter().position(|a| a == "--prompt") {
        tokenizer.encode(args.get(i + 1).ok_or("--prompt needs text")?, true, false)
    } else {
        vec![1]
    };
    if prompt.len() > usize::from(count) {
        return Err(format!(
            "{} prompt IDs exceed the {count} position budget",
            prompt.len()
        ));
    }
    if replay.is_some_and(|(text, _, _)| text.len() > 3) && count < WIDE_DRAFT_POSITIONS {
        return Err("eight-cell editor requires --count 11 or greater".into());
    }
    let scene = match args.iter().position(|a| a == "--scene-prefix") {
        None => None,
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some(mode @ ("cold" | "dma")) => Some(mode),
            _ => return Err("--scene-prefix expects cold or dma".into()),
        },
    };
    if scene.is_some() && (live || !(2..=16).contains(&prompt.len())) {
        return Err("--scene-prefix requires a fixed prompt of 2 through 16 IDs".into());
    }
    let resident = scene == Some("dma");
    let restored = if resident { prompt.len() - 1 } else { 0 };
    let skipped = if live || scene.is_some() { prompt.len() - 1 } else { 0 };
    let dispatch = crate::tools::dispatch_rows(&tokenizer)?;
    let mut reference = IntTransformer::load(dir.path())?;
    let mut choices = Vec::new();
    let mut residuals = Vec::new();
    let (mut token, mut ids, mut logits) = (1, Vec::new(), Vec::new());
    let dry = args.iter().any(|a| a == "--dry");
    if dry && scene.is_some() { return Err("--dry supports cold sequences and the keyboard".into()); }
    let mut history = Vec::new();
    for pos in 0..usize::from(count) {
        token = prompt.get(pos).copied().unwrap_or(token);
        logits = reference.forward_layers(token, pos, &mut residuals);
        if let Some(probe) = probe {
            probe.check_logits(pos, &logits)?;
        }
        history.push(token);
        if dry {
            let mut adjusted = logits.clone();
            crate::decoding_eval::dry(&mut adjusted, &history);
            token = reference.sample_next(&adjusted, 1, 16, 0, &[], false).0;
        } else {
            token = reference.sample_next(&logits, 1, 16, 0, &[], false).0;
        }
        ids.push(token);
        choices.push(crate::tools::rank_dispatch(&logits, &dispatch)?);
    }
    let cache = reference.pack_prefix_kv(usize::from(count))?;
    if let Some(probe) = probe {
        probe.check_sequence(&ids, &cache)?;
    }
    let blob = if resident {
        crate::prefix::scene_blob(&prompt, reference.pack_prefix_kv(prompt.len())?, &receipt.model_sha256)?
    } else {
        Vec::new()
    };
    let mut lines = Vec::new();
    let mut snapshots = Vec::new();
    if probe.is_some() {
        for (name, path) in emu::installed_cores() {
            if matches!(name, "snes9x" | "mesen-s") {
                let core = emu::CoreSnapshot::new(&path)?;
                lines.push(format!("Core {name} SHA-256 {}", core.sha256));
                snapshots.push((name, core));
            }
        }
        if snapshots.len() != 2 || snapshots[0].1.sha256 == snapshots[1].1.sha256 {
            return Err("probe-cart requires distinct Snes9x and Mesen-S cores".into());
        }
    }
    for &fast in mappings {
        let rom = forward_image(
            repo,
            dir.path(),
            &pack,
            fast,
            &dispatch,
            if live {
                ForwardMode::Keyboard {
                    dry: args.iter().any(|a| a == "--dry"),
                    positions: count,
                    tokenizer: &tokenizer,
                }
            } else if resident {
                ForwardMode::Resident { positions: count, prompt: &prompt, blob: &blob, model_sha: &receipt.model_sha256, night: None }
            } else if scene.is_some() {
                ForwardMode::SceneCold { positions: count, prompt: &prompt }
            } else {
                ForwardMode::Sequence {
                    dry: args.iter().any(|a| a == "--dry"),
                    positions: count,
                    prompt: &prompt,
                }
            },
        )?;
        let mode = if fast { "FastROM" } else { "SlowROM" };
        if resident {
            lines.push(format!("{mode}: RKV1 {} bytes in bank 14, {restored} prefill positions bypassed", blob.len()));
        }
        if !live && !resident {
            let cpu = Cpu::sequence(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
                count,
            )?;
            if dry { check_dry_scores(&cpu.wram, &logits, &history)?; }
            verify_sequence(&cpu.wram, &ids, &cache, &logits, skipped, 0)?;
            verify_tool_trace(&cpu.wram, &choices, skipped, 0)?;
            let crc = verify_layer_trace(&cpu.wram, &residuals, &ids, prompt.len(), 0)?;

            lines.push(format!(
                "{mode} {}: input {prompt:?}, continuation {:?}, {} cache bytes and final 512 logits match. Layer receipts and running CRC {crc:04X} match",
                sfc::sha256_hex(&rom), &ids[prompt.len()-1..],
                cache.len()
            ));
        }
        let (best, gap) = choices[prompt.len() - 1];
        let route = if gap >= crate::tools::HALF_NAT_Q9 {
            "accept first token"
        } else {
            "request phrase scoring"
        };
        lines.push(format!(
            "{mode}: prompt proposes {}, margin {gap} Q9, {route}",
            crate::tools::tool_name(best)
        ));
        if live || scene.is_some() || args.iter().any(|a| a == "--emu") {
            let mut cores = 0;
            for (name, path) in emu::installed_cores() {
                let path = if probe.is_some() {
                    let Some((_, core)) = snapshots.iter().find(|(n, _)| *n == name) else { continue };
                    core.path.as_path()
                } else { path.as_path() };
                if !path.is_file() || (live && name == "bsnes") {
                    continue;
                }
                if replay.is_some_and(|(text, _, _)| text == "FOG") && args.iter().any(|s| s == "--starter-pad") {
                    terminal_starters::preview(path, &rom, true)?;
                }
                if args.iter().any(|s| s == "--phrase-pad") {
                    terminal_starters::check_phrase(path, &rom, None, count >= 32)?;
                }
                let run = if let Some((draft, buttons, _)) = replay {
                    emu::inspected_turn(path, &rom, count, draft, buttons)?
                } else {
                    emu::drive_sequence(path, &rom, count, name == "snes9x", None)?
                };
                if run.wram.is_empty() {
                    continue;
                }
                if dry { check_dry_scores(&run.wram, &logits, &history)?; }
                verify_sequence(&run.wram, &ids, &cache, &logits, skipped, restored)?;
                verify_tool_trace(&run.wram, &choices, skipped, restored)?;
                let crc = verify_layer_trace(&run.wram, &residuals, &ids, prompt.len(), restored)?;
                if let Some((text, _, submit_frame)) = replay {
                    if run.wram.get(0x1f70..0x1f72) != Some(&(text.len() as u16).to_le_bytes())
                        || run.wram.get(0x1f72..0x1f72 + text.len()) != Some(text.as_bytes())
                    {
                        return Err(format!("{name} keyboard text differs"));
                    }
                    let ids_base = if count >= WIDE_DRAFT_POSITIONS { 0x3240 } else { 0x1f76 };
                    for (i, &id) in prompt.iter().enumerate() {
                        if run.wram.get(ids_base + 2 * i..ids_base + 2 * i + 2)
                            != Some(&(id as u16).to_le_bytes())
                        {
                            return Err(format!("{name} keyboard tokenizer ID {i} differs"));
                        }
                    }
                    let sent = if dialogue { opening } else { "" };
                    let first_index = prompt.len() - 1;
                    let first_text = tokenizer.decode(prompt[first_index], ids[first_index]);
                    let partial = emu::drive(
                        path,
                        &rom,
                        Some((0x1f42, 1)),
                        1500 * u32::from(count),
                        false,
                        replay.map(|(_, buttons, _)| buttons),
                    )?;
                    if partial.wram.get(0x10) == Some(&1) || partial.frames >= run.frames {
                        return Err(format!("{name} first fragment did not precede completion"));
                    }
                    emu::reading_page(
                        partial.frame.as_ref().ok_or("missing first fragment")?,
                        text, sent,
                        Some(&first_text),
                        prompt.len(),
                        usize::from(count),
                    )?;
                    lines.push(format!("{mode} {name}: T1/T2 matched, first decoded piece {first_text:?} visible by emulator frame {}, Start supplied at zero-based frame {submit_frame}", partial.frames));
                    let mut decoded = String::new();
                    let mut previous = *prompt.last().ok_or("missing prompt")?;
                    for &id in &ids[prompt.len() - 1..] {
                        if id != 1 && id != 2 {
                            decoded.push_str(&tokenizer.decode(previous, id));
                        }
                        previous = id;
                    }
                    emu::reading_page(
                        run.frame.as_ref().ok_or("missing terminal frame")?,
                        text, sent,
                        Some(&decoded),
                        usize::from(count),
                        usize::from(count),
                    )?;
                    if name=="snes9x" && let Some(path)=flag_path(args,"--capture") {
                        crate::scene_tiles::publish_capture(&emu::crop_black(run.frame.as_ref().ok_or("missing terminal frame")?),&path)?;
                    }
                    lines.push(format!("{mode} {name}: keyboard {text}, decoded {decoded:?} framebuffer matched, cartridge prefix {prompt:?}, continuation {:?}, ROM {}", &ids[prompt.len()-1..], sfc::sha256_hex(&rom)));
                } else {
                    lines.push(format!("{mode} {name}: T1/T2 matched after {} frames, {} generated IDs, CRC {crc:04X}, {} KV bytes, ROM {}", run.frames, count as usize + 1 - prompt.len(), cache.len(), sfc::sha256_hex(&rom)));
                }
                cores += 1;
            }
            if cores < 2 {
                return Err("need two independent sequence receipts".into());
            }
        }
    }
    Ok(lines.join("\n"))
}

/// Deterministic fixture for the kernel tests and independent CI cartridge.
pub(crate) fn synthetic_pack(dir: &Path) -> Result<layout::Packed, String> {
    let weights: Vec<_> = (0..convert::WEIGHT_BYTES)
        .map(|i| (i.wrapping_mul(31) ^ (i >> 4) ^ (i >> 11)) as u8)
        .collect();
    let mut scales = Vec::new();
    for m in convert::matrix_shapes() {
        scales.extend((0..m.n_out).map(|i| 128 + (i % 127) as u8));
        scales.extend((0..m.n_out).map(|i| 11 + (i % 4) as u8));
    }
    let norms: Vec<_> = (0..convert::NORM_BYTES / 2)
        .flat_map(|i| [2048_i16, -512, 4096, 3072][i % 4].to_le_bytes())
        .collect();
    let luts = convert::build_luts();
    for (file, data) in [
        ("weights.i8", &weights),
        ("scales.u8", &scales),
        ("norms.i16", &norms),
        ("luts.bin", &luts),
    ] {
        fs::write(dir.join(file), data).map_err(|e| e.to_string())?;
    }
    layout::plan(&weights, &scales, &norms, &luts, &[1])
}

fn check_dry_scores(ram: &[u8], logits: &[i16], history: &[usize]) -> Result<(), String> {
    let mut adjusted = logits.to_vec();
    crate::decoding_eval::dry(&mut adjusted, history);
    for (i, &expected) in adjusted.iter().enumerate() {
        let off = 0x3400 + i * 2;
        if ram.get(off..off + 2) != Some(&expected.to_le_bytes()) {
            return Err(format!("DRY-adjusted logit {i} differs"));
        }
    }
    Ok(())
}

fn synthetic_dry(repo: &Path, core: &Path, tables: &Path, pack: &layout::Packed) -> Result<(), String> {
    // The final suffix has six tokens and an earlier continuation above ID 255.
    let prompt = [1,2,3,4,5,6,7,401,2,3,4,5,6,7];
    let rom = forward_image(repo, tables, pack, false, &[0,7,511,200,4],
        ForwardMode::Sequence { dry: true, positions: prompt.len() as u16, prompt: &prompt })?;
    let run = emu::drive_sequence(core, &rom, prompt.len() as u16, false, None)?;
    let mut model = IntTransformer::load(tables)?;
    let mut logits = Vec::new();
    let mut ids = Vec::new();
    for (pos,&id) in prompt.iter().enumerate() {
        logits = model.forward(id,pos);
        let mut adjusted = logits.clone();
        crate::decoding_eval::dry(&mut adjusted, &prompt[..=pos]);
        ids.push(model.sample_next(&adjusted,1,16,0,&[],false).0);
    }
    check_dry_scores(&run.wram, &logits, &prompt)?;
    verify_sequence(&run.wram, &ids, &model.pack_prefix_kv(prompt.len())?, &logits, 0, 0)?;
    let capped = logits[401].saturating_sub(6720);
    if capped == logits[401] || run.wram.get(0x3400+802..0x3402+802) != Some(&capped.to_le_bytes()) {
        return Err("native DRY did not reach its capped six-token penalty".into());
    }
    Ok(())
}

/// Cross-check the complete ROM-to-WRAM transfer on a core with normal power-on RAM.
pub(crate) fn synthetic_prefix(repo: &Path, core: &Path) -> Result<String, String> {
    let scratch = Scratch::new("synthetic-prefix")?;
    let pack = synthetic_pack(scratch.path())?;
    synthetic_dry(repo, core, scratch.path(), &pack)?;
    let mut fixture_model=IntTransformer::load(scratch.path())?;
    let scores=fixture_model.forward(1,0);
    let mut ranked: Vec<_>=(0..512).collect();
    ranked.sort_by_key(|&i| scores[i]);
    let close=ranked.windows(5).min_by_key(|w|i32::from(scores[w[4]])-i32::from(scores[w[0]])).unwrap();
    let close: [usize;5]=close.try_into().unwrap();
    let actions=close.map(|id| vec![430,id,7,490,3,511]);
    if crate::tools::rank_dispatch(&scores,&close)?.1 >= crate::tools::HALF_NAT_Q9 { return Err("synthetic fixture lacks a close call".into()); }
    replay_action_rows(repo,scratch.path(),&pack,core,&[1],&actions,&close)?;
    let model_sha = sfc::sha256_hex(&pack.image);
    let prompt = [1, 31, 257, 400];
    let count = 6;
    let dispatch = [0, 7, 511, 200, 4];
    let mut model = IntTransformer::load(scratch.path())?;
    let mut residuals = Vec::new();
    let mut ids = Vec::new();
    let mut choices = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1;
    for pos in 0..count {
        logits = model.forward_layers(
            prompt.get(pos).copied().unwrap_or(next),
            pos,
            &mut residuals,
        );
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
        choices.push(crate::tools::rank_dispatch(&logits, &dispatch)?);
    }
    let cache = model.pack_prefix_kv(count)?;
    let prefix_cache = model.pack_prefix_kv(prompt.len())?;
    let blob = crate::prefix::scene_blob(&prompt, prefix_cache.clone(), &model_sha)?;
    let mut rom = forward_image(
        repo,
        scratch.path(),
        &pack,
        false,
        &dispatch,
        ForwardMode::Resident {
            positions: count as u16,
            prompt: &prompt,
            blob: &blob,
            model_sha: &model_sha,
            night: None,
        },
    )?;
    let restored = prompt.len() - 1;
    let check_load = |image: &[u8]| -> Result<(), String> {
        let boot = emu::drive(core, image, Some((0x1f46, restored as u8)), 16, false, None)?;
        verify_cached_positions(&boot.wram, &prefix_cache, prompt.len())
    };
    check_load(&rom)?;
    let run = emu::drive_sequence(core, &rom, count as u16, false, None)?;
    verify_sequence(&run.wram, &ids, &cache, &logits, restored, restored)?;
    verify_tool_trace(&run.wram, &choices, restored, restored)?;
    let crc = verify_layer_trace(&run.wram, &residuals, &ids, prompt.len(), restored)?;
    let digest = sfc::sha256_hex(&rom);
    // A changed byte in the final saved slot would be overwritten by replaying
    // the last token. Check it before inference as well as the finished cache.
    rom[14 * 32768 + blob.len() - 3] ^= 1;
    sfc::fix_lorom_checksum(&mut rom)?;
    match check_load(&rom) {
        Err(message) if message == "KV differs at position 3, layer 4" => {}
        other => return Err(format!("unexpected corrupted prefix result: {other:?}")),
    }
    let tokenizer = crate::ref_model::Tokenizer { vocab: vec![b"the sea.".to_vec();512], scores: vec![1.0;512] };
    let mut receipts = Vec::new();
    let silent = crate::ref_model::Tokenizer { vocab: vec![b" ".to_vec(); 512], scores: vec![1.0; 512] };
    for (fast, board, tokenizer, language) in [
        (false, sfc::MidnightBoard::Live, &tokenizer, Language::English),
        (true, sfc::MidnightBoard::FastLive, &tokenizer, Language::English),
        (true, sfc::MidnightBoard::FastLive, &tokenizer, Language::Japanese),
        (false, sfc::MidnightBoard::Live, &silent, Language::Japanese),
        (false, sfc::MidnightBoard::Live, &silent, Language::English),
    ] {
        let script = RadioScript { cold_prefix: false, repo, tokenizer, language, cutoffs: &[] };
        let night = forward_image(
            repo, scratch.path(), &pack, fast, &dispatch,
            ForwardMode::Resident {
                positions: 7, prompt: &prompt, blob: &blob, model_sha: &model_sha, night: Some(script),
            },
        )?;
        sfc::midnight_board(&night, board)?;
        sfc::preflight(&night)?;
        crate::midnight::verify_filing_routes(repo, core, &night, language)?;
        receipts.push(verify_night(core, &night, IntTransformer::load(scratch.path())?, script, &prompt, 4, None)?);
        if fast && matches!(language, Language::English) {
            let (first, _, ready) = verify_radio_draw(core, &night, IntTransformer::load(scratch.path())?, script, &prompt, 4, (55, None))?;
            receipts.push(first);
            receipts.push(verify_radio_draw(core, &night, IntTransformer::load(scratch.path())?, script, &prompt, 4, (55, Some(ready + 60)))?.0);
        }
    }
    // Drive a real scene request through the cold backend. Corrupt just
    // the unused ROM prefix to prove it cannot supply the checked cache.
    let cold_script = RadioScript { cold_prefix: true, repo, tokenizer: &tokenizer, language: Language::English, cutoffs: &[] };
    let mut cold = forward_image(repo, scratch.path(), &pack, true, &dispatch,
        ForwardMode::Resident { positions: count as u16, prompt: &prompt, blob: &blob, model_sha: &model_sha, night: Some(cold_script) })?;
    cold[14 * 32768 + 44..14 * 32768 + 44 + prefix_cache.len()].fill(0xa5);
    sfc::fix_lorom_checksum(&mut cold)?;
    let cold_run = emu::drive_pad(core, &cold, Some((0x10, 1)), 12000, crate::midnight::listen_buttons)?;
    verify_sequence(&cold_run.wram, &ids, &cache, &logits, restored, 0)?;
    verify_layer_trace(&cold_run.wram, &residuals, &ids, prompt.len(), 0)?;
    receipts.push(format!("The cold receiver recomputed every prefix position with a poisoned ROM blob, full T1/T2 parity at field {}.", cold_run.frames));
    let night_proof = receipts.join("\n");
    Ok(format!(
        "Synthetic resident prefix {digest}: {} DMA bytes, {} KV bytes at completion, token CRC {crc:04X}; changed exponent rejected. {night_proof}",
        prefix_cache.len(),
        cache.len()
    ))
}

const SYNTHETIC_POSITIONS: usize = 17;
const SYNTHETIC_DISPATCH: [usize; 5] = [0, 7, 511, 200, 4];

fn synthetic_terminal_rom(
    repo: &Path, tables: &Path, pack: &layout::Packed,
) -> Result<(Vec<u8>, crate::ref_model::Tokenizer), String> {
    // Long pieces exercise wrapping, spaces and the fallback glyph even
    // with only three generated IDs. Reserve single-letter keyboard inputs.
    let mut vocab: Vec<_> = (0..512)
        .map(|i| format!("ring {i} bell ").into_bytes())
        .collect();
    vocab[0] = b"ring the bell three times. then play a song! listen for the echo across the quiet harbor bay. ".to_vec();
    for (id, text) in [(400, " "), (401, "A"), (402, "S"), (403, "  ")] {
        vocab[id] = text.as_bytes().to_vec();
    }
    let tok = crate::ref_model::Tokenizer {
        vocab,
        scores: vec![1.0; 512],
    };
    let rom = forward_image(
        repo, tables, pack, false, &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard {
            dry: false, positions: SYNTHETIC_POSITIONS as u16, tokenizer: &tok,
        },
    )?;
    sfc::preflight(&rom)?;
    Ok((rom, tok))
}

/// The keyboard and decode selector run before inference. Reuse the source-only
/// terminal fixture so gallery CI can reproduce the stock editor without weights.
pub(crate) fn synthetic_editor_capture(
    repo: &Path,
    core: &Path,
    capture: &Path,
    scribe: &Path,
) -> Result<String, String> {
    let scratch = Scratch::new("terminal-editor")?;
    let pack = synthetic_pack(scratch.path())?;
    let (rom, _) = synthetic_terminal_rom(repo, scratch.path(), &pack)?;
    terminal_decode::controls(core, &rom, Some(capture), Some(scribe))?;
    Ok(format!(
        "Terminal editor {} at field 59, FOG and temperature two",
        sfc::sha256_hex(&rom)
    ))
}

/// Called after mesen-s-check has verified the selected core's library name.
pub(crate) fn synthetic_phrase_editor(repo: &Path, core: &Path) -> Result<String, String> {
    let scratch = Scratch::new("synthetic-editor")?;
    let pack = synthetic_pack(scratch.path())?;
    let (rom, tok) = synthetic_terminal_rom(repo, scratch.path(), &pack)?;
    terminal_decode::fixture(core,&rom,&tok,scratch.path())?;
    let chat_receipt=chat_check::synthetic(repo,scratch.path(),&pack,core)?;
    let desk = forward_image(repo, scratch.path(), &pack, false, &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard { dry: false, positions: 32, tokenizer: &tok })?;
    terminal_starters::openings(core, &desk, &tok)?;
    station_play::synthetic_guide(repo, scratch.path(), &pack, &tok, core)?;
    let published = repo.join("docs/screens/terminal-phrase.png");
    terminal_starters::check_phrase(core, &rom, Some(&published), false)?;
    Ok(format!("{chat_receipt}\nSynthetic terminal {}: eight-cell controller route passed, cancelled draft matched the published Mesen-S framebuffer at field 338", sfc::sha256_hex(&rom)))
}

pub(crate) fn synthetic_terminal(repo: &Path, core: &Path) -> Result<String, String> {
    const POSITIONS: usize = SYNTHETIC_POSITIONS;
    let scratch = Scratch::new("synthetic-terminal")?;
    let pack = synthetic_pack(scratch.path())?;
    let chat_receipt=chat_check::synthetic(repo,scratch.path(),&pack,core)?;
    let (rom, tok) = synthetic_terminal_rom(repo, scratch.path(), &pack)?;
    terminal_decode::fixture(core,&rom,&tok,scratch.path())?;
    let desk = forward_image(repo, scratch.path(), &pack, false, &SYNTHETIC_DISPATCH,
        ForwardMode::Keyboard { dry: false, positions: 32, tokenizer: &tok })?;
    terminal_starters::openings(core, &desk, &tok)?;
    station_play::synthetic_guide(repo, scratch.path(), &pack, &tok, core)?;
    let dispatch = SYNTHETIC_DISPATCH;
    let prompt = tok.encode("AS", true, false);
    let mut model = IntTransformer::load(scratch.path())?;
    // Force a wide margin by assigning the winning row and four lower rows
    // to distinct legal actions. The source-only CI ROM uses its real logits.
    let (base,_) = crate::tools::prefill(&mut model,&prompt)?;
    let mut ranked:Vec<_>=(0..512).collect();
    ranked.sort_by_key(|&i|base[i]);
    let legal=[ranked[511],ranked[0],ranked[1],ranked[2],ranked[3]];
    if crate::tools::rank_dispatch(&base,&legal)?.1 < crate::tools::HALF_NAT_Q9 {return Err("synthetic action desk needs a wide margin".into());}
    let actions=legal.map(|id|vec![400,id,17,7,399,300]);
    let desk=forward_image(repo,scratch.path(),&pack,true,&legal,ForwardMode::ActionDesk{policy:None,tokenizer:&tok,actions:&actions})?;
    sfc::preflight(&desk)?;
    terminal_starters::preview(core, &rom, false)?;
    terminal_starters::check_desk(core, &desk)?;
    terminal_starters::check_phrase(core, &rom, None, false)?;
    let accepted=emu::drive(core,&desk,None,3040,false,Some(accept_as))?;
    let frame=accepted.frame.as_ref().ok_or("missing synthetic action receipt")?;
    for (row,line) in [(4,"AS"),(7,"CLEAR CHOICE"),(10,"SEE"),(13,"REPLY  ON"),(15,"ACCEPTED    B  EDIT"),(17,"X  FOLLOW UP")] { emu::terminal_text_row(frame,row,line)?; }
    if accepted.wram[0x38b0..0x38b4]!=[2,0,1,0] {return Err("synthetic action was not confirmed".into());}
    let scoring=emu::drive(core,&desk,None,3090,false,Some(follow_as))?;
    if scoring.wram.get(0x38b0)!=Some(&0) {return Err("synthetic follow-up finished before its wait was checked".into());}
    follow_up_scoring(scoring.frame.as_ref().ok_or("missing synthetic follow-up wait")?)?;
    let follow = emu::drive(core, &desk, Some((0x38b0,3)), 60_000, false, Some(follow_as))?;
    let mut history = prompt.clone();
    history.extend(&crate::tools::observation_ids(&tok)[0]);
    verify_action_round(scratch.path(), &history, &actions, &legal, &desk, &follow)?;
    model.reset_cache();
    let mut ids = Vec::new();
    let mut residuals = Vec::new();
    let mut choices = Vec::new();
    let mut logits = Vec::new();
    let mut next = 1;
    for pos in 0..POSITIONS {
        let input = prompt.get(pos).copied().unwrap_or(next);
        logits = model.forward_layers(input, pos, &mut residuals);
        next = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        ids.push(next);
        choices.push(crate::tools::rank_dispatch(&logits, &dispatch)?);
    }
    // The first Start has been accepted. B interrupts the actual model before
    // its first classifier. Holding B through the return must keep both letters.
    for (frames, hint, note) in [
        (118, "WRITING  B EDIT", ""),
        (180, "A TYPE  B ERASE  START RUN", emu::TERMINAL_STOPPED),
    ] {
        let state = emu::drive(core, &rom, None, frames, false, Some(cancel_buttons))?;
        let picture = state.frame.as_ref().ok_or("missing cancel replay frame")?;
        emu::terminal_text_row(picture, 1, hint)?;
        emu::terminal_text_row(picture, 3, "AS")?;
        emu::terminal_text_row(picture, 4, note)?;
        if frames == 118 {
            // The writing footer replaces the starter and decoding hints.
            for (row, line) in [(13, ""), (15, emu::TERMINAL_WRITING_FOOTER), (19, "")] {
                emu::terminal_text_row(picture, row, line)?;
            }
        }
    }
    let run = emu::inspected_turn(core, &rom, POSITIONS as u16, "AS", editor_buttons)?;
    verify_sequence(&run.wram, &ids, &model.pack_prefix_kv(POSITIONS)?, &logits, prompt.len()-1, 0)?;
    verify_tool_trace(&run.wram, &choices, prompt.len()-1, 0)?;
    let crc = verify_layer_trace(&run.wram, &residuals, &ids, prompt.len(), 0)?;
    let output = &ids[prompt.len() - 1..];
    let text: String = output.iter().map(|&id| tok.decode(0, id)).collect();
    if text.chars().count() <= 480 {
        return Err(format!("synthetic continuation {output:?} only reached {} characters", text.chars().count()));
    }
    let partial = emu::drive(
        core,
        &rom,
        Some((0x1f42, 1)),
        1500 * POSITIONS as u32,
        false,
        Some(editor_buttons),
    )?;
    if partial.wram.get(0x10) == Some(&1) || partial.frames >= run.frames {
        return Err("synthetic terminal did not stream an intermediate frame".into());
    }
    emu::terminal_picture(
        partial.frame.as_ref().ok_or("missing intermediate frame")?,
        "AS",
        &tok.decode(0, output[0]),
        prompt.len(),
        POSITIONS,
    )?;
    let frame = run
        .frame
        .as_ref()
        .ok_or("missing synthetic terminal framebuffer")?;
    emu::terminal_picture(frame, "AS", &text, POSITIONS, POSITIONS)?;
    if emu::terminal_picture(frame, "AS", &text, POSITIONS - 1, POSITIONS).is_ok() {
        return Err("synthetic terminal accepted a stale context gauge".into());
    }
    if emu::terminal_picture(frame, "QQ", &text, POSITIONS, POSITIONS).is_ok() {
        return Err("synthetic terminal accepted a stale prompt".into());
    }
    Ok(format!(
        "{chat_receipt}\nSynthetic terminal ROM {} frame {}: AS, prefix {prompt:?}, generated {output:?}, CRC {crc:04X}, decoded {text:?}; five layers, cache, logits and framebuffer matched",
        sfc::sha256_hex(&rom),
        run.frames
    ))
}

#[path = "weight_bus.rs"]
mod weight_bus;

pub fn first_token(repo: &Path, args: &[String]) -> Result<String, String> {
    let temp = Scratch::new("first-token")?;
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    convert::convert_stock(&model, &tok, temp.path(), false, false)?;
    let pack = layout::from_tables(temp.path())?;
    let mut reference = IntTransformer::load(temp.path())?;
    let logits = reference.forward(1, 0);
    let kv = reference.pack_prefix_kv(1)?;
    let token = reference.sample_next(&logits, 1, 16, 0, &[], false).0;
    let tokenizer = crate::ref_model::Tokenizer::load(&temp.path().join("tokenizer.bin"))?;
    let dispatch = crate::tools::dispatch_rows(&tokenizer)?;
    let (best, gap) = crate::tools::rank_dispatch(&logits, &dispatch)?;
    let route = if gap >= crate::tools::HALF_NAT_Q9 {
        "first token"
    } else {
        "request phrase scoring"
    };
    let mut lines = Vec::new();
    for fast in [false, true] {
        let tools_only = args.iter().any(|s| s == "--tools-only");
        let rom = forward_image(
            repo,
            temp.path(),
            &pack,
            fast,
            &dispatch,
            ForwardMode::First { tools_only },
        )?;
        let audit_bus = args.iter().any(|arg| arg == "--bus-audit");
        let execute = if audit_bus { Cpu::first_position_traced } else { Cpu::first_position };
        let cpu = execute(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )?;
        verify_first(&cpu.wram, &logits, &kv, token, &dispatch, tools_only)?;
        if audit_bus {
            lines.push(weight_bus::verify(&cpu, fast)?);
            if fast {
                let [disabled, low_code] = weight_bus::reset_twins(&rom)?;
                for (name, bytes) in [("data alias", weight_bus::low_data_twin(&rom)?), ("MEMSEL off", disabled), ("opcode alias", low_code)] {
                    let twin = Cpu::first_position_traced(&bytes, &RunOptions { fast: false, nmi_at: None, bad_nmi: false })?;
                    verify_first(&twin.wram, &logits, &kv, token, &dispatch, tools_only)?;
                    let failure = weight_bus::verify(&twin, true).err().ok_or("parity-preserving twin passed the bus audit")?;
                    lines.push(format!("Parity-preserving {name} control: {failure}"));
                }
            }
        }
        let mode = if fast { "FastROM" } else { "SlowROM" };
        let result = if tools_only {
            "5 tool logits match".to_string()
        } else {
            format!("512 logits and greedy token {token} match")
        };
        lines.push(format!(
            "{mode} {}: five KV records, {result}. Tool {} gap {gap} Q9: {route}",
            sfc::sha256_hex(&rom),
            crate::tools::tool_name(best)
        ));
        if args.iter().any(|arg| arg == "--emu") {
            let mut matches = 0;
            for (name, path) in emu::installed_cores() {
                let run = emu::run_core(&path, &rom, 0x10, 1, 1500, name == "snes9x")?;
                if run.wram.is_empty() {
                    continue;
                }
                verify_first(&run.wram, &logits, &kv, token, &dispatch, tools_only)?;
                matches += 1;
                lines.push(format!("{mode} {name}: matched after {} frames", run.frames));
            }
            if matches < 2 {
                return Err(format!(
                    "only {matches} independent cores returned first-position results"
                ));
            }
        }
    }
    Ok(lines.join("\n"))
}

fn compare_vector_pair(
    wram: &[u8],
    base: usize,
    first: &[i16],
    second: &[i16],
    saturation: usize,
    label: &str,
) -> Result<(), String> {
    let count = first.len() + second.len();
    let bytes = wram
        .get(base..base + 2 * (count + 1))
        .ok_or_else(|| format!("missing {label} result"))?;
    let words = bytes.as_chunks::<2>().0;
    for (i, (&bytes, &expected)) in words[..count]
        .iter()
        .zip(first.iter().chain(second))
        .enumerate()
    {
        if i16::from_le_bytes(bytes) != expected {
            return Err(format!("{label} differs at word {i}"));
        }
    }
    if usize::from(u16::from_le_bytes(words[count])) != saturation {
        return Err(format!("{label} saturation differs"));
    }
    Ok(())
}

fn compare_kv(wram: &[u8], keys: &[i16], values: &[i16], sat: usize) -> Result<(), String> {
    if (keys.len(), values.len()) != (32, 32) {
        return Err("wrong KV reference shape".into());
    }
    compare_vector_pair(wram, 0xd00, keys, values, sat, "KV")
}

fn compare_rope(wram: &[u8], query: &[i16], keys: &[i16], sat: usize) -> Result<(), String> {
    if (query.len(), keys.len()) != (64, 32) {
        return Err("wrong rotary reference shape".into());
    }
    compare_vector_pair(wram, 0xe00, query, keys, sat, "RoPE")
}

fn compare_packed(wram: &[u8], query: &[u8], kv: &[u8]) -> Result<(), String> {
    if wram.get(0x1000..0x1042) != Some(query) {
        return Err("packed query or scale differs".into());
    }
    if wram.get(0x1100..0x1144) != Some(kv) {
        return Err("packed KV record differs".into());
    }
    Ok(())
}

fn compare_ff(w: &[u8], trace: &crate::ref_model::ProjectionInput) -> Result<(), String> {
    for (base, expected) in [
        (0x1800, &trace.ffn_hidden[0]),
        (0x1960, &trace.ffn_hidden[1]),
        (0x1d10, &trace.gated),
        (0x1e80, &trace.layer_end),
    ] {
        let got = w
            .get(base..base + 2 * expected.len())
            .ok_or("missing feed-forward output")?
            .as_chunks::<2>()
            .0;
        if !got
            .iter()
            .map(|&v| i16::from_le_bytes(v))
            .eq(expected.iter().copied())
        {
            return Err(format!(
                "feed-forward trace differs at window offset {base:04x}, lane {:?}",
                got.iter()
                    .zip(expected)
                    .position(|(&b, &v)| i16::from_le_bytes(b) != v)
            ));
        }
    }
    let packed = w.get(0x1510..0x15be).ok_or("missing gated activation")?;
    if !packed.iter().copied().eq(trace
        .bytes
        .iter()
        .map(|&v| v as u8)
        .chain([trace.scale.0, trace.scale.1]))
    {
        return Err("gated activation bytes or scales differ".into());
    }
    for (i, &count) in trace.ffn_clamps.iter().enumerate() {
        if w.get(0x650 + 2 * i..0x652 + 2 * i) != Some(&(count as u16).to_le_bytes()) {
            return Err(format!("feed-forward saturation {i} differs"));
        }
    }
    Ok(())
}

fn compare_bos(w: &[u8], expected: [&[i16]; 3], clamps: [usize; 3]) -> Result<(), String> {
    for (i, (base, values)) in [0x1180, 0x1400, 0x1480]
        .into_iter()
        .zip(expected)
        .enumerate()
    {
        let got = w
            .get(base..base + 128)
            .ok_or("missing BOS result")?
            .as_chunks::<2>()
            .0;
        if !got
            .iter()
            .map(|&v| i16::from_le_bytes(v))
            .eq(values.iter().copied())
        {
            return Err(format!("BOS attention stage {i} differs"));
        }
        let at = 0x1500 + 2 * i;
        if w.get(at..at + 2) != Some(&(clamps[i] as u16).to_le_bytes()) {
            return Err(format!("BOS stage {i} saturation differs"));
        }
    }
    Ok(())
}

fn compare_norm(wram: &[u8], expected: &[i8], scale: (u8, u8)) -> Result<(), String> {
    let got = wram.get(0x0b80..0x0bc0).ok_or("missing RMSNorm output")?;
    if !got.iter().copied().eq(expected.iter().map(|&v| v as u8))
        || wram.get(0xa2..0xa6) != Some(&[scale.0, 0, scale.1, 0])
    {
        return Err(format!(
            "RMSNorm mismatch: cartridge scale {:?}, host {scale:?}, first differing lane {:?}",
            wram.get(0xa2..0xa6),
            got.iter().zip(expected).position(|(&a, &b)| a != b as u8)
        ));
    }
    Ok(())
}

fn compare_embedding(wram: &[u8], expected: &[i16], saturation: usize) -> Result<(), String> {
    let words = wram
        .get(0x0a00..0x0a82)
        .ok_or("missing embedding output")?
        .as_chunks::<2>()
        .0;
    if expected.len() != 64
        || !words[..64]
            .iter()
            .zip(expected)
            .all(|(&word, &v)| i16::from_le_bytes(word) == v)
        || usize::from(u16::from_le_bytes(words[64])) != saturation
    {
        return Err("embedding Q11 row or saturation count differs from the reference".into());
    }
    Ok(())
}

fn compare_scaled(wram: &[u8], q: &[i16], f: &[i16], sat: usize) -> Result<(), String> {
    let bytes = wram
        .get(0x900..0xa00)
        .ok_or("scaled result window missing")?;
    for (i, (raw, &want)) in bytes
        .as_chunks::<2>()
        .0
        .iter()
        .zip(q.iter().chain(f))
        .enumerate()
    {
        let got = i16::from_le_bytes(*raw);
        if got != want {
            return Err(format!("scaled row {i}: got {got}, expected {want}"));
        }
    }
    if usize::from(u16::from_le_bytes([wram[0x92], wram[0x93]])) != sat {
        return Err(format!("scaled saturation count differs from {sat}"));
    }
    Ok(())
}

fn compare(wram: &[u8], sums: &[i32]) -> Result<(), String> {
    if wram.get(0x10) != Some(&1) {
        return Err("projection did not finish".into());
    }
    let result = wram
        .get(0x400..0x400 + 3 * sums.len())
        .ok_or("projection window outside WRAM")?;
    for (i, (bytes, &want)) in result.as_chunks::<3>().0.iter().zip(sums).enumerate() {
        let got = mac::decode_acc(u16::from_le_bytes([bytes[0], bytes[1]]), bytes[2]);
        if got != want {
            return Err(format!("projection sum {i}: got {got}, expected {want}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_rejects_core_flag_so_dual_core_discovery_stays_required() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let err = sequence(
            &repo,
            &[
                "--live-pad".into(),
                "--count".into(),
                "6".into(),
                "--mapping".into(),
                "fast".into(),
                "--core".into(),
                "/tmp/missing_libretro.so".into(),
            ],
        )
        .unwrap_err();
        assert!(
            err.contains("sequence does not take --core"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn projection_timing_checks_fields_and_counts_repeated_coordinates() {
        let mut start = Stamp::decode(&[0, 0, 10, 0, 18, 0, 0]).unwrap();
        let mut end = Stamp::decode(&[2, 0, 10, 0, 18, 0, 0]).unwrap();
        assert_eq!(start.span(&end, 3).unwrap(), 524);
        assert!(start.span(&end, 1).is_err());
        end.field = 1;
        assert!(start.span(&end, 3).is_err());
        start.v = 221;
        end.v = 231;
        assert_eq!(start.span(&end, 2).unwrap(), 272);
        assert!(Stamp::decode(&[0, 0, 10, 0, 225, 0, 0]).is_err());
        assert!(Stamp::decode(&[0, 0, 10, 0, 42, 0, 0x10]).is_err());
    }

    #[test]
    fn both_mirrors_read_the_complete_packed_weight_ranges() {
        let dir = Scratch::new("projection-banks").unwrap();
        let repo = crate::rombuild::repo_root_from_manifest();
        let mut weights = (0..convert::WEIGHT_BYTES)
            .map(|n| (n ^ (n >> 8)) as u8)
            .collect::<Vec<_>>();
        let mut scales = vec![0; convert::SCALE_BYTES];
        let mut offset = 0;
        for matrix in convert::matrix_shapes() {
            for i in 0..matrix.n_out {
                scales[offset + i] = [0, 127, 128, 255][i % 4];
                scales[offset + matrix.n_out + i] = [0, 4, 10, 13, 15, 18, 24, 42][(i / 4) % 8];
            }
            offset += 2 * matrix.n_out;
        }
        weights[511 * 64..512 * 64].copy_from_slice(&[-128_i8 as u8, 127, 1, 0].repeat(16));
        scales[511] = 255;
        scales[512 + 511] = 7;
        let pack = layout::plan(
            &weights,
            &scales,
            &[2; convert::NORM_BYTES],
            &[3; convert::LUT_BYTES],
            &[4; 6227],
        )
        .unwrap();
        let wq: Vec<i8> = weights[32768..32768 + 4096]
            .iter()
            .map(|&x| x as i8)
            .collect();
        let w2_start = 32768 + 4096 + 2048 + 2048 + 4096 + 11008 + 11008;
        let w2: Vec<i8> = weights[w2_start..w2_start + 11008]
            .iter()
            .map(|&x| x as i8)
            .collect();
        for (fast, wram_dp, caller_state) in [
            (false, false, false), (false, true, false), (true, false, false), (true, true, false),
            (false, true, true), (true, false, true),
        ] {
            let opts = Build {
                fast,
                wram_dp,
                caller_state,
                from_token: false,
                display: wram_dp,
                timed: true,
                phase: None,
                kernel: Kernel::Chain,
                packed: Some(&pack),
                token: 511,
                position: 0,
                scales: Some([(255, 8), (217, 13)]),
            };
            let (rom, sums) = build(
                &repo,
                dir.path(),
                &opts,
                [(&wq, &[17; 64]), (&w2, &[-29; 172])],
            )
            .unwrap();
            let cpu = Cpu::run_traced(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )
            .unwrap();
            check_banks(&cpu, &pack, fast, true, false, false).unwrap();
            if caller_state {
                check_caller(&cpu.wram).unwrap();
            }
            check_embedding_reads(&cpu, &pack, fast, 511).unwrap();
            assert!(check_embedding_reads(&cpu, &pack, fast, 510).is_err());
            let want_embedding = [i16::MIN, i16::MAX, 4080, 0].repeat(16);
            compare_embedding(&cpu.wram, &want_embedding, 32).unwrap();
            assert!(compare_embedding(&cpu.wram, &want_embedding, 31).is_err());
            assert!(check_banks(&cpu, &pack, !fast, true, false, false).is_err());
            compare(&cpu.wram, &sums).unwrap();
            let mut sat = 0;
            let want: Vec<i16> = sums
                .iter()
                .enumerate()
                .map(|(row, &sum)| {
                    let (mx, ex, q) = if row < 64 { (255, 8, 9) } else { (217, 13, 11) };
                    let mw = [0, 127, 128, 255][row % 4];
                    let ew = [0, 4, 10, 13, 15, 18, 24, 42][(row % 64 / 4) % 8];
                    crate::ref_model::rescale_acc(i64::from(sum), mx, ex, mw, ew, q, &mut sat)
                })
                .collect();
            assert!(sat > 0 && sat < 128);
            compare_scaled(&cpu.wram, &want[..64], &want[64..], sat).unwrap();
            assert!(compare_scaled(&cpu.wram, &want[..64], &want[64..], sat + 1).is_err());
        }
    }

    #[test]
    fn synthetic_bos_layer_matches_the_full_forward_pass() {
        let dir = Scratch::new("full-bos-layer").unwrap();
        let pack = synthetic_pack(dir.path()).unwrap();
        let mut model = IntTransformer::load(dir.path()).unwrap();
        let [q, f] = model.projection_inputs(1, 0);
        assert!(f.gated.iter().any(|&v| v != 0));

        let opts = Build {
            position: 0,
            token: 1,
            scales: Some([q.scale, f.scale]),
            packed: Some(&pack),
            kernel: Kernel::Chain,
            phase: None,
            fast: true,
            wram_dp: true,
            caller_state: false,
            timed: false,
            display: false,
            from_token: true,
        };
        let repo = crate::rombuild::repo_root_from_manifest();
        let (rom, sums) = build(
            &repo,
            dir.path(),
            &opts,
            [
                (&model.layers[0].wq.w, &q.bytes),
                (&model.layers[0].w2.w, &f.bytes),
            ],
        )
        .unwrap();
        let cpu = Cpu::run_traced(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )
        .unwrap();
        check_banks(&cpu, &pack, true, true, true, true).unwrap();
        compare(&cpu.wram, &sums).unwrap();
        compare_ff(&cpu.wram, &f).unwrap();
        let mut damaged = cpu.wram;
        damaged[0x1e80 + 126] ^= 1;
        assert!(compare_ff(&damaged, &f).is_err());

        let mut residuals = Vec::new();
        let logits = model.forward_layers(1, 0, &mut residuals);
        let kv = model.pack_prefix_kv(1).unwrap();
        let token = model.sample_next(&logits, 1, 16, 0, &[], false).0;
        let dispatch = [0, 7, 511, 200, 4];
        for tools_only in [false, true] {
            let rom = forward_image(
                &repo,
                dir.path(),
                &pack,
                true,
                &dispatch,
                ForwardMode::First { tools_only },
            )
            .unwrap();
            let cpu = Cpu::first_position_traced(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )
            .unwrap();
            verify_first(&cpu.wram, &logits, &kv, token, &dispatch, tools_only).unwrap();
            weight_bus::verify(&cpu, true).unwrap();
            if !tools_only {
                let low = weight_bus::low_data_twin(&rom).unwrap();
                let [disabled, low_code] = weight_bus::reset_twins(&rom).unwrap();
                for image in [low, disabled, low_code] {
                    let twin = Cpu::first_position_traced(&image, &RunOptions { fast: false, nmi_at: None, bad_nmi: false }).unwrap();
                    verify_first(&twin.wram, &logits, &kv, token, &dispatch, false).unwrap();
                    assert!(weight_bus::verify(&twin, true).unwrap_err().contains("packed read at"));
                }
            }
            let mut addresses = vec![0x18800 + 67, 0x1800 + 9, 0x1c04, 0x1c0a, 0x1c0c];
            if !tools_only {
                addresses.extend([0x1800 + 1023, 0x1c00]);
            }
            for address in addresses {
                let mut damaged = cpu.wram.clone();
                damaged[address] ^= 1;
                assert!(
                    verify_first(&damaged, &logits, &kv, token, &dispatch, tools_only).is_err()
                );
            }
        }
        let next_logits = model.forward_layers(7, 1, &mut residuals);
        let next = model.sample_next(&next_logits, 1, 16, 0, &[], false).0;
        let cache = model.pack_prefix_kv(2).unwrap();
        let rom = forward_image(
            &repo,
            dir.path(),
            &pack,
            true,
            &dispatch,
            ForwardMode::Sequence {
                dry: false,
                positions: 2,
                prompt: &[1, 7],
            },
        )
        .unwrap();
        let cpu = Cpu::sequence(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
            2,
        )
        .unwrap();
        verify_sequence(&cpu.wram, &[token, next], &cache, &next_logits, 0, 0).unwrap();
        // Resume only the second synthetic position. CI can check the
        // packed bus observation without a checkpoint file or emulator.
        let resumed = Cpu::cache_replay(&rom, &crate::cpu::CacheReplay {
            position: 1, token: 7, crc: 0xffff, prior: &cache[..340],
        }).unwrap();
        verify_sequence(&resumed.wram, &[token, next], &cache, &next_logits, 0, 1).unwrap();
        verify_layer_trace(&resumed.wram, &residuals, &[token, next], 2, 1).unwrap();
        assert_eq!(resumed.cache_traffic.unwrap().finish(), packed_attention::expected_traffic(&cache).unwrap());

        let choices = [&logits, &next_logits]
            .map(|scores| crate::tools::rank_dispatch(scores, &dispatch).unwrap());
        verify_tool_trace(&cpu.wram, &choices, 0, 0).unwrap();
        verify_layer_trace(&cpu.wram, &residuals, &[token, next], 2, 0).unwrap();
        for address in [0xc800 + 2 * 5 * 64 * 2 - 1, 0x2082] {
            let mut damaged = cpu.wram.clone();
            damaged[address] ^= 1;
            assert!(verify_layer_trace(&damaged, &residuals, &[token, next], 2, 0).is_err());
        }
        let mut wrong_route = cpu.wram.clone();
        wrong_route[0x2000 + 6 + 4] ^= 1;
        assert!(verify_tool_trace(&wrong_route, &choices, 0, 0).is_err());
        for offset in [0x4000, 0x18800 + 135, 0x1f52, 0x1800 + 1023] {
            let mut corrupted = cpu.wram.clone();
            corrupted[offset] ^= 1;
            assert!(verify_sequence(&corrupted, &[token, next], &cache, &next_logits, 0, 0).is_err());
        }
    }

    #[test]
    fn long_trace_checks_each_layer_and_keeps_raw_milestones() {
        let mut ram = vec![0; 128 * 1024];
        let ids: Vec<_> = (0..256).collect();
        let mut residuals = Vec::new();
        let mut token_crc = 0xffff;
        for &pos in &ids {
            token_crc = crate::ref_model::crc16_update_token(token_crc, pos as u16);
            ram[0x2600+pos*2..0x2602+pos*2].copy_from_slice(&token_crc.to_le_bytes());
            for layer in 0..5 {
                let words: Vec<_> = (0..64).map(|i| (pos*320+layer*64+i) as i16).collect();
                let raw: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                let crc = crate::ref_model::crc16_ccitt(&raw, 0xffff);
                let at = 0x1cc00 + (pos*5+layer)*2;
                ram[at..at+2].copy_from_slice(&crc.to_le_bytes());
                if let Some(slot) = match pos { 0..=15 => Some(pos), 84 => Some(16), 255 => Some(17), _ => None } {
                    let at = 0xc800 + (slot*5+layer)*128;
                    ram[at..at+128].copy_from_slice(&raw);
                }
                residuals.extend(words);
            }
        }
        assert_eq!(verify_layer_trace(&ram, &residuals, &ids, 1, 0).unwrap(), token_crc);
        for at in [0x1cc00+(123*5+3)*2, 0xc800+(16*5+4)*128+127, 0xc800+17*640, 0x27ff] {
            ram[at] ^= 1;
            assert!(verify_layer_trace(&ram, &residuals, &ids, 1, 0).is_err());
            ram[at] ^= 1;
        }
    }

    #[test]
    fn token_drives_the_full_normalized_query() {
        let dir = Scratch::new("token-query").unwrap();
        let repo = crate::rombuild::repo_root_from_manifest();
        let luts = convert::build_luts();
        let mut reference = IntTransformer::from_luts(&luts).unwrap();
        let gains: Vec<i16> = (0..64)
            .map(|i| [i16::MIN, 2048, -8192, 32767][i % 4])
            .collect();
        let mut norms = vec![0; convert::NORM_BYTES];
        for (out, &v) in norms.as_chunks_mut::<2>().0.iter_mut().zip(&gains) {
            out.copy_from_slice(&v.to_le_bytes());
        }
        let mut weights = vec![0; convert::WEIGHT_BYTES];
        let mut scales = vec![0; convert::SCALE_BYTES];
        let wq: Vec<_> = (0..4096).map(|i| (i * 17 + i / 64) as i8).collect();
        for (a, &b) in weights[32768..].iter_mut().zip(&wq) {
            *a = b as u8;
        }
        scales[1024..1088].fill(201);
        scales[1088..1152].fill(13);
        let w2 = vec![0; 64 * 172];
        let kv_start = 32768 + 4096;
        let kv: Vec<_> = (0..4096).map(|i| (i * 31 + i / 11) as i8).collect();
        for (a, &b) in weights[kv_start..].iter_mut().zip(&kv) {
            *a = b as u8;
        }
        for start in [1152, 1216] {
            scales[start..start + 32].fill(173);
            scales[start + 32..start + 64].fill(10);
        }
        let output_weights: Vec<i8> = (0..4096).map(|i| (i * 11 + i / 5) as i8).collect();
        for (a, &b) in weights[kv_start + 4096..].iter_mut().zip(&output_weights) {
            *a = b as u8;
        }
        scales[1280..1344].fill(193);
        scales[1344..1408].fill(10);
        for (token, exponent, position) in [(0, 11, 0), (1, 11, 1), (511, 7, 255), (511, 7, 0)] {
            let mut embedding = Vec::new();
            let mut esat = 0;
            for i in 0..64 {
                let byte = match token {
                    0 => 0,
                    1 => {
                        if i == 3 {
                            1
                        } else {
                            0
                        }
                    }
                    _ => [127, -128, 1, -1][i % 4],
                };
                weights[64 * token + i] = byte as u8;
                let val =
                    crate::ref_model::rshift_round_signed(i64::from(byte) * 255, exponent - 11);
                embedding.push(crate::ref_model::clamp_i16(val, &mut esat));
            }
            scales[token] = 255;
            scales[512 + token] = exponent as u8;
            let pack = layout::plan(&weights, &scales, &norms, &luts, &[1]).unwrap();
            reference.other_sat = 0;
            let (bytes, m, e) = reference.rmsnorm_quant(&embedding, &gains);
            let opts = Build {
                from_token: true,
                display: false,
                wram_dp: false,
                caller_state: false,
                fast: false,
                timed: false,
                phase: None,
                kernel: Kernel::Chain,
                packed: Some(&pack),
                token,
                position,
                scales: Some([(0, 0), (0, 0)]),
            };
            let (rom, sums) =
                build(&repo, dir.path(), &opts, [(&wq, &bytes), (&w2, &[0; 172])]).unwrap();
            let cpu = Cpu::run_traced(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )
            .unwrap();
            compare_norm(&cpu.wram, &bytes, (m, e)).unwrap();
            assert!(compare_norm(&cpu.wram, &bytes, (m.wrapping_add(1), e)).is_err());
            assert_eq!(
                u16::from_le_bytes([cpu.wram[0xbc0], cpu.wram[0xbc1]]) as usize,
                reference.other_sat
            );
            let mut sat = 0;
            let query: Vec<_> = sums[..64]
                .iter()
                .map(|&sum| {
                    crate::ref_model::rescale_acc(i64::from(sum), m, e, 201, 13, 9, &mut sat)
                })
                .collect();
            let mut kv_sat = 0;
            let expected: Vec<_> = kv
                .as_chunks::<64>()
                .0
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let raw = mac::dot(row, &bytes);
                    crate::ref_model::rescale_acc(
                        i64::from(raw),
                        m,
                        e,
                        173,
                        10,
                        if i < 32 { 9 } else { 11 },
                        &mut kv_sat,
                    )
                })
                .collect();
            let mut rotated_q = query.clone();
            let mut rotated_k = expected[..32].to_vec();
            let before = reference.other_sat;
            reference.rope_inplace(&mut rotated_q, 8, opts.position);
            reference.rope_inplace(&mut rotated_k, 4, opts.position);
            let pack_vector = |v: &[i16], bits| {
                let (values, m, e) = reference.quantize_vec_i16(v, bits);
                values
                    .into_iter()
                    .map(|v| v as u8)
                    .chain([m, e])
                    .collect::<Vec<_>>()
            };
            let packed_q = pack_vector(&rotated_q, 9);
            let mut packed_kv = pack_vector(&rotated_k, 9);
            packed_kv.extend(pack_vector(&expected[32..], 11));
            compare_packed(&cpu.wram, &packed_q, &packed_kv).unwrap();
            if position == 0 {
                let mut counts = [0; 3];
                let v = &packed_kv[34..];
                let weight = crate::ref_model::av_pw(255, v[32], v[33], v[33]);
                let mix: Vec<i16> = (0..64)
                    .map(|lane| {
                        let acc = weight * i64::from(v[lane / 16 * 8 + lane % 8] as i8);
                        crate::ref_model::clamp_i16(
                            crate::ref_model::rshift_round_signed(acc, i32::from(v[33]) - 11),
                            &mut counts[0],
                        )
                    })
                    .collect();
                let (act, m, e) = reference.quantize_vec_i16(&mix, 11);
                let wo: Vec<_> = output_weights
                    .as_chunks::<64>()
                    .0
                    .iter()
                    .map(|row| {
                        crate::ref_model::rescale_acc(
                            i64::from(mac::dot(row, &act)),
                            m,
                            e,
                            193,
                            10,
                            11,
                            &mut counts[1],
                        )
                    })
                    .collect();
                let residual: Vec<_> = embedding
                    .iter()
                    .zip(&wo)
                    .map(|(&a, &b)| {
                        crate::ref_model::clamp_i16(i64::from(a) + i64::from(b), &mut counts[2])
                    })
                    .collect();
                compare_bos(&cpu.wram, [&mix, &wo, &residual], counts).unwrap();
                counts[2] += 1;
                assert!(compare_bos(&cpu.wram, [&mix, &wo, &residual], counts).is_err());
            }
            packed_kv[67] ^= 1;
            assert!(compare_packed(&cpu.wram, &packed_q, &packed_kv).is_err());
            let rsat = reference.other_sat - before;
            compare_rope(&cpu.wram, &rotated_q, &rotated_k, rsat).unwrap();
            assert!(compare_rope(&cpu.wram, &rotated_q, &rotated_k, rsat + 1).is_err());
            compare_kv(&cpu.wram, &expected[..32], &expected[32..], kv_sat).unwrap();
            assert!(compare_kv(&cpu.wram, &expected[..32], &expected[32..], kv_sat + 1).is_err());
            check_banks(&cpu, &pack, false, true, true, opts.position == 0).unwrap();
            compare_scaled(&cpu.wram, &query, &[0; 64], sat).unwrap();
            compare(&cpu.wram, &sums).unwrap();
            compare_embedding(&cpu.wram, &embedding, esat).unwrap();
            check_embedding_reads(&cpu, &pack, false, token).unwrap();
        }
    }

    #[test]
    fn both_mappings_match_positive_and_negative_overflows() {
        let dir = Scratch::new("projection-test").unwrap();
        let repo = crate::rombuild::repo_root_from_manifest();
        let wq = vec![127; 64 * 64];
        let w2 = vec![-127; 64 * 172];
        for (fast, kernel) in [false, true]
            .into_iter()
            .flat_map(|fast| [Kernel::Textbook, Kernel::Word, Kernel::Chain].map(|k| (fast, k)))
        {
            let (rom, sums) = build(
                &repo,
                dir.path(),
                &Build {
                    fast,
                    wram_dp: false,
                    caller_state: false,
                    from_token: false,
                    display: false,
                    timed: false,
                    phase: None,
                    kernel,
                    packed: None,
                    token: 0,
                    position: 0,
                    scales: None,
                },
                [(&wq, &[127; 64]), (&w2, &[127; 172])],
            )
            .unwrap();
            let mut cpu = Cpu::run(
                &rom,
                &RunOptions {
                    fast: false,
                    nmi_at: None,
                    bad_nmi: false,
                },
            )
            .unwrap();
            compare(&cpu.wram, &sums).unwrap();
            cpu.wram[0x4c0 + 2] ^= 1;
            assert!(compare(&cpu.wram, &sums).unwrap_err().contains("sum 64"));
        }
    }
}
