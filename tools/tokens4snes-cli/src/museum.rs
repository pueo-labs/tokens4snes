//! One complete authored three-exhibit mystery with optional kit captions.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc};
use std::path::Path;

#[path = "museum_art.rs"]
mod art;
#[path = "museum_file.rs"]
mod file;
pub(crate) use file::check as check_battery;
#[path = "museum_turn.rs"]
mod turn;
const MARKER: &[u8] = b"TOKENS4SNES-MUSEUM\0";
const NAMES: [&str; 3] = ["TIDE LANTERN", "GATE BELL", "WINCH KEY"];
const STAMP: [&str; 3] = ["MAKER MARK  GULL", "MAKER MARK  WAVE", "MAKER MARK  GULL"];
const CUTS: [&str; 3] = ["TIDE CUTS   ONE", "TIDE CUTS   TWO", "TIDE CUTS   TWO"];

pub(crate) fn image(repo: &Path, defines: &[&str]) -> Result<Vec<u8>, String> {
    let (assets, tiles) = art::pack();
    if tiles > 16384 {
        return Err("museum patterns exceed the BG allocation".into());
    }
    let size = format!("MUSEUM_TILE_BYTES={tiles}");
    let mut defs = vec![size.as_str()];
    defs.extend_from_slice(defines);
    let mut rom = rombuild::diagnostic(repo, "examples/museum/museum.s", &defs, MARKER)?;
    let program = rom
        .get_mut(..sfc::LOROM_HEADER)
        .ok_or("truncated museum ROM")?;
    let at = program
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing museum tiles")?
        + MARKER.len();
    program
        .get_mut(at..)
        .and_then(|p| p.get_mut(..assets.len()))
        .ok_or("museum assets exceed program space")?
        .copy_from_slice(&assets);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    sfc::BoardProfile::Museum.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let live = args.iter().any(|s| s == "--model-on");
    let filename = if live {
        "build/ferry-chest-live.sfc"
    } else {
        "build/ferry-chest.sfc"
    };
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join(filename));
    if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    let rom = if live {
        crate::projection::museum_live::build(repo, args)?
    } else {
        image(repo, &[])?
    };
    if !args.iter().any(|s| s == "--dry-run") {
        rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "{} SHA256 {}",
        out.display(),
        sfc::sha256_hex(&rom)
    ))
}

const B: u16 = 1;
const Y: u16 = 1 << 1;
const START: u16 = 1 << 3;
const LEFT: u16 = 1 << 6;
const RIGHT: u16 = 1 << 7;
const A: u16 = 1 << 8;
const X: u16 = 1 << 9;

fn replay(core: &Path, rom: &[u8], keys: &[u16]) -> Result<emu::EmuRun, String> {
    emu::drive_pad(core, rom, None, 24 + keys.len() as u32 * 9, |frame| {
        buttons(keys, frame)
    })
}

fn buttons(keys: &[u16], frame: u32) -> u16 {
    frame
        .checked_sub(16)
        .filter(|i| i % 9 < 3)
        .and_then(|i| keys.get(i as usize / 9))
        .copied()
        .unwrap_or(0)
}

