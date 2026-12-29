//! Finished-picture A/B comparison (#263). The assembly changes registers
//! only after the existing painter, signature and PPU readback are complete.
use super::{
    CAPTIONS, Composer, Layer, LayerPx, PARITY_REGIONS, emu, five_bit, layers, min_text_contrast,
    ppu, reference, split, widen,
};
use crate::composer::{Image, PAD_START, Run, W_DONE, caption_pad, compare};
use std::path::Path;

const INK: [u16; 3] = [1, 2, 2];
const SHEEN: [u16; 3] = [4, 3, 2];
const INDEX: usize = 0x012e;
type Color = [u16; 3];

fn glint(x: usize, y: usize) -> bool {
    let (left, right) = match y {
        114 => (179, 186),
        117 => (173, 185),
        122 => (174, 194),
        128..=129 => (167, 187),
        136 => (172, 203),
        145..=146 => (156, 196),
        _ => return false,
    };
    (left..=right).contains(&x)
}

fn ink(color: Color) -> Result<Color, String> {
    // A strict positive floor in every component keeps the operation
    // injective on the painted palette. Adjacent tones cannot collapse.
    if (0..3).any(|i| color[i] <= INK[i]) {
        return Err(format!("drying ink would hit the dark floor at {color:?}"));
    }
    Ok([0, 1, 2].map(|i| color[i] - INK[i]))
}

fn frames(px: &[LayerPx], water: bool) -> Result<Vec<Vec<Color>>, String> {
    let plain: Vec<_> = px.iter().map(|p| split(p.color)).collect();
    let mut dark = plain.clone();
    let mut shine = plain.clone();
    for (at, pixel) in px.iter().enumerate() {
        if matches!(pixel.layer, Layer::Near | Layer::Far)
            && !super::in_band_window(at % 256, at / 256)
        {
            dark[at] = ink(plain[at])?;
        }
        if water && pixel.layer == Layer::Far && glint(at % 256, at / 256) {
            shine[at] = [0, 1, 2].map(|i| (plain[at][i] + SHEEN[i]).min(31));
        }
    }
    let mut out = vec![plain, dark];
    if water {
        out.push(shine);
    }
    for variant in &out[1..] {
        if variant == &out[0] {
            return Err("finish changed no pixels".into());
        }
        if min_text_contrast(px, variant) != min_text_contrast(px, &out[0]) {
            return Err("finish changed text contrast".into());
        }
    }
    Ok(out)
}

