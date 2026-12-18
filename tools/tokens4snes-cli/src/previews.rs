//! Integer-scale display copies. Native PNG hashes remain the capture receipts.
use crate::emu::{RgbImage, rgb_png, rgb_rows, scale_nearest};
use crate::{rombuild, sfc};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use std::{collections::BTreeSet, fs, io::Write, path::Path};

const CAP: usize = 4 * 1024 * 1024;

// Accept only our encoder's RGB8, noninterlaced, filter-zero, one-IDAT format.
// Rebuilding the envelope checks every fixed field, length and CRC.
pub(crate) fn decode(bytes: &[u8]) -> Result<RgbImage, String> {
    if !(58..=CAP).contains(&bytes.len()) {
        return Err("invalid PNG size".into());
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    let data = &bytes[41..bytes.len() - 16];
    if !(1..=1536).contains(&width)
        || !(1..=1024).contains(&height)
        || rgb_png(width, height, data) != bytes
    {
        return Err("expected the capture encoder's PNG layout".into());
    }
    let stride = width as usize * 3 + 1;
    let length = height as usize * stride;
    let mut rows = vec![0; length + 1];
    let mut z = Decompress::new(true);
    if !matches!(
        z.decompress(data, &mut rows, FlushDecompress::Finish),
        Ok(Status::StreamEnd)
    ) || z.total_in() != data.len() as u64
        || z.total_out() != length as u64
    {
        return Err("invalid PNG scanline stream".into());
    }
    let mut rgb = Vec::with_capacity(width as usize * height as usize);
    for row in rows[..length].chunks_exact(stride) {
        if row[0] != 0 {
            return Err("unexpected PNG scanline filter".into());
        }
        rgb.extend_from_slice(row[1..].as_chunks::<3>().0);
    }
    Ok(RgbImage { width, height, rgb })
}

fn enlarge(frame: &RgbImage) -> RgbImage {
    // 3x for gameplay, 6x for the cursor detail. Preserve wider diagnostic strips.
    let factor = (768 / frame.width).clamp(1, 6).min(1024 / frame.height);
    scale_nearest(frame, factor)
}

pub(crate) fn compress(frame: &RgbImage) -> Result<Vec<u8>, String> {
    let mut writer = ZlibEncoder::new(Vec::new(), Compression::best());
    writer
        .write_all(&rgb_rows(frame)?)
        .map_err(|e| e.to_string())?;
    let stream = writer.finish().map_err(|e| e.to_string())?;
    Ok(rgb_png(frame.width, frame.height, &stream))
}

fn inventory(dir: &Path, allow_readme: bool) -> Result<BTreeSet<String>, String> {
    if !dir.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
        return Err(format!("expected directory {}", dir.display()));
    }
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "invalid filename")?;
        let file = entry.file_type().map_err(|e| e.to_string())?.is_file();
        // The preview gallery index sits beside the enlarged frames. Native
        // captures stay PNG-only, and any other extra file still fails.
        if allow_readme && name == "README.md" {
            if !file {
                return Err(format!("unexpected entry in {}: {name}", dir.display()));
            }
            continue;
        }
        if !file || !name.ends_with(".png") {
            return Err(format!("unexpected entry in {}: {name}", dir.display()));
        }
        names.insert(name);
    }
    Ok(names)
}

