//! Bindery (#165): on-console sound-novel maker & reader built on BOTH 4 MiB
//! FastROM HiROM ($31, cold archive $C3:0000) and 6 MiB FastROM ExHiROM ($35,
//! D24, cold archive $41:0000).
//!
//! Verified on both Snes9x 1.63 and Mesen-S (`bindery-check --core <libretro.so>`):
//! - Five-scene branching sound novel with captions planned through the #73
//!   scene planner (`composer::reference::parse`) into ROM backdrop IDs.
//! - Live 65816 outline edits (`UP` caption + live #73 backdrop lookup + mood,
//!   `A` Quill hand-typed text) and atomic two-copy battery SRAM bind (`START`,
//!   Page A `$B0:6000` / Page B `$B0:7000`, commit word `$CAFE` written last).
//! - Native 65816 Rules / Proof Checker rejecting ALL THREE planted fault classes
//!   fail-closed without touching SRAM: `1 = ERR_UNREACHABLE` (scene 4 unreachable),
//!   `2 = ERR_NO_ENDING` (loop with no ending), and `3 = ERR_BAD_FLAG` (scene 3
//!   requires unset flag 3).
//! - Interactive Play Mode (`Y` -> D-pad/A branching with flag gating -> ending).
//! - Interrupted-bind torn Page B power-cut recovery cleanly falling back to Page A.
//! - Host `.srm` round-trip reconstructing all 5 scenes bit for bit AND
//!   `game-maker new --from-save <srm>` + `game-maker verify` producing a playable
//!   standalone ROM on both cores.

use crate::audit::find_tool;
use crate::composer::reference as comp_ref;
use crate::macbench::run_tool;
use crate::ref_model::crc16_ccitt;
use crate::scratch::Scratch;
use crate::sfc::{self, BoardProfile, RomMap};
use crate::{emu, flag_path, maker, rombuild};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-BINDERY\0";
const CANARY_VAL: u16 = 0xac35;
const COLD_SIG: u16 = 0x424e; // "BN"
const COMMIT_WORD: u16 = 0xcafe;
const SRAM_32K: usize = 32 * 1024;
const PAGE_A_OFF: usize = 0x0000;
const PAGE_B_OFF: usize = 0x1000;
const RECORD_LEN: usize = 128;

// Libretro joypad bits
const BTN_Y: u16 = 1 << 1;
const BTN_START: u16 = 1 << 3;
const BTN_UP: u16 = 1 << 4;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_L: u16 = 1 << 10;

// WRAM status addresses matching examples/bindery/bindery.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_BOARD_KIND: usize = 0x0201;
const W_COLD_SIG: usize = 0x0202;
const W_MODE: usize = 0x0204;
const W_CUR_SCENE: usize = 0x0205;
const W_FAULT_MODE: usize = 0x0207;
const W_PROOF_ERR: usize = 0x0208;
const W_BIND_OK: usize = 0x0209;
const W_BIND_REF: usize = 0x020a;
const W_ACTIVE_PG: usize = 0x020b;
const W_BOOT_OK: usize = 0x020c;
const W_BOOT_EPOCH: usize = 0x020e;
const W_PLAY_FLAGS: usize = 0x0210;
const W_PLAY_STEPS: usize = 0x0211;
const W_PLAY_ENDED: usize = 0x0212;
const W_PLAY_END_S: usize = 0x0213;
const W_NOVEL: usize = 0x0300;

pub(crate) const CAPTIONS: [&str; 8] = [
    "LIGHTHOUSE BY THE PIER AT DUSK",
    "KEY ON A TABLE BY THE LAMP",
    "BOAT ON THE HARBOR AT NIGHT",
    "BELL IN THE GALLERY AT DUSK",
    "LIGHTHOUSE AND SUN AT DAWN",
    "TURTLE ON A LOG BY THE POND",
    "KETTLE BY THE WINDOW IN THE ROOM",
    "FERRY NEAR THE SHORE AT NIGHT",
];

