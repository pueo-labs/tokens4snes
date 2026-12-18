//! Emulator-only region probes for the authored Cape Orion route (#68).
use crate::{
    emu,
    midnight::{self, Language},
    sfc,
};
use std::path::Path;

#[derive(Clone, Copy)]
struct Profile {
    name: &'static str,
    country: u8,
    hz: u32,
}

const PROFILES: [Profile; 3] = [
    Profile {
        name: "JP",
        country: 0,
        hz: 60,
    },
    Profile {
        name: "US",
        country: 1,
        hz: 60,
    },
    Profile {
        name: "EU",
        country: 2,
        hz: 50,
    },
];

impl Profile {
    // Preserve the existing replay's elapsed time, in nominal sixtieths.
    // A transition begins on the first field at or after its target time.
    fn field(self, tick: u32) -> u32 {
        (tick * self.hz).div_ceil(60)
    }

    fn tick(self, field: u32) -> u32 {
        field * 60 / self.hz
    }

    fn check(self, header: u8, region: u32, fps: f64) -> Result<(), String> {
        if header != self.country
            || region != u32::from(self.hz == 50)
            || (fps - f64::from(self.hz)).abs() > 0.5
            || !fps.is_finite()
        {
            return Err(format!(
                "{} expected destination {} at {} Hz, got {header}, libretro region {region}, {fps:.3} Hz",
                self.name, self.country, self.hz
            ));
        }
        Ok(())
    }
}

fn caption(run: &emu::EmuRun, language: Language, row: usize, words: &str) -> Result<(), String> {
    let image = emu::crop_black(run.frame.as_ref().ok_or("no regional frame")?);
    if (image.width, image.height) != (256, 224) {
        return Err(format!(
            "regional frame {} by {}",
            image.width, image.height
        ));
    }
    language.check(&image, row, words)
}

fn route(
    core: &Path,
    control: &[u8],
    language: Language,
    p: Profile,
) -> Result<(String, Vec<u8>), String> {
    // Start with the preflighted SlowROM build. Only the destination and
    // checksum vary in memory. No regional image is exported or certified.
    let mut rom = control.to_vec();
    rom[sfc::LOROM_HEADER + 0x19] = p.country;
    sfc::fix_lorom_checksum(&mut rom)?;
    let header = sfc::inspect(&rom)?;
    let (title, info) = emu::region_boot(core, &rom)?;
    p.check(header.country, info.region, info.fps)?;
    caption(&title, language, 17, "MIDNIGHT SIGNAL")?;
    let mut battery = vec![0xff; 32768];
    let pad = |field| midnight::replay(p.tick(field));
    let clue = emu::drive_pad(core, &rom, None, p.field(48), pad)?;
    caption(&clue, language, 17, "THREE PULSES ON AN OLD TAPE")?;
    let end = emu::drive_battery(core, &rom, p.field(145), pad, &mut battery)?;
    caption(&end, language, 17, "RAW ENTRY KEPT")?;
    let saved = battery.clone();
    let log = emu::drive_battery(
        core,
        &rom,
        p.field(25),
        |f| {
            if (10..15).contains(&p.tick(f)) {
                1 << 2
            } else {
                0
            }
        },
        &mut battery,
    )?;
    caption(&log, language, 16, "PAST NIGHTS")?;
    caption(&log, language, 18, "VOICE STAMP   KEPT RAW")?;
    caption(&log, language, 20, "THREE PULSES  CORRECTED")?;
    if battery != saved {
        return Err("logbook read changed the regional save".into());
    }
    Ok((
        format!(
            "{} {} destination {} region {} {:.3} Hz, clue field {}, ending field {}, ROM {}",
            info.name,
            p.name,
            header.country,
            info.region,
            info.fps,
            clue.frames,
            end.frames,
            sfc::sha256_hex(&rom)
        ),
        saved,
    ))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = crate::flag_path(args, "--core").ok_or("region-check requires --core")?;
    let mut out = vec!["Cape Orion authored SlowROM diagnostic, emulator only".to_owned()];
    for (locale, language) in [("en", Language::English), ("ja", Language::Japanese)] {
        let control = midnight::scene_bank(repo, None, language)?;
        for profile in PROFILES {
            let (receipt, save) = route(&core, &control, language, profile)
                .map_err(|e| format!("{locale} {}: {e}", profile.name))?;
            let digest = sfc::sha256_hex(&save);
            if digest != "0e10e998e363baedace37a7c50b9cdce95e27109c6b43109bd217bb11c40a405" {
                return Err(format!("{locale} {} regional save differs", profile.name));
            }
            out.push(format!("{locale} {receipt}, SRAM {digest}"));
        }
    }
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_metadata_and_reported_video_rate_must_agree() {
        let [jp, us, pal] = PROFILES;
        assert!(jp.check(0, 0, 60.10).is_ok());
        assert!(us.check(1, 0, 60.10).is_ok());
        assert!(pal.check(2, 1, 50.01).is_ok());
        assert!(jp.check(1, 0, 60.10).is_err());
        assert!(pal.check(2, 0, 50.01).is_err());
        assert!(pal.check(2, 1, 60.10).is_err());
        assert!(us.check(1, 0, f64::NAN).is_err());
        assert_eq!(pal.field(60), 50);
        assert_eq!(pal.tick(50), 60);
        for p in PROFILES {
            for tick in 1..=180 {
                assert!(p.tick(p.field(tick)) >= tick);
                assert!(p.tick(p.field(tick) - 1) < tick);
            }
        }
    }
}
