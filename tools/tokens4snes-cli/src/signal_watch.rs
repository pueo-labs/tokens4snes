//! Signal Watch (#20 second Game Maker genre) + Notice Board regeneration/matrix check (#3).
//!
//! Exercises:
//! - Standalone `game-maker scaffold --project <dir> --genre signal-watch` (zero external links,
//!   admitted by `maker::admit_project`, consuming both `story_runtime.inc` and `wait_companion.inc`)
//! - Editing a station fact (`"BAROMETER DROPPED FAST"` -> `"PRESSURE FELL AT DAWN"`) with zero
//!   source patching of engine/build rules, verifying standalone build + all 4 evidence states
//!   (`0, 1, 2, 3`) + both endings (`HOLD CLEAR` vs `SOUND WARNING`) + live `B` cancel + `X`
//!   forecast resume + cold battery SRAM persistence on both Snes9x 1.63 and Mesen-S
//! - Notice Board (#3) full evidence/ending combination replay + edit survival across regeneration.

use crate::audit::find_tool;
use crate::macbench::run_tool;
use crate::scratch::Scratch;
use crate::{emu, flag_path, maker, notice, rombuild, sfc};
use std::fs;
use std::path::{Path, PathBuf};

const MARKER: &[u8] = b"TOKENS4SNES-SIGNAL-WATCH\0";
const CANARY_VAL: u16 = 0xac35;
const SRAM_8K: usize = 8 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_START: u16 = 1 << 3;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// WRAM status block in examples/signal_watch/watch.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_STATION: usize = 0x0201;
const W_CLUES: usize = 0x0202;
const W_ENDING: usize = 0x0203;
const W_VISITS: usize = 0x0204;
const W_FORECAST: usize = 0x0205;
const W_CANCELS: usize = 0x0206;
const W_SRAM_OK: usize = 0x0208;
const W_STALE_FRAG: usize = 0x0209;
const W_TEXT_CRC: usize = 0x0210;
const W_TEXT_BUF: usize = 0x0240;

pub(crate) const GENRE_FILES: &[(&str, &[u8])] = &[
    ("cfg/lorom32.cfg", include_bytes!("../../../cfg/lorom32.cfg")),
    ("src/hw.inc", include_bytes!("../../../src/hw.inc")),
    ("src/ppu_init.inc", include_bytes!("../../../src/ppu_init.inc")),
    (
        "src/story_runtime.inc",
        include_bytes!("../../../src/story_runtime.inc"),
    ),
    (
        "src/wait_companion.inc",
        include_bytes!("../../../src/wait_companion.inc"),
    ),
    (
        "examples/signal_watch/watch.s",
        include_bytes!("../../../examples/signal_watch/watch.s"),
    ),
];

/// Build standalone Signal Watch ROM strictly from inside `project` (zero repo escape).
pub(crate) fn build_project_rom(project: &Path) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("signal-watch-build")?;
    let obj = temp.path().join("watch.o");
    let linked = temp.path().join("watch.sfc");
    let src = project.join("examples/signal_watch/watch.s");
    let inc = project.join("src");
    let cfg = project.join("cfg/lorom32.cfg");

    run_tool(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            inc.to_str().ok_or("inc path not UTF-8")?,
            "-o",
            obj.to_str().ok_or("obj path not UTF-8")?,
            src.to_str().ok_or("src path not UTF-8")?,
        ],
    )?;
    run_tool(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path not UTF-8")?,
            "-o",
            linked.to_str().ok_or("out path not UTF-8")?,
            obj.to_str().ok_or("obj path not UTF-8")?,
        ],
    )?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked Signal Watch ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Signal Watch ROM missing marker".into());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_project_rom(repo)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} (LoROM 32K + 8K SRAM, {}, second game-maker genre signal-watch)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Verify a Signal Watch project across all 4 evidence combos, both endings, live B-cancel,
