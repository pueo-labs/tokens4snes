//! Exercise real controller writes and cold boots of River Room performances.
use super::{art, caption_at, emu};
use crate::save::mix;
use std::path::Path;

fn status(run: &emu::EmuRun, id: usize) -> Result<(), String> {
    let view = emu::crop_black(run.frame.as_ref().ok_or("no save status")?);
    if !caption_at(&view, 5, 2, art::STATUS[id]) {
        return Err(format!(
            "expected {} at field {}: {:?}",
            art::STATUS[id],
            run.frames,
            &run.wram[0x52..0x62]
        ));
    }
    Ok(())
}

pub(super) fn check(core: &Path, rom: &[u8]) -> Result<(), String> {
    const UP: u16 = 1 << 4;
    const DOWN: u16 = 1 << 5;
    const L: u16 = 1 << 10;
    const R: u16 = 1 << 11;
    let mut bytes = vec![0xff; 2048];
    let partial = emu::drive_battery(
        core,
        rom,
        120,
        |f| match f {
            65 => 2,
            87 => UP,
            _ => 0,
        },
        &mut bytes,
    )?;
    status(&partial, 0)?;
    if bytes.iter().any(|&v| v != 255) {
        return Err("partial set reached battery".into());
    }
    let play = |f| match f {
        65 => 2,
        140..=538 => L,
        539..=613 => L | R,
        614..=899 => R,
        1610..=1855 => L,
        2410..=2420 => UP,
        _ => 0,
    };
    // One real-format postcard with a one-letter caption and blank print.
    let mut foreign = vec![0; 2048];
    foreign[..8].copy_from_slice(&[0xa7, 1, 1, 0, 1, 1, 0, b'A']);
    let crc = crate::ref_model::crc16_ccitt(&foreign[1..779], 0xffff);
    foreign[779..781].copy_from_slice(&crc.to_le_bytes());
    let before = foreign.clone();
    let locked = emu::drive_battery(core, rom, 2440, play, &mut foreign)?;
    if foreign != before {
        return Err("River Room changed a postcard battery".into());
    }
    status(&locked, 7)?;
    for before in crate::turtle::pond_batteries() {
        let mut pond = before.clone();
        let locked = emu::drive_battery(core, rom, 2440, play, &mut pond)?;
        if pond != before {
            return Err("River Room changed a pond journal".into());
        }
        status(&locked, 7)?;
    }
    let live = emu::drive_battery(core, rom, 2440, play, &mut bytes)?;
    status(&live, 5)?;
    let Some((1, first)) = mix::read(&bytes) else {
        return Err(format!("unreadable first mix: {:?}", &bytes[..12]));
    };
    if first[0] != 3
        || ![0, 0x55, 0xaa, 0xff].iter().all(|v| first[1..].contains(v))
        || bytes[75..].iter().any(|&v| v != 255)
    {
        return Err(format!("missing solo or stray write: {first:?}"));
    }
    let mut shared = mix::round_trip(&bytes)?;
    if shared[75..].iter().any(|&v| v != 0) {
        return Err("shared mix exposed unrelated bytes".into());
    }
    // Opposing live input must not rewrite the recalled performance.
    let replay = emu::drive_battery(
        core,
        rom,
        2440,
        |f| if f == 65 { DOWN | R } else { R },
        &mut shared,
    )?;
    status(&replay, 5)?;
    if mix::read(&shared) != Some((1, first))
        || replay.wram[0x1660..0x16a1] != first
        || replay.wram[0x3c..0x3e] != [0, 1]
    {
        return Err(format!(
            "cold mix differs: {:?} / {:?}",
            first,
            &replay.wram[0x1660..0x16a1]
        ));
    }
    for i in 0..256 {
        let at = 0x1000 + 2 * i;
        let want = [i as u8, mix::attacks(&first, i)];
        if live.wram[at..at + 2] != want || replay.wram[at..at + 2] != want {
            return Err(format!("saved mix diverged at step {i}"));
        }
    }
    let old = bytes.clone();
    let replace = |f| match f {
        65 => 256,
        // An overlapping shoulder must not count as the first confirmation.
        2390..=2395 => UP | L,
        2410..=2610 | 2630 | 2645 => UP,
        _ => 0,
    };
    let held = emu::drive_battery(core, rom, 2620, replace, &mut bytes)?;
    status(&held, 2)?;
    if bytes != old || held.wram[0x5a] != 0 {
        return Err("held Up replaced a take".into());
    }
    // Every pair of bits in a mix is legal. Even an entire pond slot can
    // appear inside a checked, playable mix without owning this battery.
    let mut overlap = old.clone();
    overlap[16..28].copy_from_slice(&crate::turtle::pond_batteries()[1][16..28]);
    let crc = crate::ref_model::crc16_ccitt(&overlap[1..73], 0xffff);
    overlap[73..75].copy_from_slice(&crc.to_le_bytes());
    let offered = emu::drive_battery(core, rom, 2620, replace, &mut overlap)?;
    status(&offered, 2)?;
    let new = emu::drive_battery(core, rom, 2670, replace, &mut bytes)?;
    status(&new, 5)?;
    let mut second = [0; 65];
    second[0] = 1;
    if mix::read(&bytes) != Some((2, second))
        || bytes[..1024] != old[..1024]
        || bytes[1099..] != old[1099..]
    {
        return Err("confirmed replacement lost the previous journal page".into());
    }
    // Reboot after invalidation and every body store, including both CRC bytes.
    let mut cut = old;
    for at in 0..75 {
        cut[1024 + at] = if at == 0 { 0 } else { bytes[1024 + at] };
        let mut boot_bytes = cut.clone();
        let boot = emu::drive_battery(core, rom, 12, |_| 0, &mut boot_bytes)?;
        if boot_bytes != cut
            || boot.wram[0x56] != 1
            || boot.wram[0x16c0..0x1701] != first
            || mix::read(&cut) != Some((1, first))
        {
            return Err(format!("lost saved mix at body store {at}"));
        }
    }
    let boot = emu::drive_battery(core, rom, 65, |_| 0, &mut bytes)?;
    status(&boot, 1)?;
    if boot.wram[0x16c0..0x1701] != second || boot.wram[0x54..0x56] != [2, 0] {
        return Err("cold boot failed to select replacement mix".into());
    }
    Ok(())
}
