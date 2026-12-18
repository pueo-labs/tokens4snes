//! Cold-boot the ordinary game from SRAM exported at each individual store.
use super::{A, B, LEFT, Path, RIGHT, START, X, Y, buttons, emu, image, scene_tiles, sfc};
const SELECT: u16 = 1 << 2;
const CUT_MARKER: &[u8] = b"MUSEUM-CUT-AFTER\0";

fn drive(core: &Path, rom: &[u8], keys: &[u16], battery: &mut [u8]) -> Result<emu::EmuRun, String> {
    emu::drive_battery(
        core,
        rom,
        24 + keys.len() as u32 * 9,
        |f| buttons(keys, f),
        battery,
    )
}

fn record(seq: u8, seen: u8, note: u8) -> [u8; 8] {
    [0xca, 1, seq, seen, note, !seq, !seen, !note]
}

fn archive(run: &emu::EmuRun, expected: Option<(u8, u8, u8)>) -> Result<(), String> {
    let Some((seq, seen, note)) = expected else {
        if run.wram.get(0x52..0x54) != Some(&[0, 0]) || run.wram.get(0x46) != Some(&0) {
            return Err("uncommitted museum file was visible".into());
        }
        return Ok(());
    };
    if run.wram.get(0x52..0x5a) != Some(&[1, 0, seq, 0, seen, 0, note, 0])
        || run.wram.get(0x46) != Some(&5)
    {
        return Err(format!(
            "museum case file {seq}/{seen}/{note} is absent or differs"
        ));
    }
    let frame = emu::crop_black(run.frame.as_ref().ok_or("missing case file frame")?);
    let note_text = [
        "NO NOTE REQUESTED",
        "NO SECOND MATCH ON FILE",
        "LAMP AND KEY BEAR THE GULL",
        "BELL AND KEY SHARE TWIN CUTS",
    ];
    let objects = [
        "INSPECTED  KEY",
        "INSPECTED  LAMP KEY",
        "INSPECTED  BELL KEY",
        "INSPECTED  LAMP BELL KEY",
    ];
    for (row, text) in [
        (16, "FERRY CASE FILE"),
        (18, "FILED  WINCH KEY"),
        (20, "AUTHORED CURATOR NOTE"),
        (22, note_text[usize::from(note)]),
        (24, objects[usize::from(seen & 3)]),
        (26, "B  CLOSE FILE"),
    ] {
        scene_tiles::verify_caption(&frame, row, text)?;
    }
    Ok(())
}

pub(crate) fn check(repo: &Path, core: &Path, rom: &[u8]) -> Result<(), String> {
    let mut battery = vec![0xff; 2048];
    let authored = [A, B, LEFT, A, X, Y];
    let first = drive(core, rom, &[LEFT, A, Y, SELECT], &mut battery)?;
    archive(&first, Some((1, 4, 0)))?;
    if battery[..8] != record(1, 4, 0) {
        return Err("first case file bytes differ".into());
    }
    let clean_first = battery.clone();
    let second = drive(
        core,
        rom,
        &[RIGHT, A, B, RIGHT, A, X, Y, SELECT],
        &mut battery,
    )?;
    archive(&second, Some((2, 6, 3)))?;
    if battery[8..16] != record(2, 6, 3) || battery[..8] != clean_first[..8] {
        return Err("alternate museum file damaged the previous slot".into());
    }
    let previous = battery.clone();
    let mut normal = previous.clone();
    let solved = drive(core, rom, &authored, &mut normal)?;
    super::verify(&solved, 2, 5, 3, 0)?;
    if normal[..8] != record(3, 5, 2) || normal[8..] != previous[8..] {
        return Err("latest case file bytes differ".into());
    }
    let boot = drive(core, rom, &[SELECT], &mut normal)?;
    archive(&boot, Some((3, 5, 2)))?;
    let mut restart = previous.clone();
    let run = drive(core, rom, &[LEFT, A, Y, START, SELECT, B], &mut restart)?;
    super::verify(&run, 0, 0, 0, 0)?;
    let mut broken = normal.clone();
    broken[4] ^= 1;
    archive(&drive(core, rom, &[SELECT], &mut broken)?, Some((2, 6, 3)))?;
    let mut stale = normal.clone();
    stale[..8].copy_from_slice(&record(3, 4, 2)); // Valid complements, unseen lamp.
    archive(&drive(core, rom, &[SELECT], &mut stale)?, Some((2, 6, 3)))?;

    // A generation rollover must still select the newer record.
    let mut wrapped = normal.clone();
    wrapped[..8].copy_from_slice(&record(255, 4, 0));
    wrapped[8..16].copy_from_slice(&record(0, 6, 3));
    archive(&drive(core, rom, &[SELECT], &mut wrapped)?, Some((0, 6, 3)))?;

    let mut diagnostic = image(repo, &["CUT_CASE=1"])?;
    let cut = diagnostic[..sfc::LOROM_HEADER]
        .windows(CUT_MARKER.len())
        .position(|w| w == CUT_MARKER)
        .ok_or("missing museum cut control")?
        + CUT_MARKER.len();
    let blank = vec![0xff; 2048];
    for (prior, old, seq) in [(&blank, None, 1), (&previous, Some((2, 6, 3)), 3)] {
        let committed = record(seq, 5, 2);
        // Original code writes the commit invalidation, seven body
        // bytes, then a single nonzero commit. Independently reproduce
        // the expected bus-visible prefix at each possible cut.
        let stores = [
            (0, 0),
            (1, 1),
            (2, seq),
            (5, !seq),
            (3, 5),
            (6, !5u8),
            (4, 2),
            (7, !2u8),
            (0, 0xca),
        ];
        let mut expected = prior.clone();
        let mut before = prior.clone();
        archive(&drive(core, rom, &[SELECT], &mut before)?, old)?;
        for (i, (offset, value)) in stores.into_iter().enumerate() {
            diagnostic[cut] = (i + 1) as u8;
            sfc::fix_lorom_checksum(&mut diagnostic)?;
            let mut observed = prior.clone();
            let halt = drive(core, &diagnostic, &authored, &mut observed)?;
            expected[offset] = value;
            if halt.wram.get(0x5e) != Some(&((i + 1) as u8)) || observed != expected {
                return Err(format!(
                    "museum save store {} did not match the expected byte prefix",
                    i + 1
                ));
            }
            let want = if i == 8 { Some((seq, 5, 2)) } else { old };
            archive(&drive(core, rom, &[SELECT], &mut observed)?, want)?;
        }
        if expected[..8] != committed {
            return Err("cut sequence did not publish the final record".into());
        }
    }
    Ok(())
}