/// forecast resume, and cold battery SRAM persistence.
pub(crate) fn verify_project(
    project: &Path,
    core: &Path,
    expect_baro_text: &str,
) -> Result<(Vec<u8>, String), String> {
    let rom = build_project_rom(project)?;

    // 1. Matrix check across all 4 evidence states (0, 1, 2, 3) filing at Beacon (station 2):
    //    clues 0, 1, 2 -> ending 2 (HOLD CLEAR); clues 3 -> ending 1 (SOUND WARNING)!
    let routes: &[(u8, u8, &[u16])] = &[
        (0, 2, &[BTN_RIGHT, BTN_RIGHT, BTN_A]),
        (1, 2, &[BTN_A, BTN_RIGHT, BTN_RIGHT, BTN_A]),
        (2, 2, &[BTN_RIGHT, BTN_A, BTN_RIGHT, BTN_A]),
        (3, 1, &[BTN_A, BTN_RIGHT, BTN_A, BTN_RIGHT, BTN_A]),
    ];
    for &(want_clues, want_end, seq) in routes {
        let r = emu::drive_pad(core, &rom, None, 55, |f| {
            if f >= 10 && (f - 10).is_multiple_of(5) {
                let idx = ((f - 10) / 5) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        })?;
        let w = r.wram_prefix(0x0260)?;
        let canary = u16::from_le_bytes([w[W_CANARY], w[W_CANARY + 1]]);
        if canary != CANARY_VAL
            || w[W_READY] != 1
            || w[W_CLUES] != want_clues
            || w[W_ENDING] != want_end
        {
            return Err(format!(
                "Signal Watch matrix clues={want_clues} failed: ready={} clues={} end={} (want {want_end})",
                w[W_READY], w[W_CLUES], w[W_ENDING]
            ));
        }
    }

    // 2. Full edited-fact check + live B-cancel during X forecast + resume X forecast + SRAM save!
    //    Frame 10: A (Log -> clues=1)
    //    Frame 15: RIGHT (Barometer)
    //    Frame 20: A (inspect edited Barometer -> clues=3, W_TEXT_BUF has edited fact!)
    //    Frame 25: X (start live 5-step forecast)
    //    Frame 27..29: B (cancel mid-forecast -> W_CANCELS=1, W_STALE_FRAG=0, clues=3 intact!)
    //    Frame 36: X (resume live 5-step forecast -> completes by frame 44 -> W_FORECAST=1!)
    //    Frame 50: RIGHT (Harbor Beacon)
    //    Frame 55: A (file SOUND WARNING -> ending=1!)
    //    Frame 60: START (commit CRC-16 battery SRAM!)
    // First inspect just after Barometer read (frame 24) to verify edited text directly!
    let r_edit = emu::drive_pad(core, &rom, None, 25, |f| match f {
        10 => BTN_A,
        15 => BTN_RIGHT,
        20 => BTN_A,
        _ => 0,
    })?;
    let we = r_edit.wram_prefix(0x0260)?;
    let baro_text = std::str::from_utf8(&we[W_TEXT_BUF..W_TEXT_BUF + expect_baro_text.len()])
        .unwrap_or("");
    let text_crc = u16::from_le_bytes([we[W_TEXT_CRC], we[W_TEXT_CRC + 1]]);
    if baro_text != expect_baro_text || we[W_CLUES] != 3 {
        return Err(format!(
            "Signal Watch edited fact mismatch: got {baro_text:?} want {expect_baro_text:?} clues={}",
            we[W_CLUES]
        ));
    }

    let mut sram = vec![0xffu8; SRAM_8K];
    let r_full = emu::drive_battery(
        core,
        &rom,
        75,
        |f| match f {
            10 => BTN_A,
            15 => BTN_RIGHT,
            20 => BTN_A,
            25 => BTN_X,
            27..=29 => BTN_B,
            36 => BTN_X,
            50 => BTN_RIGHT,
            55 => BTN_A,
            60 => BTN_START,
            _ => 0,
        },
        &mut sram,
    )?;
    let wf = r_full.wram_prefix(0x0260)?;
    if wf[W_CLUES] != 3
        || wf[W_ENDING] != 1
        || wf[W_CANCELS] != 1
        || wf[W_STALE_FRAG] != 0
        || wf[W_FORECAST] != 1
    {
        return Err(format!(
            "Signal Watch cancel/resume/save failed: clues={} end={} canc={} stale={} fc={}",
            wf[W_CLUES], wf[W_ENDING], wf[W_CANCELS], wf[W_STALE_FRAG], wf[W_FORECAST]
        ));
    }

    // 3. Cold battery SRAM reboot -> restores station=2, clues=3, ending=1, visits=2, forecast=1!
    let mut sram_cold = sram;
    let r_cold = emu::drive_battery(core, &rom, 20, |_| 0, &mut sram_cold)?;
    let wc = r_cold.wram_prefix(0x0220)?;
    if wc[W_SRAM_OK] != 1
        || wc[W_STATION] != 2
        || wc[W_CLUES] != 3
        || wc[W_ENDING] != 1
        || wc[W_VISITS] != 2
        || wc[W_FORECAST] != 1
    {
        return Err(format!(
            "Signal Watch cold SRAM reload failed: ok={} st={} clues={} end={} visits={} fc={}",
            wc[W_SRAM_OK], wc[W_STATION], wc[W_CLUES], wc[W_ENDING], wc[W_VISITS], wc[W_FORECAST]
        ));
    }

    let summary = format!(
        "Signal Watch ROM {} verified: 4/4 evidence combos (0..2->HOLD CLEAR, 3->SOUND WARNING), edited fact {:?} (CRC ${text_crc:04x}), live B-cancel (stale=0) + X forecast resume, cold SRAM reload (visits=2).",
        &sfc::sha256_hex(&rom)[..12],
        expect_baro_text
    );
    Ok((rom, summary))
}

/// Dual-core check `maker-wave19-check --core <libretro.so>`: verifies #20 (second genre
/// scaffold/edit/verify with zero source patching) and #3 (Notice Board regeneration survival).
/// Scaffold the `signal-watch` starter under `temp` and edit one station fact.
fn scaffold_edited_watch(temp: &Path) -> Result<PathBuf, String> {
    let watch_proj = temp.join("harbor-watch");
    let _ = maker::run(&[
        "game-maker".into(),
        "scaffold".into(),
        "--genre".into(),
        "signal-watch".into(),
        "--project".into(),
        watch_proj.display().to_string(),
    ])?;
    let watch_src = watch_proj.join("examples/signal_watch/watch.s");
    let orig_w = fs::read_to_string(&watch_src).map_err(|e| e.to_string())?;
    let edited_w = orig_w.replace("BAROMETER DROPPED FAST", "PRESSURE FELL AT DAWN");
    if edited_w == orig_w {
        return Err("signal-watch starter missing expected editable fact".into());
    }
    rombuild::publish_file(&watch_src, edited_w.as_bytes(), true)?;
    Ok(watch_proj)
}

/// Scaffold the Notice Board starter under `temp` and edit one fact in the
/// source and in its captions.
fn scaffold_edited_notice(temp: &Path) -> Result<PathBuf, String> {
    let nb_proj = temp.join("notice-regen");
    let _ = maker::run(&[
        "game-maker".into(),
        "scaffold".into(),
        "--project".into(),
        nb_proj.display().to_string(),
    ])?;
    let nb_src = nb_proj.join("examples/notice_board/notice.s");
    let nb_cap = nb_proj.join("test/notice/captions.txt");
    for p in [&nb_src, &nb_cap] {
        let s = fs::read_to_string(p).map_err(|e| e.to_string())?;
        let ed = s.replace("A COPPER HANDLE BY THE LAMP", "BRASS HANDLE BY THE STOVE.");
        if ed == s {
            return Err(format!("missing Notice Board editable fact in {}", p.display()));
        }
        rombuild::publish_file(p, ed.as_bytes(), true)?;
    }
    Ok(nb_proj)
}

/// Labelled SHA-256 digests of the two edited cartridges `maker-wave19-check`
/// builds and verifies.
pub(crate) fn rom_digests(_repo: &Path) -> Result<Vec<(String, String)>, String> {
    let temp = Scratch::new("maker-wave19-digests")?;
    let watch = build_project_rom(&scaffold_edited_watch(temp.path())?)?;
    let notice = notice::image(&scaffold_edited_notice(temp.path())?, false)?;
    Ok(vec![
        ("edited signal-watch".to_string(), sfc::sha256_hex(&watch)),
        ("edited notice-board".to_string(), sfc::sha256_hex(&notice)),
    ])
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("maker-wave19-check requires --core <libretro.so>")?;
    let temp = Scratch::new("maker-wave19")?;

    // 1. #20: Scaffold second genre `signal-watch`, edit one station fact, verify via game-maker!
    let watch_proj = scaffold_edited_watch(temp.path())?;
    let watch_out = temp.path().join("harbor-watch-receipt");
    let _receipt_w = maker::run(&[
        "game-maker".into(),
        "verify".into(),
        "--project".into(),
        watch_proj.display().to_string(),
        "--core".into(),
        core.display().to_string(),
        "--out".into(),
        watch_out.display().to_string(),
    ])?;
    let watch_rom_bytes = fs::read(watch_out.join("signal-watch.sfc"))
        .map_err(|e| format!("missing signal-watch.sfc in receipt: {e}"))?;
    let (_, watch_summary) = verify_project(&watch_proj, &core, "PRESSURE FELL AT DAWN")?;

    // 2. #3: Notice Board edit survival across regeneration + full evidence/ending verification!
    let nb_proj = scaffold_edited_notice(temp.path())?;
    // Regenerate Notice Board ROM twice and verify byte-exact determinism + full evidence graph!
    let nb_rom1 = notice::image(&nb_proj, false)?;
    let nb_rom2 = notice::image(&nb_proj, false)?;
    if nb_rom1 != nb_rom2 {
        return Err("Notice Board regeneration was non-deterministic".into());
    }
    let nb_verify = notice::verify_image(&nb_proj, &core, &[], &nb_rom1)?;
    // Verify repo baseline Notice Board still untouched!
    let repo_nb = notice::image(repo, false)?;
    if repo_nb == nb_rom1 {
        return Err("edited Notice Board ROM matched unedited baseline".into());
    }

    Ok(format!(
        "maker-wave19-check OK | #20 signal-watch {} ({watch_summary}) | #3 notice-board regen {} ({})",
        &sfc::sha256_hex(&watch_rom_bytes)[..12],
        &sfc::sha256_hex(&nb_rom1)[..12],
        nb_verify.lines().next().unwrap_or("verified")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_watch_genre_files_are_self_contained() {
        assert_eq!(GENRE_FILES.len(), 6);
        assert!(GENRE_FILES.iter().any(|(p, _)| *p == "src/wait_companion.inc"));
        assert!(GENRE_FILES.iter().any(|(p, _)| *p == "examples/signal_watch/watch.s"));
    }
}
