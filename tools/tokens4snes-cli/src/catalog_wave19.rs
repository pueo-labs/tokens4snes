//! Reuse the real cold-boot checks. TURTLE and Night Bus are independent
//! controls, not evidence for a live village model or a spoken radio show.
use crate::{club, emu, flag_path, low_water, midnight, museum, night_bus, sfc, turtle};
use std::path::Path;

fn midnight_rom(repo: &Path, language: midnight::Language) -> Result<Vec<u8>, String> {
    let mut rom = midnight::scene_bank(repo, None, language)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

/// Labelled SHA-256 digests of the cartridges `catalog-wave19-check` revisits.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let roms = [
        ("midnight-signal EN", midnight_rom(repo, midnight::Language::English)?),
        ("midnight-signal JA", midnight_rom(repo, midnight::Language::Japanese)?),
        ("museum", museum::image(repo, &[])?),
        ("club", club::image(repo, None)?),
        ("turtle", turtle::image(repo, &[])?),
        ("low-water", low_water::image(repo, false)?),
        ("night-bus", night_bus::image(repo)?),
    ];
    Ok(roms.iter().map(|(label, rom)| (label.to_string(), sfc::sha256_hex(rom))).collect())
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("catalog-wave19-check requires --core <libretro.so>")?;

    // #2 Super Midnight Signal: bilingual EN + JA endings, SRAM logbook & second-visit callbacks!
    let en_rom = midnight_rom(repo, midnight::Language::English)?;
    sfc::BoardProfile::Midnight(sfc::MidnightBoard::Tape).verify(&en_rom)?;
    midnight::verify_battery(&core, &en_rom, midnight::Language::English, None)?;

    let ja_rom = midnight_rom(repo, midnight::Language::Japanese)?;
    sfc::BoardProfile::Midnight(sfc::MidnightBoard::Tape).verify(&ja_rom)?;
    midnight::verify_battery(&core, &ja_rom, midnight::Language::Japanese, None)?;

    let mus_rom = museum::image(repo, &[])?;
    sfc::BoardProfile::Museum.verify(&mus_rom)?;
    let club_rom = club::image(repo, None)?;
    sfc::BoardProfile::Intermission.verify(&club_rom)?;
    let turt_rom = turtle::image(repo, &[])?;
    sfc::BoardProfile::Turtle.verify(&turt_rom)?;
    for rom in [&mus_rom, &club_rom, &turt_rom] {
        emu::drive_pad(&core, rom, None, 20, |_| 0)?;
    }
    museum::check_battery(repo, &core, &mus_rom)?;
    club::battery(repo, &core, &club_rom)?;
    turtle::battery(&core, &turt_rom, &turtle::image(repo, &["TRACE_STORES=1"])?)?;
    let village = low_water::check(repo, args)?;
    let bus = night_bus::image(repo)?;
    night_bus::check_controls(&core, &bus)?;

    Ok(format!(
        "catalog-wave19-check OK | Midnight EN {} JA {} | case file {} | set list {} | pond journal {} | {} | Night Bus controls and stop {}",
        &sfc::sha256_hex(&en_rom)[..12],
        &sfc::sha256_hex(&ja_rom)[..12],
        &sfc::sha256_hex(&mus_rom)[..12],
        &sfc::sha256_hex(&club_rom)[..12],
        &sfc::sha256_hex(&turt_rom)[..12],
        village,
        &sfc::sha256_hex(&bus)[..12],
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