// Check every pixel of the selected exhibit or hall separately from HUD text.
fn verify(
    run: &emu::EmuRun,
    pick: usize,
    seen: u8,
    view: u8,
    note: u8,
) -> Result<emu::RgbImage, String> {
    let state = [pick as u8, 0, seen, 0, view, 0, note, 0];
    let case_file = run.wram.get(0x52).is_some_and(|&v| v != 0);
    if run.wram.get(0x42..0x4a) != Some(&state) {
        return Err(format!(
            "museum state {:?}, expected {state:?}",
            run.wram.get(0x42..0x4a)
        ));
    }
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing museum frame")?);
    if (frame.width, frame.height) != (256, 224) {
        return Err("wrong museum framebuffer dimensions".into());
    }
    let plate = art::Plate::make(if view == 0 || view == 4 {
        pick
    } else {
        pick + 3
    });
    for (pixel, index) in frame.rgb.iter().zip(plate.0) {
        for (&actual, level) in pixel.iter().zip(art::COLORS[usize::from(index)]) {
            if actual.abs_diff((level * 255 / 31) as u8) > 8 {
                return Err("displayed exhibit art differs from its plate".into());
            }
        }
    }
    let labels = match view {
        0 | 4 => vec![
            (16, "THE FERRY CHEST"),
            (
                18,
                if view == 4 {
                    "INSPECT YOUR CHOICE FIRST"
                } else {
                    "ONE FERRY LOT LOST ITS TAG"
                },
            ),
            (20, "LEDGER  GULL AND TWO CUTS"),
            (22, NAMES[pick]),
            (24, "LEFT RIGHT CHOOSE  A INSPECT"),
            (25, ""),
            (26, if case_file { "Y CLAIM   SELECT  CASE FILE" } else { "Y FILE CLAIM" }),
            (27, ""),
        ],
        1 => vec![
            (16, NAMES[pick]),
            (18, STAMP[pick]),
            (20, CUTS[pick]),
            (
                22,
                [
                    "",
                    "NO SECOND MATCH ON FILE",
                    "LAMP AND KEY BEAR THE GULL",
                    "BELL AND KEY SHARE TWIN CUTS",
                ][usize::from(note)],
            ),
            (24, "X AUTHORED NOTE  Y CLAIM"),
            (26, "LEFT RIGHT TURN    B HALL"),
        ],
        2 => vec![
            (16, "CLAIM RETURNED"),
            (
                20,
                if pick == 0 {
                    "ONE CUT SHORT OF THE LEDGER"
                } else {
                    "THE LEDGER NAMES A GULL"
                },
            ),
            (24, "B HALL     A INSPECT AGAIN"),
        ],
        3 => vec![
            (16, "CASE CLOSED"),
            (18, "THE KEY BELONGS TO THE FERRY"),
            (20, "GULL AND TWIN CUTS MATCH"),
            (25, "START  REOPEN CASE"),
            (26, "SELECT  CASE FILE"),
            (27, ""),
        ],
        _ => return Err("invalid case view".into()),
    };
    for (row, text) in labels {
        scene_tiles::verify_caption(&frame, row, text)?;
    }
    Ok(frame)
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("museum-check needs --core")?;
    if args
        .iter()
        .any(|s| matches!(s.as_str(), "--model-on" | "--fixture-model"))
    {
        return crate::projection::museum_live::check(repo, args, &core);
    }
    let rom = image(repo, &[])?;
    let play = |keys: &[u16], pick, seen, view, note| {
        verify(&replay(&core, &rom, keys)?, pick, seen, view, note)
    };
    let hall = play(&[], 0, 0, 0, 0)?;
    play(&[Y], 0, 0, 4, 0)?;
    // The reminder keeps the hall legend, so Left and Right still choose.
    play(&[Y, RIGHT], 1, 0, 0, 0)?;
    play(&[Y, LEFT], 2, 0, 0, 0)?;
    for (id, move_key) in [(0, None), (1, Some(RIGHT)), (2, Some(LEFT))] {
        let mut keys: Vec<_> = move_key.into_iter().collect();
        keys.push(A);
        play(&keys, id, 1 << id, 1, 0)?;
        keys.push(X);
        play(&keys, id, 1 << id, 1, 1)?;
        keys.push(Y);
        play(&keys, id, 1 << id, if id == 2 { 3 } else { 2 }, 0)?;
    }
    play(&[LEFT, A, Y], 2, 4, 3, 0)?;
    play(&[A, B, RIGHT, A, X], 1, 3, 1, 1)?;
    play(&[A, Y, B, LEFT, A, X], 2, 5, 1, 2)?;
    play(&[RIGHT, A, Y, B, RIGHT, A, X], 2, 6, 1, 3)?;
    play(&[RIGHT, A, Y, B, RIGHT, A, X, B], 2, 6, 0, 0)?;
    play(&[LEFT, A, Y, START], 0, 0, 0, 0)?;
    turn::check(repo, &core, &rom, args)?;
    file::check(repo, &core, &rom)?;
    if let Some(out) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&hall, &out)?;
    }
    Ok(format!(
        "The Ferry Chest: three exhibit plates and clues, both rejected claims, unique winning claim, Mode 7 exhibit turns and curator handoff, reset and case-file recovery after every native byte store passed. Stock ROM {}",
        sfc::sha256_hex(&rom)
    ))
}
