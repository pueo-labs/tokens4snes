//! Recheck a kit after copying it, optionally exercising controller 1 at reset.
use super::{Cart, check, checksums, manifest, selected_carts};
use crate::{emu, flag_path, read_capped};
use std::{fmt::Write, path::Path};

fn probe(file: &str) -> (&'static str, u16) {
    match file {
        "20-picture-letters.sfc"
        | "21-picture-letters-turntable.sfc"
        | "25-good-measure.sfc"
        | "26-good-measure-composition.sfc" => ("Start", 1 << 3),
        "40-pulse-deck-jam.sfc" => ("Y", 1 << 1),
        "22-pulse-deck.sfc" | "23-pulse-deck-echo.sfc" => ("X", 1 << 9),
        _ => ("A", 1 << 8),
    }
}

fn boot(core: &Path, rom: &[u8], file: &str) -> Result<String, String> {
    let (name, button) = probe(file);
    // The full guitar bank takes longer to upload than the short cadence kit.
    let tap = if file == "25-good-measure.sfc" { 150 } else { 90 };
    let fields = [tap - 12, tap - 1, tap + 5, tap + 16];
    let view = |held: bool, press: bool| {
        let pad = |field| {
            if (held && field < tap - 10) || (press && field == tap) {
                button
            } else {
                0
            }
        };
        // Include the short PLAYING status in the kana listening fixture.
        let mut frames = Vec::new();
        emu::drive_pad_checkpoints(core, rom, pad, &fields, 0, |run| {
            let frame = run.frame.as_ref().ok_or("no video")?;
            if frame.rgb.is_empty() || frame.rgb.iter().all(|p| *p == frame.rgb[0]) {
                return Err(format!("{file}: blank frame {}", run.frames));
            }
            frames.push((frame.width, frame.height, frame.rgb.clone()));
            Ok(())
        })?;
        Ok::<_, String>(frames)
    };
    let idle = view(false, false)?;
    if view(true, false)? != idle {
        return Err(format!(
            "{file}: holding {name} from reset changed the idle screen"
        ));
    }
    let pressed = view(false, true)?;
    if pressed[..2] != idle[..2] {
        return Err(format!(
            "{file}: screens diverged before {name} was pressed"
        ));
    }
    if pressed == idle {
        return Err(format!("{file}: no visible response to fresh {name}"));
    }
    if view(true, true)? != pressed {
        return Err(format!(
            "{file}: releasing and pressing {name} again did not reproduce the fresh press"
        ));
    }
    Ok(format!("{file} {name}"))
}

fn inventory(dir: &Path, carts: &[Cart], authored: bool) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let is_rom = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("sfc") || s.eq_ignore_ascii_case("smc"));
        if is_rom
            && !carts
                .iter()
                .any(|c| (!authored || !c.model) && entry.file_name() == c.file)
        {
            return Err(format!("unexpected cartridge {}", path.display()));
        }
    }
    Ok(())
}

pub(crate) fn verify(repo: &Path, args: &[String]) -> Result<String, String> {
    let dir = if args.iter().any(|a| a == "--out-dir") {
        flag_path(args, "--out-dir").ok_or("missing --out-dir path")?
    } else {
        repo.join("build/playtest")
    };
    let authored = args.iter().any(|v| v == "--authored-only");
    let extended = args.iter().any(|v| v == "--extended");
    let carts = selected_carts(extended);
    let core = if args.iter().any(|s| s == "--core") {
        Some(flag_path(args, "--core").ok_or("missing --core path")?)
    } else {
        None
    };
    inventory(&dir, &carts, authored)?;
    let mut built = vec![];
    let mut skipped = vec![];
    for cart in &carts {
        if authored && cart.model {
            skipped.push(*cart);
            continue;
        }
        built.push(check(*cart, &dir.join(cart.file)).map_err(|e| format!("{}: {e}", cart.file))?);
    }
    let sums = checksums(&built);
    for (name, expected) in [
        ("SHA256SUMS", sums),
        ("MANIFEST.md", manifest(&built, &skipped, extended)),
    ] {
        let bytes = read_capped(&dir.join(name), 1024 * 1024)?;
        if bytes != expected.as_bytes() {
            let line = expected
                .lines()
                .zip(String::from_utf8_lossy(&bytes).lines())
                .position(|(a, b)| a != b);
            return Err(format!(
                "{name} differs from cartridge metadata at {}",
                line.map_or("file boundary".to_string(), |i| format!("line {}", i + 1))
            ));
        }
    }
    let mut report = format!(
        "{} images match checksums, preflight and manifest",
        built.len()
    );
    if let Some(core) = core {
        for b in built.iter().filter(|b| !b.cart.model) {
            let rom = read_capped(&dir.join(b.cart.file), crate::sfc::MAX_ROM)?;
            if crate::sfc::sha256_hex(&rom) != b.sha256 {
                return Err(format!("{} changed before replay", b.cart.file));
            }
            let line = boot(&core, &rom, b.cart.file)?;
            let _ = write!(report, "\n{line} held, released and tapped");
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_accepts_saves_but_catches_wrong_editions() {
        let scratch = crate::scratch::Scratch::new("kit-inventory").unwrap();
        let dir = scratch.path();
        let carts = selected_carts(false);
        std::fs::write(dir.join("notes.txt"), "keep").unwrap();
        std::fs::write(dir.join("01-midnight-signal-en.srm"), [0; 32]).unwrap();
        inventory(dir, &carts, true).unwrap();
        let live = carts.iter().find(|c| c.model).unwrap().file;
        std::fs::write(dir.join(live), []).unwrap();
        assert!(inventory(dir, &carts, true).unwrap_err().contains(live));
        inventory(dir, &carts, false).unwrap();
        std::fs::write(dir.join("extra.SFC"), []).unwrap();
        assert!(inventory(dir, &carts, false).unwrap_err().contains("extra.SFC"));
    }
}
