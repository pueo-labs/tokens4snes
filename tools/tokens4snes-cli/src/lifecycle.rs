//! Check the released version-one lifecycle case bytes with two direct pages.
use crate::{
    cpu::{Cpu, RunOptions},
    emu, rombuild, sfc,
};
use std::path::Path;

const CASES: &str = include_str!("../../../test/abi/lifecycle-v1.txt");
const EXPECTED: [(&str, usize); 8] = [
    ("not-ready", 3),
    ("bad-argument", 3),
    ("context-full", 3),
    ("admit", 2),
    ("busy-preserved", 5),
    ("read-once", 3),
    ("cancel", 1),
    ("epoch-wrap", 2),
];

pub(crate) fn compare(wram: &[u8]) -> Result<(), String> {
    let mut lines = CASES
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    if lines.next() != Some("lifecycle 1 8") {
        return Err("unsupported lifecycle cases".into());
    }
    let mut offset = 0x400;
    for (name, len) in EXPECTED {
        let mut row = lines
            .next()
            .ok_or("missing lifecycle case")?
            .split_whitespace();
        if row.next() != Some(name) {
            return Err(format!("missing lifecycle case {name}"));
        }
        for _ in 0..len {
            let expected = u8::from_str_radix(row.next().ok_or("short lifecycle case")?, 16)
                .map_err(|e| e.to_string())?;
            if wram.get(offset..offset + 2) != Some(&[expected, 0]) {
                return Err(format!("lifecycle {name} at WRAM ${offset:04X} differs"));
            }
            offset += 2;
        }
        if row.next().is_some() {
            return Err("trailing lifecycle case bytes".into());
        }
    }
    if lines.next().is_some()
        || wram.get(0x10) != Some(&1)
        || wram.get(0x18..0x1a) != Some(&((offset - 0x400) as u16).to_le_bytes())
    {
        return Err("incomplete or surplus lifecycle output".into());
    }
    Ok(())
}

pub(crate) fn check(repo: &Path, core: Option<&Path>) -> Result<String, String> {
    check_with_capture(repo, core, None)
}

pub(crate) fn check_with_capture(
    repo: &Path,
    core: Option<&Path>,
    capture: Option<&Path>,
) -> Result<String, String> {
    if capture.is_some() && core.is_none() {
        return Err("lifecycle --capture requires --core".into());
    }
    let mut reports = Vec::new();
    for (page, defs) in [(0x600, &[][..]), (0x1200, &["ALT_PAGE"][..])] {
        let rom =
            rombuild::diagnostic(repo, "bench_lifecycle.s", defs, b"TOKENS4SNES-LIFECYCLE\0")?;
        sfc::preflight(&rom)?;
        let wram = match core {
            Some(path) => emu::drive(path, &rom, Some((0x10, 1)), 12, false, None)?.wram,
            None => {
                Cpu::run(
                    &rom,
                    &RunOptions {
                        fast: false,
                        nmi_at: None,
                        bad_nmi: false,
                    },
                )?
                .wram
            }
        };
        compare(&wram)?;
        reports.push(format!("D=${page:04X} {}", sfc::sha256_hex(&rom)));
    }
    if let Some(core) = core {
        let rom = rombuild::diagnostic_layout(
            repo,
            "bench_lifecycle.s",
            &["ALT_PAGE", "BANKED_KIT"],
            b"TOKENS4SNES-LIFECYCLE\0",
            None,
            "cfg/lifecycle64.cfg",
        )?;
        sfc::preflight(&rom)?;
        let run = emu::drive(core, &rom, Some((0x10, 1)), 12, false, None)?;
        compare(&run.wram)?;
        if run.wram.get(0x22) != Some(&1) {
            return Err("lifecycle backend did not execute in program bank 01".into());
        }
        reports.push(format!(
            "cross-bank JSL, D=$1200 PBR=$01 {}",
            sfc::sha256_hex(&rom)
        ));
        reports.push(fragment_card(repo, core, capture)?);
    }
    Ok(format!(
        "8 lifecycle cases match with two direct pages: {}",
        reports.join(", ")
    ))
}