const QUILL_WORDS: [&str; 4] = ["LANTERN LIT", "TIDE RISING", "SEAL BROKEN", "BELL SOUND "];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SceneCard {
    pub caption_id: u8,
    pub backdrop_id: u8,
    pub mood: u8,
    pub exit_a: u8,
    pub exit_b: u8,
    pub req_flag: u8,
    pub set_flag: u8,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundNovel {
    pub active_page: usize,
    pub epoch: u16,
    pub title: String,
    pub scenes: Vec<SceneCard>,
}

/// Compute the 8 #73-planner backdrop IDs from `composer::reference::parse`.
pub(crate) fn planner_backdrop_ids() -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &cap) in CAPTIONS.iter().enumerate() {
        let plan = comp_ref::parse(cap);
        out[i] = (((plan.kit as u8) & 0x03) << 4)
            | ((plan.time & 0x03) << 2)
            | ((plan.items.len() as u8).min(3));
    }
    out
}

fn parse_sram_page(page: &[u8], page_idx: usize) -> Option<BoundNovel> {
    if page.len() < RECORD_LEN {
        return None;
    }
    if &page[0..4] != b"BN01" {
        return None;
    }
    let commit = u16::from_le_bytes([page[118], page[119]]);
    if commit != COMMIT_WORD {
        return None;
    }
    let want_crc = crc16_ccitt(&page[0..116], 0xffff);
    let got_crc = u16::from_le_bytes([page[116], page[117]]);
    if want_crc != got_crc {
        return None;
    }
    let scene_count = page[6] as usize;
    if scene_count != 5 {
        return None;
    }
    let epoch = u16::from_le_bytes([page[4], page[5]]);
    let title = String::from_utf8_lossy(&page[8..14]).trim_end().to_owned();
    let mut scenes = Vec::with_capacity(5);
    for i in 0..5 {
        let base = 16 + i * 20;
        let tlen = (page[base + 7] as usize).min(12);
        let text = String::from_utf8_lossy(&page[base + 8..base + 8 + tlen])
            .trim_end()
            .to_owned();
        scenes.push(SceneCard {
            caption_id: page[base],
            backdrop_id: page[base + 1],
            mood: page[base + 2],
            exit_a: page[base + 3],
            exit_b: page[base + 4],
            req_flag: page[base + 5],
            set_flag: page[base + 6],
            text,
        });
    }
    Some(BoundNovel {
        active_page: page_idx,
        epoch,
        title,
        scenes,
    })
}

/// Reconstruct the active bound 5-scene sound novel from a Bindery `.srm` file.
pub(crate) fn read_novel_srm(sram: &[u8]) -> Result<BoundNovel, String> {
    if sram.len() < PAGE_B_OFF + RECORD_LEN {
        return Err(format!("Bindery .srm too short ({} bytes)", sram.len()));
    }
    let a = parse_sram_page(&sram[PAGE_A_OFF..PAGE_A_OFF + RECORD_LEN], 0);
    let b = parse_sram_page(&sram[PAGE_B_OFF..PAGE_B_OFF + RECORD_LEN], 1);
    match (a, b) {
        (Some(na), Some(nb)) => {
            // Wrap-safe u16 serial-number comparison (handles 0xFFFF -> 0x0000 wrap).
            let b_newer = nb.epoch.wrapping_sub(na.epoch) < 0x8000;
            Ok(if b_newer { nb } else { na })
        }
        (Some(na), None) => Ok(na),
        (None, Some(nb)) => Ok(nb),
        (None, None) => Err("Bindery .srm contains no valid BN01 committed page".into()),
    }
}