pub(super) fn guard(image: &Image) -> Result<(), String> {
    for (i, &caption) in CAPTIONS.iter().enumerate() {
        let plan = reference::parse(caption);
        let mut r = Composer::new(&image.kits[plan.kit], i);
        r.run();
        let p = ppu(&r, i, 0);
        let px = layers(r.k, &p, usize::from(plan.time));
        frames(&px, plan.kit == 0).map_err(|e| format!("{caption}: {e}"))?;
        if plan.kit == 0 {
            for (at, q) in px.iter().enumerate() {
                if q.layer == Layer::Far
                    && glint(at % 256, at / 256)
                    && !p.cgram[32 + 5..=32 + 8].contains(&q.color)
                {
                    return Err(format!(
                        "{caption}: reflection outside the water at {},{}",
                        at % 256,
                        at / 256
                    ));
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Results {
    captions: usize,
    coasts: usize,
    ink_pixels: usize,
    water_pixels: usize,
    latest: u32,
    floor: Option<u16>,
}

impl Results {
    pub(super) fn check(
        &mut self,
        core: &Path,
        image: &Image,
        caption: usize,
        stock: &Run,
        px: &[LayerPx],
        dir: Option<&Path>,
    ) -> Result<(), String> {
        let coast = reference::parse(CAPTIONS[caption]).kit == 0;
        let want = frames(px, coast)?;
        let count = want.len() as u32;
        let base = stock.completed + 8;
        let returned = base + count * 10;
        // Cycle back to the original, then leave with an effect still on.
        // The menu setup itself must clear the extra HDMA channel and blend.
        let exit = returned + (count - 1) * 10;
        let mut fields = vec![PAD_START - 5, base];
        fields.extend(base + 1..=exit);
        fields.push(exit + 60);
        let drive = caption_pad(caption);
        let pad = |f: u32| {
            if (base..exit).contains(&f) && (f - base) % 10 < 5 {
                1 << 8 // hold A across several reads
            } else if (exit..exit + 3).contains(&f) {
                1 // B back to the menu
            } else {
                drive(f)
            }
        };
        let mut menu = None;
        let mut crop = None;
        let mut arrived = None;
        emu::drive_pad_checkpoints(core, &image.rom, pad, &fields, 0x10000, |run| {
            let frame = run.frame.as_ref().ok_or("missing comparison frame")?;
            if run.frames < base {
                menu = Some(frame.rgb.clone());
                return Ok(());
            }
            if run.frames > exit {
                if menu.as_ref() != Some(&frame.rgb) {
                    return Err("comparison did not restore the original menu".into());
                }
                return Ok(());
            }
            if run.wram[W_DONE] != 1 {
                return Err("comparison did not reach the finished scene".into());
            }
            if [base, returned, exit].contains(&run.frames) {
                for (name, at, len) in PARITY_REGIONS {
                    compare(name, &run.wram[at..at + len], &stock.wram[at..at + len])?;
                }
            }
            let got = five_bit(frame, &want[0], &mut crop)?;
            if run.frames == base {
                if got != want[0] || run.wram[INDEX] != 0 {
                    return Err("first view differs from stock".into());
                }
                return Ok(());
            }
            let elapsed = run.frames - base - 1;
            let turn = elapsed / 10;
            let prior = (turn % count) as usize;
            let next = (prior + 1) % want.len();
            let latency = elapsed % 10 + 1;
            if got == want[next] {
                if arrived != Some(turn) {
                    self.latest = self.latest.max(latency);
                    arrived = Some(turn);
                    if let Some(dir) = dir.filter(|_| next != 0 && turn < count) {
                        let name = if next == 1 { "ink" } else { "sheen" };
                        let file = dir.join(format!("caption-{:02}-{name}.png", caption + 1));
                        std::fs::write(file, emu::encode_png(&widen(&got))?)
                            .map_err(|e| e.to_string())?;
                    }
                }
            } else if arrived == Some(turn) || got != want[prior] || latency == 10 {
                let at = got
                    .iter()
                    .zip(&want[next])
                    .position(|(a, b)| a != b)
                    .unwrap();
                return Err(format!(
                    "finish {next} at field {} differs at {},{}: {:?}, expected {:?}",
                    run.frames,
                    at % 256,
                    at / 256,
                    got[at],
                    want[next][at]
                ));
            }
            if latency == 10 && run.wram[INDEX] as usize != next {
                return Err("A hold skipped a finish".into());
            }
            Ok(())
        })?;
        self.captions += 1;
        self.coasts += usize::from(coast);
        for (at, (base, ink)) in want[0].iter().zip(&want[1]).take(px.len()).enumerate() {
            if base != ink {
                self.ink_pixels += 1;
                let floor = *ink.iter().min().unwrap();
                self.floor = Some(self.floor.map_or(floor, |prev| prev.min(floor)));
            }
            if coast && want[2][at] != *base {
                self.water_pixels += 1;
            }
        }
        Ok(())
    }

    pub(super) fn summary(&self, image: &Image) -> String {
        format!(
            "Finished-picture comparison ROM {}. {} captions, {} coasts. Ink changed {} painted pixels, minimum component {}. Sheen changed {} water pixels. Maximum fields from A to full picture = {}. Text contrast, state, steps and PPU readback match stock. Held A, return to stock and B from an active finish to the menu passed. Emulator frame parity only.",
            crate::sfc::sha256_hex(&image.rom),
            self.captions,
            self.coasts,
            self.ink_pixels,
            self.floor.unwrap_or_default(),
            self.water_pixels,
            self.latest
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_can_change_the_top_row_of_a_padded_picture() {
        let plain = vec![[15, 10, 9]; 256 * 224];
        let dark = vec![ink(plain[0]).unwrap(); plain.len()];
        let padded = |picture: &[Color]| {
            let mut rgb = vec![[0; 3]; 256 * 8];
            rgb.extend(widen(picture).rgb);
            rgb.resize(256 * 240, [0; 3]);
            emu::EmuFrame {
                width: 256,
                height: 240,
                rgb,
            }
        };
        let mut crop = None;
        let first = five_bit(&padded(&plain), &plain, &mut crop).unwrap();
        assert_eq!(crop, Some(8));
        let next = five_bit(&padded(&dark), &plain, &mut crop).unwrap();
        assert!(first == plain);
        assert!(
            next == dark,
            "ink started at {:?} instead of {:?}",
            next[0],
            dark[0]
        );
        let mut shorter = padded(&dark);
        shorter.height = 224;
        shorter.rgb.truncate(256 * 224);
        assert!(five_bit(&shorter, &plain, &mut crop).is_err());
    }

    #[test]
    fn reject_crushed_ink_and_keep_each_distinct_shade() {
        assert!(ink([1, 4, 8]).is_err());
        assert!(ink([7, 2, 5]).is_err());
        assert!(ink([4, 3, 1]).is_err());
        assert_eq!(ink([2, 3, 5]).unwrap(), [1, 1, 3]);
        assert_eq!(ink([3, 5, 7]).unwrap(), [2, 3, 5]);
    }

    #[test]
    fn build_guard_checks_every_caption_and_waterline() {
        let repo = crate::rombuild::repo_root_from_manifest();
        let study = super::super::finish_image(&repo).unwrap();
        assert_ne!(study.rom, crate::composer::image_bytes(&repo).unwrap());
        assert!(glint(179, 114) && glint(186, 114));
        assert!(!glint(178, 114) && !glint(179, 115));
        assert!(!glint(180, 143) && !glint(180, 152));
    }
}