fn card_image(repo: &Path, defines: &[&str]) -> Result<Vec<u8>, String> {
    let rom = rombuild::diagnostic_layout(
        repo,
        "examples/fragment_card/card.s",
        defines,
        b"TOKENS4SNES-FRAGMENT-CARD\0",
        None,
        "cfg/lifecycle64.cfg",
    )?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_card(repo: &Path, args: &[String]) -> Result<String, String> {
    let fast = args.iter().any(|arg| arg == "--fastrom");
    let file = crate::flag_path(args, "--out").unwrap_or_else(|| {
        repo.join(if fast {
            "build/fragment-card-fast.sfc"
        } else {
            "build/fragment-card.sfc"
        })
    });
    if file.extension().and_then(|x| x.to_str()) != Some("sfc") {
        return Err("fragment card output must end in .sfc".into());
    }
    let rom = card_image(repo, if fast { &["FASTPATH"][..] } else { &[] })?;
    if !args.iter().any(|arg| arg == "--dry-run") {
        rombuild::publish_file(&file, &rom, args.iter().any(|arg| arg == "--force"))?;
    }
    Ok(format!("{}: {}", file.display(), sfc::sha256_hex(&rom)))
}

fn fragment_card(repo: &Path, core: &Path, capture: Option<&Path>) -> Result<String, String> {
    let mut play_frame = None;
    let mut receipts = Vec::new();
    for (fast, omit_guard, defines) in [
        (false, false, &[][..]),
        (false, true, &["OMIT_SCENE_CHECK"][..]),
        (true, false, &["FASTPATH"][..]),
        (true, true, &["FASTPATH", "OMIT_SCENE_CHECK"][..]),
    ] {
        let rom = card_image(repo, defines)?;
        let buttons = |field| match field {
            12..=14 | 40..=42 => 1 << 8,
            17..=19 => 1,
            _ => 0,
        };
        let fields: Vec<u32> = (8..=58).collect();
        let mut saw_old = false;
        let mut saw_new = false;
        emu::drive_pad_checkpoints(core, &rom, buttons, &fields, 0x1252, |run| {
            let ram = run.wram_prefix(0x1252)?;
            if fast && run.frames >= 15 && ram[0x1250..0x1252] != [0x80, 0x81] {
                return Err("fragment card did not run in its fast caller and kit banks".into());
            }
            let field = run.frames;
            let word = |at| u16::from_le_bytes([ram[at], ram[at + 1]]);
            let pic = emu::crop_black(run.frame.as_ref().ok_or("missing fragment card picture")?);
            if (pic.width, pic.height) != (256, 224) {
                return Err("fragment card viewport".into());
            }
            let mut old = 0;
            let mut new = 0;
            for (i, &[r, g, b]) in pic.rgb.iter().enumerate() {
                if b > 80 && r < 40 && g < 80 {
                    continue;
                }
                if !(128..136).contains(&(i % 256)) || !(110..121).contains(&(i / 256)) {
                    return Err(format!(
                        "fragment card painted outside its tile at field {field}, pixel {i}"
                    ));
                }
                if r > 140 && g < 90 && b < 90 {
                    old += 1;
                } else if r > 140 && g > 125 && b < 110 {
                    new += 1;
                } else {
                    return Err(format!("unknown card color {r}/{g}/{b}"));
                }
            }
            if !matches!(old, 0 | 64)
                || !matches!(new, 0 | 64)
                || (old != 0 && (!omit_guard || field < 20))
                || (new != 0 && field < 48)
            {
                return Err(format!(
                    "unexpected fragment at field {field} ({old} red, {new} gold)"
                ));
            }
            if capture.is_some() && fast && !omit_guard && field == 58 {
                play_frame = Some(emu::encode_png(&pic)?);
            }
            saw_old |= old == 64;
            saw_new |= new == 64;
            let expected = match field {
                // scene, queued scene, current epoch, queued epoch, uploads, drops, tile
                10 => Some((1, 0, 1, 0, 0, 0, 0)),
                15 => Some((1, 1, 1, 1, 0, 0, 0)),
                21 => Some((2, 1, 1, 1, 0, 0, 0)),
                36 => Some((
                    2,
                    1,
                    1,
                    1,
                    u16::from(omit_guard),
                    u16::from(!omit_guard),
                    u16::from(omit_guard),
                )),
                46 => Some((
                    2,
                    2,
                    1,
                    1,
                    u16::from(omit_guard),
                    u16::from(!omit_guard),
                    u16::from(omit_guard),
                )),
                58 => Some((
                    2,
                    2,
                    1,
                    1,
                    1 + u16::from(omit_guard),
                    u16::from(!omit_guard),
                    2,
                )),
                _ => None,
            };
            if let Some(want) = expected {
                let tile = if new == 64 {
                    2
                } else if old == 64 {
                    1
                } else {
                    0
                };
                let got = (
                    word(0x1240),
                    word(0x1242),
                    word(0x1202),
                    word(0x1244),
                    word(0x1248),
                    word(0x124a),
                    tile,
                );
                if got != want {
                    return Err(format!(
                        "fragment card field {field}: expected {want:?}, got {got:?}"
                    ));
                }
            }
            Ok(())
        })?;
        if saw_old != omit_guard || !saw_new {
            return Err("fragment card controls were not observable".into());
        }
        receipts.push(format!(
            "{} scene guard {} {}",
            if fast { "FastROM" } else { "SlowROM" },
            if omit_guard { "omitted" } else { "active" },
            sfc::sha256_hex(&rom)
        ));
    }
    if let Some(file) = capture {
        rombuild::publish_file(
            file,
            &play_frame.ok_or("missing verified fragment card capture")?,
            false,
        )?;
    }
    Ok(format!(
        "deferred VRAM card, reused epoch, pad scene change and framebuffer: {}",
        receipts.join(", ")
    ))
}