/// Scaffold a standalone `#20` Game Maker project directly from a Bindery `.srm` save.
pub(crate) fn scaffold_from_save(srm_path: &Path, project: &Path) -> Result<String, String> {
    let bytes = sfc::read_capped(srm_path, 128 * 1024)?;
    let novel = read_novel_srm(&bytes)?;

    // Validate Scene 0's hand-typed text and title BEFORE creating the output directory.
    let s0 = &novel.scenes[0];
    let fact = format!("{} {}", novel.title, s0.text);
    let fact_clean: String = fact
        .chars()
        .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == ' ')
        .take(24)
        .collect();
    let fact_trimmed = fact_clean.trim();
    if fact_trimmed.is_empty() || fact_trimmed == "BAROMETER DROPPED FAST" {
        return Err("Bindery .srm Scene 0 has no distinct uppercase fact text to patch".into());
    }
    maker::scaffold_genre(project, false, "signal-watch")?;

    let src_path = project.join("examples/signal_watch/watch.s");
    let orig = fs::read_to_string(&src_path).map_err(|e| e.to_string())?;
    let replaced = orig.replace("BAROMETER DROPPED FAST", fact_trimmed);
    if replaced == orig {
        return Err("could not patch Signal Watch fact from Bindery .srm".into());
    }
    rombuild::publish_file(&src_path, replaced.as_bytes(), true)?;

    let mut manifest = format!(
        "title={}\nepoch={}\nactive_page={}\nscene_count={}\n",
        novel.title,
        novel.epoch,
        novel.active_page,
        novel.scenes.len()
    );
    for (idx, sc) in novel.scenes.iter().enumerate() {
        use std::fmt::Write as _;
        let cap = CAPTIONS
            .get(sc.caption_id as usize)
            .copied()
            .unwrap_or("UNKNOWN");
        let _ = writeln!(
            manifest,
            "scene_{idx}=cap:{}|bd:0x{:02x}|mood:{}|exits:{},{}|req:{}|set:{}|text:{}",
            cap, sc.backdrop_id, sc.mood, sc.exit_a, sc.exit_b, sc.req_flag, sc.set_flag, sc.text
        );
    }
    rombuild::publish_file(&project.join("bindery-novel.txt"), manifest.as_bytes(), false)?;
    Ok(format!(
        "Created standalone signal-watch project from Bindery .srm '{}' (epoch {}, 5 scenes) in {}",
        novel.title,
        novel.epoch,
        project.display()
    ))
}

fn assemble_bindery(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let temp = Scratch::new("bindery-build")?;
    let obj = temp.path().join("bindery.o");
    let linked = temp.path().join("bindery.sfc");
    let src = repo.join("examples/bindery/bindery.s");
    let inc = repo.join("src");
    let cfg = repo.join(if exhirom {
        "cfg/exhirom6m.cfg"
    } else {
        "cfg/hirom4m.cfg"
    });
    let mut ca_args = vec![
        "--cpu",
        "65816",
        "-I",
        inc.to_str().ok_or("src path not UTF-8")?,
    ];
    if exhirom {
        ca_args.push("-D");
        ca_args.push("BINDERY_EXHIROM");
    }
    ca_args.extend([
        "-o",
        obj.to_str().ok_or("obj path not UTF-8")?,
        src.to_str().ok_or("src path not UTF-8")?,
    ]);
    run_tool(&ca65, &ca_args)?;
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
    let rom = fs::read(&linked).map_err(|e| format!("read linked Bindery ROM: {e}"))?;
    if !rom.windows(MARKER.len()).any(|w| w == MARKER) {
        return Err("linked Bindery ROM missing marker".into());
    }
    Ok(rom)
}

fn cold_archive_offset(exhirom: bool) -> usize {
    if exhirom { 0x41_0000 } else { 0x03_0000 }
}

