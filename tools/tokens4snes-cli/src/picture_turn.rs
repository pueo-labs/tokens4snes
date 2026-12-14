//! Native turntable replay and an independent inverse-transform pixel reference.
use super::{ShapeModel, emu, features, fit_lighting, flag_path, image, postcard, score};
use std::path::Path;

const A: u16 = 1 << 8;
const B: u16 = 1;
const START: u16 = 1 << 3;
const LEFT: u16 = 1 << 6;
const RIGHT: u16 = 1 << 7;
const X: u16 = 1 << 9;
const Y: u16 = 1 << 1;

fn color_at(x: i32, y: i32, cells: &[u8], inks: &[u16; 4]) -> u16 {
    if (64..192).contains(&x) && (64..160).contains(&y) {
        let id = cells[(y as usize - 64) / 8 * 16 + (x as usize - 64) / 8];
        inks[usize::from(id)]
    } else if (56..200).contains(&x) && (56..168).contains(&y) {
        0x6f9d
    } else if (64..208).contains(&x) && (64..176).contains(&y) {
        0x1064
    } else {
        match (x.rem_euclid(8), y.rem_euclid(8)) {
            (0..=4, 0) => 0x20e8,
            (4..=7, 5) => 0x18a6,
            _ => 0x1cc7,
        }
    }
}

