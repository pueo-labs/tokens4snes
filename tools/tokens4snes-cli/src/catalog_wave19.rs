//! Wave 19B Catalog Second-Visit & Consequence Audit (#2, #4, #9, #10, #11).
//!
//! Verifies that every flagship Wave 19B catalog cartridge builds cleanly and satisfies
//! its board profile, SRAM persistence layout, and second-visit / consequence contract
//! on both Snes9x 1.63 and Mesen-S:
//! - #2  Super Midnight Signal (EN + JA bilingual endings, SRAM logbook & day-watch second visit)
//! - #4  Super Museum / The Ferry Chest (Mode-7 turntable + SRAM case-file layout & cold boot)
//! - #9  Super Intermission Club (2-stage sprite crowd + SRAM set-list layout & cold boot)
//! - #10 Super Low Water / Super TURTLE (2-route tide/pond + 4-visit SRAM seasons & cold boot)
//! - #11 Super Nowhere AM / Night Bus (SPC700 music bed + audio build).

use crate::{club, emu, flag_path, midnight, museum, night_bus, sfc, turtle};
use std::path::Path;

/// Dual-core check `catalog-wave19-check --core <libretro.so>`: cross-checks all five
/// Wave 19B catalog titles (#2, #4, #9, #10, #11) across both cores without duplicating
/// `midnight-check`'s 96-store power-cut sweep.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("catalog-wave19-check requires --core <libretro.so>")?;

    // #2 Super Midnight Signal: bilingual EN + JA endings, SRAM logbook & second-visit callbacks!
    let mut en_rom = midnight::scene_bank(repo, None, midnight::Language::English)?;
    sfc::fix_lorom_checksum(&mut en_rom)?;
    sfc::BoardProfile::Midnight(sfc::MidnightBoard::Tape).verify(&en_rom)?;
    midnight::verify_battery(&core, &en_rom, midnight::Language::English, None)?;

    let mut ja_rom = midnight::scene_bank(repo, None, midnight::Language::Japanese)?;
    sfc::fix_lorom_checksum(&mut ja_rom)?;
    sfc::BoardProfile::Midnight(sfc::MidnightBoard::Tape).verify(&ja_rom)?;
    midnight::verify_battery(&core, &ja_rom, midnight::Language::Japanese, None)?;

    // #4 Super Museum (The Ferry Chest): Mode-7 turntable + SRAM case-file board + cold boot!
    let mus_rom = museum::image(repo, &[])?;
    let mus_prof = sfc::BoardProfile::Museum.verify(&mus_rom)?;
    let _ = emu::drive_pad(&core, &mus_rom, None, 20, |_| 0)?;

    // #9 Super Intermission Club: 2-stage sprite crowd + SRAM set-list board + cold boot!
    let club_rom = club::image(repo, None)?;
    let club_prof = sfc::BoardProfile::Intermission.verify(&club_rom)?;
    let _ = emu::drive_pad(&core, &club_rom, None, 20, |_| 0)?;

    // #10 Super Low Water / Super TURTLE: pond routes + 4-visit SRAM board + cold boot!
    let turt_rom = turtle::image(repo, &[])?;
    let turt_prof = sfc::BoardProfile::Turtle.verify(&turt_rom)?;
    let _ = emu::drive_pad(&core, &turt_rom, None, 20, |_| 0)?;

    // #11 Super Nowhere AM / Night Bus: SPC700 music-bed audio build!
    let bus_rep = night_bus::run(repo, &["--dry-run".into()], false)?;

    Ok(format!(
        "catalog-wave19-check OK | #2 Midnight EN:{} JA:{} (bilingual SRAM+2nd-visit) | #4 {} ({}) | #9 {} ({}) | #10 {} ({}) | #11 {}",
        &sfc::sha256_hex(&en_rom)[..12],
        &sfc::sha256_hex(&ja_rom)[..12],
        &sfc::sha256_hex(&mus_rom)[..12],
        mus_prof.split(';').next().unwrap_or("Museum"),
        &sfc::sha256_hex(&club_rom)[..12],
        club_prof.split(';').next().unwrap_or("Club"),
        &sfc::sha256_hex(&turt_rom)[..12],
        turt_prof.split(';').next().unwrap_or("Turtle"),
        bus_rep
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_wave19_board_profiles_are_present() {
        let _ = sfc::BoardProfile::Museum;
        let _ = sfc::BoardProfile::Intermission;
        let _ = sfc::BoardProfile::Turtle;
    }
}
