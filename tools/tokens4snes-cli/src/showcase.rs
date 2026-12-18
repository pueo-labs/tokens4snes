//! A host-only room around a verified capture. The display is always front-facing.
use crate::{
    emu::{RgbImage, scale_nearest},
    previews, rombuild, sfc,
};
use std::path::Path;

const W: usize = 400;
const H: usize = 304;
const X: usize = 72;
const Y: usize = 30;
const SCALE: usize = 3;
const SCENE: &str = "docs/screens/rune-chat.png";
const VIEWS: [(&str, i32); 3] = [("fixed", 0), ("left", -1), ("right", 1)];

type Ink = [u8; 3];
const NIGHT: Ink = [17, 21, 37];
const SHADOW: Ink = [29, 30, 45];
const EDGE: Ink = [52, 51, 65];
const LIGHT: Ink = [208, 167, 115];
const AMBER: Ink = [255, 192, 94];

fn surround(view: i32) -> RgbImage {
    let mut image = RgbImage {
        width: W as u32,
        height: H as u32,
        rgb: vec![[40, 52, 79]; W * H],
    };
    let mut rect = |x: i32, y: usize, w: i32, h: usize, color: Ink| {
        let x0 = x.clamp(0, W as i32) as usize;
        let x1 = (x + w).clamp(0, W as i32) as usize;
        for row in y..(y + h).min(H) {
            image.rgb[row * W + x0..row * W + x1].fill(color);
        }
    };

    // Distant lights and rooflines seen through a pair of sash windows.
    for i in 0..72 {
        rect(
            (i * 137) % 401 + 13 * view,
            (i * 61 % 158) as usize,
            1,
            1,
            [159, 163, 180],
        );
    }
    for i in -1i32..=21 {
        let x = i * 20 + 13 * view;
        let y = 160 + (i * 37).rem_euclid(53) as usize;
        rect(x, y, 21, 100, SHADOW);
        rect(x + 4, y - 5, 3, 5, SHADOW);
        for j in 0..4 {
            if (i + j).rem_euclid(3) == 0 {
                rect(x + 4 + j * 4, y + 6, 2, 4, LIGHT);
            }
        }
    }
    for x in [18, 375] {
        rect(x + 8 * view, 0, 7, 248, NIGHT);
        rect(x + 8 * view, 0, 1, 248, EDGE);
    }
    for y in [86, 238] {
        rect(0, y, W as i32, 6, NIGHT);
        rect(0, y, W as i32, 1, EDGE);
    }
    rect(0, 244, 400, 32, [46, 37, 49]);
    rect(0, 268, 400, 36, [101, 65, 58]);
    for y in [269, 278, 291, 303] {
        rect(0, y, 400, 1, [63, 43, 47]);
        rect(0, y + 1, 400, 1, [145, 91, 65]);
    }
    rect(35 - view, 279, 330, 8, [67, 46, 47]);
    rect(46 - view, 281, 308, 4, [48, 36, 43]);

    // The wood sleeve projects towards the viewer. Its rear and front edges
    // shift in opposite directions about the glass plane.
    let front = -3 * view;
    for x in [68, 293] {
        rect(x + front, 274, 39, 9, NIGHT);
    }
    rect(44 + 4 * view, 12, 312, 262, [76, 48, 45]);
    rect(43 + front, 9, 314, 269, NIGHT);
    rect(44 + front, 10, 312, 266, [135, 80, 52]);
    rect(46 + front, 10, 308, 2, LIGHT);
    rect(45 + front, 274, 310, 2, [84, 46, 41]);
    for i in 0..32 {
        let x = 46 + front + (i * 47) % 264;
        rect(x, 13 + (i % 4) as usize, 18 + i % 17, 1, [158, 99, 61]);
    }
    rect(47 + front, 17, 306, 255, [78, 46, 43]);
    rect(48 + front, 18, 304, 253, EDGE);
    rect(49 + front, 19, 302, 1, [116, 107, 103]);
    rect(50 + front, 20, 300, 250, SHADOW);
    for x in [53, 338] {
        for y in (33..252).step_by(4) {
            rect(x + front, y, 9, 3, EDGE);
            rect(x + front, y, 9, 2, NIGHT);
        }
    }
    rect(65 + front, 23, 270, 238, [76, 75, 81]);
    rect(66 + front, 24, 268, 236, [11, 14, 25]);
    rect(69, 27, 262, 230, NIGHT);
    for x in [72, 84, 96] {
        rect(x + front, 263, 10, 5, NIGHT);
        rect(x + front, 263, 9, 3, [118, 109, 103]);
        rect(x + front, 263, 9, 1, LIGHT);
    }
    rect(194 + front, 264, 12, 2, LIGHT);
    rect(198 + front, 262, 4, 6, LIGHT);
    rect(301 + front, 264, 3, 2, AMBER);
    rect(309 + front, 262, 18, 6, NIGHT);
    rect(310 + front, 263, 16, 3, [142, 83, 61]);

    // Foreground book spines cross the edge of the desk.
    for (x, y, width, ink) in [(342, 286, 55, [44, 61, 67]), (350, 278, 50, [123, 59, 51])] {
        let x = x - 9 * view;
        rect(x, y, width, 8, NIGHT);
        rect(x + 1, y, width - 2, 7, ink);
        rect(x + 2, y, width - 4, 1, LIGHT);
        rect(x + 6, y + 1, 1, 6, LIGHT);
        rect(x + 10, y + 1, 1, 6, LIGHT);
    }
    image
}