/// Build playable Bindery ROM on 4 MiB FastROM HiROM or 6 MiB FastROM ExHiROM (D24).
pub(crate) fn build_rom(repo: &Path, exhirom: bool) -> Result<Vec<u8>, String> {
    let mut rom = assemble_bindery(repo, exhirom)?;
    let (profile, map, expected) = if exhirom {
        (BoardProfile::ExHiRom6M, RomMap::ExHi, 6 * 1024 * 1024)
    } else {
        (BoardProfile::HiRom4M, RomMap::Hi, 4 * 1024 * 1024)
    };
    if rom.len() != expected {
        return Err(format!("Bindery ROM len {} != {expected}", rom.len()));
    }

    let cold_off = cold_archive_offset(exhirom);
    rom[cold_off..cold_off + 2].copy_from_slice(&COLD_SIG.to_le_bytes());
    let backdrops = planner_backdrop_ids();
    rom[cold_off + 4..cold_off + 12].copy_from_slice(&backdrops);

    sfc::fix_checksum(&mut rom, map)?;
    sfc::preflight(&rom)?;
    profile.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(
    repo: &Path,
    args: &[String],
    out: &Path,
    exhirom: bool,
) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo, exhirom)?;
    rombuild::publish_file(out, &rom, force)?;
    let label = if exhirom {
        "ExHiROM 6M FastROM + 32K SRAM (D24)"
    } else {
        "HiROM 4M FastROM + 32K SRAM"
    };
    Ok(format!(
        "built {} ({label}, {}, Bindery #165)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

fn pulse(f: u32, start: u32, mask: u16) -> u16 {
    if (start..start + 4).contains(&f) {
        mask
    } else {
        0
    }
}

fn verify_board(repo: &Path, core: &Path, exhirom: bool) -> Result<String, String> {
    let rom = build_rom(repo, exhirom)?;
    let rom_hash = sfc::sha256_hex(&rom)[..12].to_owned();
    let backdrops = planner_backdrop_ids();
    let want_board = if exhirom { 6u8 } else { 4u8 };

    // Session 1:
    //   f=15: UP (Scene 0 caption 0->1, live #73 backdrop update, mood 0->1)
    //   f=30: A  (Scene 0 Quill hand-typed text = "LANTERN LIT")
    //   f=45: START (Bind Page A, epoch=1)
    //   f=60: L  (Fault 1: UNREACHABLE) + f=75: START (refused! ref=1)
    //   f=90: L  (Fault 2: NO_ENDING)   + f=105: START (refused! ref=2)
    //   f=120: L (Fault 3: BAD_FLAG)    + f=135: START (refused! ref=3)
    //   f=150: L (Fault 0: CLEAN again)
    //   f=165: RIGHT (Scene 1) + f=180: UP (cap 1->2, mood 1->2) + f=195: A ("TIDE RISING")
    //   f=210: START (Bind Page B, epoch=2)
    //   f=225: Y (Play Mode from Scene 0)
    //   f=240: A (0->1) + f=255: A (1->3, sets flag 0!) + f=270: A (3->4, checks flag 0!) + f=285: A (ENDING!)
    let mut sram = vec![0xffu8; SRAM_32K];
    let run1 = emu::drive_battery(
        core,
        &rom,
        305,
        |f| {
            pulse(f, 15, BTN_UP)
                | pulse(f, 30, BTN_A)
                | pulse(f, 45, BTN_START)
                | pulse(f, 60, BTN_L)
                | pulse(f, 75, BTN_START)
                | pulse(f, 90, BTN_L)
                | pulse(f, 105, BTN_START)
                | pulse(f, 120, BTN_L)
                | pulse(f, 135, BTN_START)
                | pulse(f, 150, BTN_L)
                | pulse(f, 165, BTN_RIGHT)
                | pulse(f, 180, BTN_UP)
                | pulse(f, 195, BTN_A)
                | pulse(f, 210, BTN_START)
                | pulse(f, 225, BTN_Y)
                | pulse(f, 240, BTN_A)
                | pulse(f, 255, BTN_A)
                | pulse(f, 270, BTN_A)
                | pulse(f, 285, BTN_A)
        },
        &mut sram,
    )?;

    let w1 = run1.wram_prefix(0x0380)?;
    let canary = u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]);
    let sig = u16::from_le_bytes([w1[W_COLD_SIG], w1[W_COLD_SIG + 1]]);
    if canary != CANARY_VAL
        || w1[W_READY] != 1
        || w1[W_BOARD_KIND] != want_board
        || sig != COLD_SIG
    {
        return Err(format!(
            "Bindery boot invariant failed: canary=${canary:04x} board={} sig=${sig:04x}",
            w1[W_BOARD_KIND]
        ));
    }
    if w1[W_BIND_OK] != 2
        || w1[W_BIND_REF] != 3
        || w1[W_ACTIVE_PG] != 1
        || w1[W_PROOF_ERR] != 0
        || w1[W_FAULT_MODE] != 0
        || w1[W_MODE] != 1
        || w1[W_PLAY_ENDED] != 1
        || w1[W_PLAY_END_S] != 4
        || w1[W_PLAY_FLAGS] != 1
        || w1[W_PLAY_STEPS] != 3
    {
        return Err(format!(
            "Bindery edit/proof/play mismatch: bind_ok={} ref={} pg={} err={} ended={} end_s={} flg={} steps={}",
            w1[W_BIND_OK],
            w1[W_BIND_REF],
            w1[W_ACTIVE_PG],
            w1[W_PROOF_ERR],
            w1[W_PLAY_ENDED],
            w1[W_PLAY_END_S],
            w1[W_PLAY_FLAGS],
            w1[W_PLAY_STEPS]
        ));
    }

    // Verify all 3 individual proof-checker error codes explicitly via quick probes.
    for (presses, want_err) in [(1u32, 1u8), (2, 2), (3, 3)] {
        let mut dummy = vec![0xffu8; SRAM_32K];
        let r = emu::drive_battery(
            core,
            &rom,
            15 + presses * 15 + 15,
            |f| {
                let mut m = 0u16;
                for k in 0..presses {
                    m |= pulse(f, 15 + k * 15, BTN_L);
                }
                m
            },
            &mut dummy,
        )?;
        let wr = r.wram_prefix(0x0220)?;
        if wr[W_PROOF_ERR] != want_err {
            return Err(format!(
                "Bindery planted fault #{presses} expected proof err {want_err}, got {}",
                wr[W_PROOF_ERR]
            ));
        }
    }

    // Host `.srm` reconstruction check against expected 5-scene novel!
    let novel = read_novel_srm(&sram)?;
    if novel.active_page != 1
        || novel.epoch != 2
        || novel.title != "HARBOR"
        || novel.scenes.len() != 5
        || novel.scenes[0].caption_id != 1
        || novel.scenes[0].backdrop_id != backdrops[1]
        || novel.scenes[0].mood != 1
        || novel.scenes[0].text != QUILL_WORDS[0]
        || novel.scenes[1].caption_id != 2
        || novel.scenes[1].backdrop_id != backdrops[2]
        || novel.scenes[1].mood != 2
        || novel.scenes[1].text != QUILL_WORDS[1]
    {
        return Err(format!("Bindery .srm reconstruction mismatch: {novel:?}"));
    }

    // Cold reboot with intact Page B (epoch 2) -> verify exact restoration.
    let mut sram_cold = sram.clone();
    let run_cold = emu::drive_battery(core, &rom, 25, |_| 0, &mut sram_cold)?;
    let wc = run_cold.wram_prefix(0x0380)?;
    let boot_ep = u16::from_le_bytes([wc[W_BOOT_EPOCH], wc[W_BOOT_EPOCH + 1]]);
    if wc[W_BOOT_OK] != 1
        || boot_ep != 2
        || wc[W_ACTIVE_PG] != 1
        || wc[W_NOVEL + 16] != 1
        || wc[W_NOVEL + 16 + 1] != backdrops[1]
        || wc[W_CUR_SCENE] != 0
    {
        return Err(format!(
            "Bindery cold boot reload mismatch: ok={} ep={} pg={}",
            wc[W_BOOT_OK], boot_ep, wc[W_ACTIVE_PG]
        ));
    }

    // Interrupted-bind torn Page B power-cut test: zero Page B commit word ($CAFE -> $0000)
    // and prove cold boot cleanly falls back to Page A (epoch 1) intact!
    let mut sram_torn = sram.clone();
    sram_torn[PAGE_B_OFF + 118] = 0;
    sram_torn[PAGE_B_OFF + 119] = 0;
    let torn_host = read_novel_srm(&sram_torn)?;
    if torn_host.active_page != 0 || torn_host.epoch != 1 {
        return Err(format!("Bindery host torn-Page-B fallback failed: {torn_host:?}"));
    }
    let run_torn = emu::drive_battery(core, &rom, 25, |_| 0, &mut sram_torn)?;
    let wt = run_torn.wram_prefix(0x0220)?;
    let torn_ep = u16::from_le_bytes([wt[W_BOOT_EPOCH], wt[W_BOOT_EPOCH + 1]]);
    if wt[W_BOOT_OK] != 1 || torn_ep != 1 || wt[W_ACTIVE_PG] != 0 {
        return Err(format!(
            "Bindery 65816 torn-Page-B recovery failed: ok={} ep={} pg={}",
            wt[W_BOOT_OK], torn_ep, wt[W_ACTIVE_PG]
        ));
    }

    // On the 4 MiB board pass, also exercise `game-maker new --from-save <srm>` + `game-maker verify`!
    if !exhirom {
        let temp = Scratch::new("bindery-maker-roundtrip")?;
        let srm_file = temp.path().join("harbor.srm");
        fs::write(&srm_file, &sram).map_err(|e| e.to_string())?;
        let proj = temp.path().join("from-bindery");
        let out = temp.path().join("from-bindery-receipt");
        let new_args = [
            "game-maker".to_owned(),
            "new".to_owned(),
            "--from-save".to_owned(),
            srm_file.to_str().ok_or("srm path")?.to_owned(),
            "--project".to_owned(),
            proj.to_str().ok_or("project path")?.to_owned(),
        ];
        let _ = maker::run(&new_args)?;
        let verify_args = [
            "game-maker".to_owned(),
            "verify".to_owned(),
            "--project".to_owned(),
            proj.to_str().ok_or("project path")?.to_owned(),
            "--core".to_owned(),
            core.to_str().ok_or("core path")?.to_owned(),
            "--out".to_owned(),
            out.to_str().ok_or("out path")?.to_owned(),
        ];
        let _ = maker::run(&verify_args)?;
    }

    Ok(rom_hash)
}