fn pixels(frame: &emu::RgbImage, cells: &[u8], cool: u8, angle: i16) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) {
        return Err("turntable viewport changed".into());
    }
    let font = crate::scene_tiles::lettering();
    let (a, b): (i32, i32) = match angle {
        -2 => (224, 136),
        -1 => (240, 72),
        0 => (232, 0),
        1 => (240, -72),
        2 => (224, -136),
        _ => return Err("invalid print angle".into()),
    };
    let c = -b;
    let hud: [(usize, &[u8]); 3] = [
        (8, b"POSTCARD HARBOR"),
        (200, b"LEFT RIGHT TURN"),
        (208, b"B BACK   START EDIT"),
    ];
    for y in 0..224 {
        for x in 0..256 {
            // The PPU truncates each scanline product to six fractional bits.
            // The first visible Mode 7 raster is scanline one.
            let sy = y as i32 + 1;
            let u = (128 * 256 - a * 128 - b * 112 + ((b * sy) & !63) + a * x as i32) >> 8;
            let v = (112 * 256 - c * 128 - a * 112 + ((a * sy) & !63) + c * x as i32) >> 8;
            let letter = hud.iter().any(|&(top, text)| {
                if !(top..top + 8).contains(&y) || x < 16 {
                    return false;
                }
                text.get((x - 16) / 8).is_some_and(|ch| {
                    ch.is_ascii_uppercase()
                        && font[usize::from(ch - b'A' + 1)][(y - top) * 2] & (128 >> ((x - 16) % 8))
                            != 0
                })
            });
            let color = if letter {
                0x5f7b
            } else {
                color_at(u, v, cells, &super::INKS[cool as usize])
            };
            let rgb = frame.rgb[y * 256 + x];
            if rgb
                .into_iter()
                .enumerate()
                .any(|(i, n)| u16::from(n >> 3) != (color >> (5 * i)) & 31)
            {
                return Err(format!(
                    "turn {angle} pixel {x},{y} from {u},{v} expected {color:04x}, got {rgb:?}"
                ));
            }
        }
    }
    Ok(())
}
pub(super) fn check(
    repo: &Path,
    core: &Path,
    rom: &[u8],
    weights: &ShapeModel,
    prompt: &str,
    args: &[String],
) -> Result<(), String> {
    let cells = postcard(weights, prompt);
    let cool = u8::from(score(&fit_lighting(), &features(prompt)) >= 0);
    let pad = |f| match f {
        24 => A,
        46 => X | Y | A,
        60..=66 => RIGHT,
        75 => RIGHT,
        83 => RIGHT,
        91 => LEFT,
        99 => LEFT,
        107 => LEFT,
        115 => LEFT,
        123 => LEFT,
        140 => B,
        _ => 0,
    };
    let mut angles = Vec::new();
    emu::drive_pad_checkpoints(
        core,
        rom,
        pad,
        &[54, 71, 80, 87, 94, 103, 111, 119, 130, 156],
        0x800,
        |run| {
            let w = run.wram_prefix(0x800)?;
            let frame = emu::crop_black(run.frame.as_ref().ok_or("missing turned postcard")?);
            if w[0x58] != 1 || w[0x500..0x5c0] != cells {
                return Err("view changed the learned canvas or ran the decoder".into());
            }
            if run.frames == 156 {
                if w[0x52] != 0 {
                    return Err("B did not lower the print".into());
                }
                return super::check_view(&frame, &cells, cool, true);
            }
            let theta = i16::from_le_bytes([w[0x54], w[0x55]]);
            if w[0x52] != 7 {
                return Err(format!("turntable unavailable at {}", run.frames));
            }
            pixels(&frame, &cells, cool, theta)?;
            if run.frames == 80
                && let Some(out) = flag_path(args, "--turn-capture")
            {
                crate::scene_tiles::publish_capture(&frame, &out)?;
            }
            angles.push(theta);
            Ok(())
        },
    )?;
    if angles != [0, 1, 2, 2, 1, 0, -1, -2, -2] {
        return Err(format!("turntable input sequence differs: {angles:?}"));
    }
    // Cold boot from a real saved page, inspect without writing, then start
    // the editor and submit a new print. Exercise the override on a second ROM.
    for probe in [false, true] {
        let diagnostic;
        let cart = if probe {
            diagnostic = image(repo, prompt, weights, true, true)?;
            &diagnostic[..]
        } else {
            rom
        };
        let mut sram = vec![255; 2048];
        // File another caption, then cold-boot with a different working draft.
        // This exposes an editor that accidentally copies the working caption.
        let save = |f| match f {
            24 => START,
            38 => 1 << 2,
            52 => RIGHT,
            62 => A,
            76 => START,
            90 => X,
            _ => 0,
        };
        emu::drive_battery(core, cart, 116, save, &mut sram)?;
        let before = sram.clone();
        let editor = |f| match f {
            24 => Y,
            38 => A,
            69 => RIGHT,
            78 => START,
            110 => 1 << 2,
            121 => A,
            135 => START,
            _ => 0,
        };
        let inspecting = emu::drive_battery(core, cart, 74, editor, &mut sram)?;
        let w = inspecting.wram_prefix(0x800)?;
        if w[0x52] != 7
            || w[0x5c] != u8::from(probe)
            || w[0x5e] != if probe { prompt.len() as u8 } else { 0 }
            || sram != before
        {
            return Err("inspection changed the battery or failed to guard its multiplier".into());
        }
        let frame = emu::crop_black(inspecting.frame.as_ref().ok_or("missing filed postcard")?);
        pixels(
            &frame,
            &postcard(weights, "B"),
            u8::from(score(&fit_lighting(), &features("B")) >= 0),
            1,
        )?;
        let surfaced = emu::drive_battery(core, cart, 100, editor, &mut sram)?;
        let w = surfaced.wram_prefix(0x800)?;
        if w[0x52] != 0
            || w[0x58] != 1
            || w[0x700..0x702] != *b"B\0"
            || w[0x46] != 0
            || sram != before
        {
            return Err(
                "Start did not restore the filed caption to the editor before compute".into(),
            );
        }
        // The mode register is write-only. Verify the restored PPU tilemap,
        // character patterns and palette on the actual editor before submit.
        super::check_layout(
            &emu::crop_black(surfaced.frame.as_ref().ok_or("missing restored editor")?),
            None,
            u8::from(score(&fit_lighting(), &features("B")) >= 0),
            &super::editor_labels(b"B", None),
        )?;
        let edited = emu::drive_battery(core, cart, 156, editor, &mut sram)?;
        let w = edited.wram_prefix(0x800)?;
        let copy = postcard(weights, "A");
        if w[0x52] != 0
            || w[0x58] != 2
            || w[0x5a] != 0x80
            || w[0x5c] != u8::from(probe)
            || w[0x700..0x702] != *b"A\0"
            || w[0x500..0x5c0] != copy
            || sram != before
            || w[0x5e] != if probe { prompt.len() as u8 + 1 } else { 0 }
        {
            return Err(format!(
                "editing after a turn failed: {:02x?}, state {:02x?}, text {:02x?}",
                &w[0x50..0x61],
                &w[0x30..0x50],
                &w[0x700..0x714]
            ));
        }
        super::check_view(
            &emu::crop_black(edited.frame.as_ref().ok_or("missing edited print")?),
            &copy,
            u8::from(score(&fit_lighting(), &features("A")) >= 0),
            true,
        )?;
    }
    Ok(())
}