fn render(frame: &RgbImage, view: i32) -> Result<RgbImage, String> {
    if (frame.width, frame.height, frame.rgb.len()) != (256, 224, 256 * 224) {
        return Err("showcase requires a 256 by 224 capture".into());
    }
    let mut room = surround(view);
    for (y, row) in frame.rgb.as_chunks::<256>().0.iter().enumerate() {
        let start = (Y + y) * W + X;
        room.rgb[start..start + 256].copy_from_slice(row);
    }
    Ok(scale_nearest(&room, SCALE as u32))
}

fn verify(view: &RgbImage, frame: &RgbImage) -> Result<(), String> {
    if (view.width as usize, view.height as usize) != (W * SCALE, H * SCALE) {
        return Err("showcase size mismatch".into());
    }
    for y in 0..224 * SCALE {
        let offset = ((Y * SCALE + y) * W + X) * SCALE;
        for x in 0..256 * SCALE {
            if view.rgb[offset + x] != frame.rgb[y / SCALE * 256 + x / SCALE] {
                return Err(format!("showcase changed display pixel ({x}, {y})"));
            }
        }
    }
    Ok(())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut force = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--force" if !force => force = true,
            "--json" => {}
            "--repo-root" => {
                args.next().ok_or("missing --repo-root value")?;
            }
            _ => return Err("usage: showcase [--force]".into()),
        }
    }
    let bytes = sfc::read_capped(&repo.join(SCENE), 2 * 1024 * 1024)?;
    let digest = sfc::sha256_hex(&bytes);
    let inventory = sfc::read_capped(&repo.join("docs/screenshot-sha256.txt"), 1024 * 1024)?;
    if !std::str::from_utf8(&inventory)
        .map_err(|e| e.to_string())?
        .lines()
        .any(|line| line == format!("{digest}  {SCENE}"))
    {
        return Err("unverified Rune capture".into());
    }
    let frame = previews::decode(&bytes)?;
    let dest = repo.join("build/showcase");
    let files = VIEWS.map(|(name, view)| (dest.join(format!("{name}.png")), view));
    for (path, _) in &files {
        if !force && path.try_exists().map_err(|e| e.to_string())? {
            return Err(format!(
                "{} exists, use --force to replace the views",
                path.display()
            ));
        }
    }
    for (path, view) in files {
        let encoded = previews::compress(&render(&frame, view)?)?;
        verify(&previews::decode(&encoded)?, &frame)?;
        rombuild::publish_file(&path, &encoded, force)?;
    }
    Ok(format!(
        "Host showcase in {} (fixed, left, right). Verified 768 by 672 display against {SCENE} SHA-256 {digest}",
        dest.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_has_depth_and_all_three_displays_are_identical() {
        let frame =
            previews::decode(include_bytes!("../../../docs/screens/rune-chat.png")).unwrap();
        for (_, view) in VIEWS {
            let mut rendered = render(&frame, view).unwrap();
            verify(&rendered, &frame).unwrap();
            let pixel = |x: i32, y| rendered.rgb[(y * W * SCALE + x as usize) * SCALE];
            assert_eq!(pixel(18 + 8 * view, 60), EDGE);
            assert_eq!(pixel(302 - 3 * view, 265), AMBER);
            assert_eq!(pixel(356 - 9 * view, 281), LIGHT);
            let last = ((Y + 224) * SCALE - 1) * W * SCALE + (X + 256) * SCALE - 1;
            rendered.rgb[last][0] ^= 1;
            assert!(verify(&rendered, &frame).is_err());
        }
        let small = RgbImage {
            width: 1,
            height: 1,
            rgb: vec![[0; 3]],
        };
        assert!(render(&small, 0).is_err());
        assert!(verify(&small, &frame).is_err());
    }

    #[test]
    fn only_a_verified_frame_can_publish_and_replace_the_set() {
        let scratch = crate::scratch::Scratch::new("showcase").unwrap();
        let root = scratch.path();
        let src = root.join(SCENE);
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, include_bytes!("../../../docs/screens/rune-chat.png")).unwrap();
        let hashes = root.join("docs/screenshot-sha256.txt");
        std::fs::write(&hashes, "bad digest").unwrap();
        assert!(run(root, &[]).unwrap_err().contains("unverified"));
        std::fs::write(&hashes, include_str!("../../../docs/screenshot-sha256.txt")).unwrap();
        assert!(run(root, &["--write".into()]).is_err());
        let dir = root.join("build/showcase");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("right.png"), "existing").unwrap();
        assert!(run(root, &[]).unwrap_err().contains("--force"));
        assert!(!dir.join("fixed.png").exists());
        run(root, &["--force".into()]).unwrap();
        for (name, _) in VIEWS {
            assert!(dir.join(format!("{name}.png")).is_file());
        }
    }
}