fn process(src: &Path, dst: &Path, write: bool) -> Result<(), String> {
    let expected = enlarge(&decode(&sfc::read_capped(src, CAP)?)?);
    if write {
        rombuild::publish_file(dst, &compress(&expected)?, true)?;
    }
    // Compare pixels, allowing the compressor to evolve independently.
    let actual = decode(&sfc::read_capped(dst, CAP)?)?;
    if (actual.width, actual.height) != (expected.width, expected.height)
        || actual.rgb != expected.rgb
    {
        return Err("preview differs from capture".into());
    }
    Ok(())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut write = false;
    let mut flags = args.iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--write" if !write => write = true,
            "--repo-root" => {
                flags.next().ok_or("missing --repo-root value")?;
            }
            "--json" => {}
            _ => return Err("usage: previews [--write]".into()),
        }
    }
    let src = repo.join("docs/screens");
    let dst = repo.join("docs/previews");
    let names = inventory(&src, false)?;
    if names.is_empty() {
        return Err("no native captures".into());
    }
    if write && !dst.try_exists().map_err(|e| e.to_string())? {
        fs::create_dir(&dst).map_err(|e| e.to_string())?;
    }
    let copies = inventory(&dst, true)?;
    if let Some(extra) = copies.difference(&names).next() {
        return Err(format!("preview has no capture: {extra}"));
    }
    for name in &names {
        process(&src.join(name), &dst.join(name), write)
            .map_err(|e| format!("{name}: {e}. Rebuild with previews --write"))?;
    }
    Ok(format!("Verified {} pixel-exact previews", names.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mara_speaks_over_the_visible_calculator_result() {
        let image = decode(include_bytes!("../../../docs/screens/chat-cast.png")).unwrap();
        let mut frame = crate::emu::EmuFrame {
            width: image.width,
            height: image.height,
            rgb: image.rgb,
        };
        let check = crate::projection::chat_check::cast::recorded_mara;
        check(&frame).unwrap();
        frame.rgb[48 * 256 + 214] = [0, 0, 0];
        assert!(check(&frame).is_err());
    }

    #[test]
    fn quick_screen_shows_the_draft_quotient_and_remainder() {
        let image = decode(include_bytes!("../../../docs/screens/chat-quick.png")).unwrap();
        let mut frame = crate::emu::EmuFrame {
            width: image.width,
            height: image.height,
            rgb: image.rgb,
        };
        let check = crate::projection::chat_check::quick::recorded_division;
        check(&frame).unwrap();
        frame.rgb[23 * 8 * 256 + 9] = [0, 0, 0];
        assert!(check(&frame).is_err());
    }

    #[test]
    fn chat_screen_matches_the_recorded_controller_turn() {
        let image = decode(include_bytes!("../../../docs/screens/chat-v1.png")).unwrap();
        let mut frame = crate::emu::EmuFrame {
            width: image.width,
            height: image.height,
            rgb: image.rgb,
        };
        let check = |frame: &crate::emu::EmuFrame| crate::emu::legacy_chat_picture(
            frame, "HELLO", "Bot: Hello! How can I help you today?", 30, 64,
        );
        check(&frame).unwrap();
        frame.rgb[48 * 256 + 9] = [0, 0, 0];
        assert!(check(&frame).is_err());
    }

    #[test]
    fn chat_desk_matches_the_recorded_controller_turn() {
        let image = decode(include_bytes!("../../../docs/screens/rune-chat.png")).unwrap();
        let mut frame = crate::emu::EmuFrame {
            width: image.width,
            height: image.height,
            rgb: image.rgb,
        };
        let check = |frame: &crate::emu::EmuFrame| crate::emu::chat_picture(
            frame, "HELLO", "Bot: Hello! How can I help you today?", 30, 64,
        );
        check(&frame).unwrap();
        frame.rgb[56 * 256 + 9] = [0, 0, 0];
        assert!(check(&frame).is_err());
    }

    #[test]
    fn story_terminal_shows_the_recorded_prompt_reply_and_meter() {
        let image = decode(include_bytes!("../../../docs/screens/terminal-reply.png")).unwrap();
        let frame = crate::emu::EmuFrame {
            width: image.width,
            height: image.height,
            rgb: image.rgb,
        };
        crate::emu::reading_page(
            &frame,
            "OWL",
            "The owl said, \"",
            Some("Hello, little boy. Can you help me?\" The owl said, \"Yes, I can help you.\""),
            47,
            47,
        )
        .unwrap();
    }

    #[test]
    fn published_previews_match_every_native_pixel() {
        run(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), &[]).unwrap();
    }

    #[test]
    fn preview_roundtrip_detects_substitution_and_orphans() {
        let tmp = crate::scratch::Scratch::new("preview-tests").unwrap();
        let repo = tmp.path();
        let src = repo.join("docs/screens");
        let dst = repo.join("docs/previews");
        fs::create_dir_all(&src).unwrap();
        let write = ["--write".to_owned()];
        assert!(run(repo, &write).is_err());
        assert!(run(repo, &["--bad".to_owned()]).is_err());
        let image = RgbImage {
            width: 2,
            height: 2,
            rgb: vec![[1; 3], [2; 3], [3; 3], [4; 3]],
        };
        let native = crate::emu::encode_png(&image).unwrap();
        fs::write(src.join("test.png"), &native).unwrap();
        run(repo, &write).unwrap();
        let copy = decode(&fs::read(dst.join("test.png")).unwrap()).unwrap();
        assert_eq!((copy.width, copy.height), (12, 12));
        for (i, pixel) in copy.rgb.iter().enumerate() {
            assert_eq!(*pixel, image.rgb[i / 72 * 2 + i % 12 / 6]);
        }
        let mut bad = copy;
        bad.rgb[49][1] ^= 1;
        fs::write(dst.join("test.png"), compress(&bad).unwrap()).unwrap();
        assert!(run(repo, &[]).unwrap_err().contains("differs"));
        fs::write(dst.join("extra.png"), &native).unwrap();
        assert!(run(repo, &write).unwrap_err().contains("no capture"));
        assert!(decode(&native[..32]).is_err());
        assert!(decode(&rgb_png(1, 1, &[0; 4])).is_err());
        let mut broken = native;
        broken[30] ^= 1;
        assert!(decode(&broken).is_err());
    }

    #[test]
    fn preview_directory_allows_only_the_gallery_readme() {
        let tmp = crate::scratch::Scratch::new("preview-readme").unwrap();
        let repo = tmp.path();
        let src = repo.join("docs/screens");
        let dst = repo.join("docs/previews");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        let image = RgbImage {
            width: 2,
            height: 2,
            rgb: vec![[1; 3], [2; 3], [3; 3], [4; 3]],
        };
        let native = crate::emu::encode_png(&image).unwrap();
        fs::write(src.join("test.png"), &native).unwrap();
        run(repo, &["--write".to_owned()]).unwrap();
        fs::write(dst.join("README.md"), b"gallery\n").unwrap();
        assert!(run(repo, &[]).unwrap().contains("Verified 1"));
        fs::write(dst.join("notes.txt"), b"no\n").unwrap();
        let err = run(repo, &[]).unwrap_err();
        assert!(
            err.contains("unexpected entry") && err.contains("notes.txt"),
            "{err}"
        );
        fs::remove_file(dst.join("notes.txt")).unwrap();
        fs::write(src.join("README.md"), b"no\n").unwrap();
        let err = run(repo, &[]).unwrap_err();
        assert!(
            err.contains("docs/screens") && err.contains("README.md"),
            "{err}"
        );
    }
}