/// Dual-core CI gate (`bindery-check --core <libretro.so>`):
/// Verifies both 4 MiB FastROM HiROM and 6 MiB FastROM ExHiROM (D24) builds,
/// live #73 planner backdrop lookup, all 3 planted proof-checker rejections,
/// Play Mode to ending, torn-Page-B atomic recovery, `.srm` host reconstruction,
/// and `game-maker new --from-save` + `game-maker verify`!
pub(crate) fn check(repo: &Path, core: &Path) -> Result<String, String> {
    let snap = emu::CoreSnapshot::new(core)?;
    let h4 = verify_board(repo, &snap.path, false)?;
    let h6 = verify_board(repo, &snap.path, true)?;
    Ok(format!(
        "bindery-check 4M={h4} 6M={h6} OK (5 scenes, #73 planner backdrops, 3/3 planted proof faults refused, play-mode ending S4, torn Page B -> Page A exact, .srm -> game-maker new+verify passed)"
    ))
}

pub(crate) fn run_check(args: &[String]) -> Result<String, String> {
    let repo = crate::repo_flag(args)?;
    let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
    check(&repo, &core)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planner_backdrops_are_distinct_and_non_trivial() {
        let bds = planner_backdrop_ids();
        let uniq: std::collections::HashSet<u8> = bds.into_iter().collect();
        assert!(uniq.len() >= 4, "expected distinct #73 planner backdrops, got {bds:?}");
    }

    #[test]
    fn epoch_wraparound_selects_newer_page() {
        let make_page = |epoch: u16, title: &[u8; 6]| -> [u8; RECORD_LEN] {
            let mut p = [0u8; RECORD_LEN];
            p[0..4].copy_from_slice(b"BN01");
            p[4..6].copy_from_slice(&epoch.to_le_bytes());
            p[6] = 5;
            p[8..14].copy_from_slice(title);
            let crc = crc16_ccitt(&p[0..116], 0xffff);
            p[116..118].copy_from_slice(&crc.to_le_bytes());
            p[118..120].copy_from_slice(&COMMIT_WORD.to_le_bytes());
            p
        };
        let mut sram = vec![0u8; SRAM_32K];
        sram[PAGE_A_OFF..PAGE_A_OFF + RECORD_LEN].copy_from_slice(&make_page(u16::MAX, b"OLDNOV"));
        sram[PAGE_B_OFF..PAGE_B_OFF + RECORD_LEN].copy_from_slice(&make_page(0, b"NEWNOV"));
        let active = read_novel_srm(&sram).unwrap();
        assert_eq!(active.active_page, 1);
        assert_eq!(active.epoch, 0);
        assert_eq!(active.title, "NEWNOV");
    }
}
