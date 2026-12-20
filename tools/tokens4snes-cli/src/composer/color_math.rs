//! Colour math experiment on the finished Scene Composer frame (#263).
//!
//! `color-math-check --core <libretro.so>` builds the stock cartridge and
//! four variants: a fixed-colour glow on the far layer and backdrop, the same
//! glow on the far layer alone, a mist that averages the near layer with the
//! far layer on the subscreen, and a banded glow whose colour window keeps the
//! signature and the panel out of the blend. The first three differ only in
//! PPU registers written once in vertical blank. The banded glow also runs
//! one HDMA channel. For each caption it requires:
//!
//! - the stock frame to equal the Rust reference render, pixel for pixel in
//!   five bits per channel;
//! - each variant frame to equal the colour math model applied to that
//!   reference, so every changed pixel is explained and text and sprites are
//!   untouched (the halving variant may be one green step off on a core
//!   that keeps six bits of green);
//! - the step log, composer state, map and OAM shadows, the PPU read-back
//!   (maps, CGRAM, OAM) and the field count to be identical across the
//!   builds without HDMA. The banded glow must take the same steps, and its
//!   extra fields are reported.
//!
//! A separate controller replay cycles the finishes after composition.
//! Nothing here measures whether the result looks better. That needs people.

mod finishes;

pub(super) fn finish_image(repo: &Path) -> Result<super::Image, String> {
    let image = image_with(repo, &["COLOR_MATH_STUDY"])?;
    finishes::guard(&image)?;
    Ok(image)
}

use super::reference::{self, Composer, CAPTIONS};
use super::{image_with, layers, ppu, replay, Layer, LayerPx, W_LOG, W_READ, W_STATE};
use crate::{emu, flag_path};
use std::fmt::Write as _;
use std::path::Path;

/// Fixed colours, five bits per channel. `examples/scene_composer/composer.s`
/// holds the same values as CM_GLOW_* and CM_MIST_*.
pub(crate) const GLOW: [u16; 3] = [5, 3, 0];
pub(crate) const MIST: [u16; 3] = [2, 3, 4];

/// The banded glow keeps colour math off the signature box and off every row
/// from the panel down. `composer.s` holds the same values as CM_BAND_*.
pub(crate) const BAND_TOP: usize = 143;
pub(crate) const BAND_ROWS: usize = 9;
pub(crate) const BAND_LEFT: usize = 207;
pub(crate) const BAND_RIGHT: usize = 237;

/// True where the banded glow's colour window switches the math off.
pub(crate) fn in_band_window(x: usize, y: usize) -> bool {
    y >= BAND_TOP + BAND_ROWS || (y >= BAND_TOP && (BAND_LEFT..=BAND_RIGHT).contains(&x))
}

/// WRAM that must not change between builds: the step log, the OAM and map
/// shadows, the PPU read-back (BG1, BG2 and BG3 maps, CGRAM, OAM) and the
/// composer state.
const PARITY_REGIONS: [(&str, usize, usize); 6] = [
    ("step log", W_LOG, 16 * 64),
    ("OAM shadow", 0x0a00, 544),
    ("BG1 shadow", 0x1000, 1280),
    ("BG2 shadow", 0x1800, 1280),
    ("PPU read-back", W_READ, 0x1a00 + 544),
    ("state", W_STATE, reference::STATE_BYTES),
];

/// Keep the original coast cases and cover pond and interior in both CI jobs.
const DEFAULT_CAPTIONS: [usize; 5] = [0, 2, 3, 4, 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    Stock,
    /// Fixed colour added to the far layer and the backdrop.
    Glow,
    /// Fixed colour added to the far layer only.
    FarGlow,
    /// Near layer averaged with the far layer on the subscreen.
    Mist,
    /// The glow, with a colour window that leaves the signature box and the
    /// panel out of the blend.
    BandGlow,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Glow => "glow",
            Self::FarGlow => "far-glow",
            Self::Mist => "mist",
            Self::BandGlow => "banded-glow",
        }
    }

    fn defines(self) -> &'static [&'static str] {
        match self {
            Self::Stock => &[],
            Self::Glow => &["COLOR_MATH_GLOW"],
            Self::FarGlow => &["COLOR_MATH_GLOW", "COLOR_MATH_FAR_ONLY"],
            Self::Mist => &["COLOR_MATH_MIST"],
            Self::BandGlow => &["COLOR_MATH_GLOW", "COLOR_MATH_BAND"],
        }
    }
}

fn split(c: u16) -> [u16; 3] {
    [c & 31, c >> 5 & 31, c >> 10 & 31]
}

/// The S-PPU colour math result for one pixel, five bits per channel.
pub(crate) fn blend(px: LayerPx, variant: Variant) -> [u16; 3] {
    let main = split(px.color);
    match (variant, px.layer) {
        (Variant::Glow | Variant::BandGlow, Layer::Backdrop | Layer::Far) | (Variant::FarGlow, Layer::Far) => {
            [0, 1, 2].map(|i| (main[i] + GLOW[i]).min(31))
        }
        (Variant::Mist, Layer::Near) => match px.far {
            // The subscreen pixel is averaged with the main pixel.
            Some(far) => {
                let sub = split(far);
                [0, 1, 2].map(|i| (main[i] + sub[i]) >> 1)
            }
            // A transparent subscreen supplies the fixed colour and the
            // half is not applied.
            None => [0, 1, 2].map(|i| (main[i] + MIST[i]).min(31)),
        },
        _ => main,
    }
}

/// The colour math result at a screen position. Only the banded glow depends
/// on where the pixel is.
pub(crate) fn blend_at(px: LayerPx, variant: Variant, x: usize, y: usize) -> [u16; 3] {
    if variant == Variant::BandGlow && in_band_window(x, y) {
        return split(px.color);
    }
    blend(px, variant)
}

/// Reduce an emulator frame to 256 x 224 pixels of five bits per channel.
/// Cores differ in how they widen five bits to eight, and some pad rows.
fn five_bit(
    frame: &emu::EmuFrame,
    want: &[[u16; 3]],
    crop: &mut Option<usize>,
) -> Result<Vec<[u16; 3]>, String> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (sx, sy) = (w / 256, if h >= 448 { 2 } else { 1 });
    if sx == 0 || w % 256 != 0 || frame.rgb.len() != w * h {
        return Err(format!("unexpected frame size {w}x{h}"));
    }
    let rows = h / sy;
    if rows < 224 {
        return Err(format!("frame has {rows} rows, expected at least 224"));
    }
    let at = |x: usize, y: usize| frame.rgb[y * sy * w + x * sx].map(|v| u16::from(v >> 3));
    // Locate padding on the first picture only. Ink can darken the very
    // first row of an interior, so deriving the offset again would lose it.
    let offset = *crop.get_or_insert_with(|| {
        (0..=rows - 224)
            .find(|&o| (0..256).all(|x| at(x, o) == want[x]) && (0..256).all(|x| at(x, o + 223) == want[223 * 256 + x]))
            .unwrap_or(0)
    });
    if offset > rows - 224 {
        return Err("frame no longer contains the original picture area".into());
    }
    Ok((0..224).flat_map(|y| (0..256).map(move |x| (x, y))).map(|(x, y)| at(x, y + offset)).collect())
}

fn luminance(c: [u16; 3]) -> f64 {
    let lin = |v: u16| {
        let s = f64::from(v) / 31.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// Lowest WCAG contrast ratio between a text pixel and a non-text pixel
/// beside it. `None` when the frame has no text.
pub(crate) fn min_text_contrast(px: &[LayerPx], frame: &[[u16; 3]]) -> Option<f64> {
    let mut low: Option<f64> = None;
    for y in 0..224usize {
        for x in 0..256usize {
            if px[y * 256 + x].layer != Layer::Text {
                continue;
            }
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx >= 256 || ny >= 224 || px[ny * 256 + nx].layer == Layer::Text {
                    continue;
                }
                let (a, b) = (luminance(frame[y * 256 + x]), luminance(frame[ny * 256 + nx]));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                low = Some(low.map_or(ratio, |v: f64| v.min(ratio)));
            }
        }
    }
    low
}

fn widen(frame: &[[u16; 3]]) -> emu::RgbImage {
    let rgb = frame.iter().map(|c| c.map(|v| (v * 255 / 31) as u8)).collect();
    emu::RgbImage { width: 256, height: 224, rgb }
}

/// `color-math-check --core <libretro.so> [--all] [--frames <dir>]`.
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("color-math-check needs --core")?;
    let captions: Vec<usize> = if args.iter().any(|a| a == "--all") {
        (0..CAPTIONS.len()).collect()
    } else {
        DEFAULT_CAPTIONS.to_vec()
    };
    let variants = [Variant::Stock, Variant::Glow, Variant::FarGlow, Variant::Mist, Variant::BandGlow];
    let images = variants.iter().map(|v| image_with(repo, v.defines())).collect::<Result<Vec<_>, _>>()?;
    for i in 0..images.len() {
        for j in 0..i {
            if images[i].rom == images[j].rom {
                return Err(format!("{} and {} assembled to the same cartridge", variants[i].name(), variants[j].name()));
            }
        }
    }
    let mut report = String::new();
    let interactive = finish_image(repo)?;
    let mut study = finishes::Results::default();
    let mut changed_px = [0usize; 5];
    let mut lows = [f64::MAX; 5];
    let mut lowered = [0usize; 5];
    let mut green_lsb = 0usize;
    let (mut band_fields, mut stock_fields) = (0i64, 0i64);
    for &caption in &captions {
        let plan = reference::parse(CAPTIONS[caption]);
        let mut r = Composer::new(&images[0].kits[plan.kit], caption);
        r.run();
        let stock = replay(&core, &images[0].rom, caption)?;
        super::compare("state", &stock.wram[W_STATE..W_STATE + reference::STATE_BYTES], &r.s.bytes())
            .map_err(|e| format!("{}: {e}", CAPTIONS[caption]))?;
        let p = ppu(&r, caption, stock.frames);
        let px = layers(r.k, &p, usize::from(r.plan.time));
        let stock_frame: Vec<[u16; 3]> = px.iter().map(|&q| blend(q, Variant::Stock)).collect();
        let mut stock_low = 0f64;
        let mut line = format!("{:02} {:34}", caption + 1, CAPTIONS[caption]);
        for (i, &variant) in variants.iter().enumerate() {
            let run = if i == 0 { None } else { Some(replay(&core, &images[i].rom, caption)?) };
            let run = run.as_ref().unwrap_or(&stock);
            if i > 0 {
                // Whole-WRAM equality cannot hold: the added code moves ROM
                // addresses that the cartridge keeps in pointers and on the
                // stack. Compare everything the cartridge computed or read
                // back from the PPU instead.
                // The banded glow runs a second HDMA channel while the scene
                // is composed. That takes processor time on every scanline,
                // so its field stamps, and the elapsed time the panel prints,
                // may differ. Its steps must still be the same steps, and the
                // extra fields are reported.
                let timed = variant == Variant::BandGlow;
                for (name, at, len) in PARITY_REGIONS {
                    if timed && matches!(name, "step log" | "PPU read-back") {
                        continue;
                    }
                    super::compare(name, &run.wram[at..at + len], &stock.wram[at..at + len])
                        .map_err(|e| format!("{} {}: {e}", CAPTIONS[caption], variant.name()))?;
                }
                if timed {
                    let same = run.steps.len() == stock.steps.len()
                        && run.steps.iter().zip(&stock.steps).all(|(a, b)| a.0 == b.0);
                    if !same {
                        return Err(format!("{} {}: the steps differ from the stock build", CAPTIONS[caption], variant.name()));
                    }
                    band_fields += i64::from(run.frames) - i64::from(stock.frames);
                    stock_fields += i64::from(stock.frames);
                } else if run.frames != stock.frames || run.steps.len() != stock.steps.len() {
                    return Err(format!(
                        "{} {}: {} fields and {} steps, stock took {} and {}",
                        CAPTIONS[caption],
                        variant.name(),
                        run.frames,
                        run.steps.len(),
                        stock.frames,
                        stock.steps.len()
                    ));
                }
            }
            // The panel prints the elapsed time, so a build with its own
            // field count has its own reference frame.
            let own;
            let px = if run.frames == stock.frames {
                &px
            } else {
                own = layers(r.k, &ppu(&r, caption, run.frames), usize::from(r.plan.time));
                &own
            };
            let stock_px: Vec<[u16; 3]> = if run.frames == stock.frames {
                stock_frame.clone()
            } else {
                px.iter().map(|&q| blend(q, Variant::Stock)).collect()
            };
            let want: Vec<[u16; 3]> =
                px.iter().enumerate().map(|(k, &q)| blend_at(q, variant, k % 256, k / 256)).collect();
            let frame = run.raw.as_ref().ok_or("the core returned no frame")?;
            let got = five_bit(frame, &want, &mut None)?;
            // Only the halving variant may deviate, only in green and only
            // by one step. A core that keeps six bits of green rounds the
            // average differently in its low bit. Anything else fails.
            let mut off = 0usize;
            for k in 0..want.len() {
                if got[k] == want[k] {
                    continue;
                }
                let green_step = variant == Variant::Mist
                    && px[k].layer == Layer::Near
                    && got[k][0] == want[k][0]
                    && got[k][2] == want[k][2]
                    && got[k][1].abs_diff(want[k][1]) == 1;
                if !green_step {
                    return Err(format!(
                        "{} {}: pixel x={} y={} ({:?} layer) differs from the model: cartridge {:?}, model {:?}",
                        CAPTIONS[caption],
                        variant.name(),
                        k % 256,
                        k / 256,
                        px[k].layer,
                        got[k],
                        want[k]
                    ));
                }
                off += 1;
            }
            green_lsb += off;
            let low = min_text_contrast(px, &got).ok_or("the frame has no text to measure")?;
            lows[i] = lows[i].min(low);
            if i == 0 {
                stock_low = low;
            } else if low + 1e-9 < stock_low {
                lowered[i] += 1;
            }
            let changed = want.iter().zip(&stock_px).filter(|(a, b)| a != b).count();
            changed_px[i] += changed;
            if i == 0 {
                let _ = write!(line, " {} fields, text contrast stock {low:.2}", stock.frames);
            } else {
                let _ = write!(line, " | {} {changed} px, contrast {low:.2}", variant.name());
            }
            if let Some(dir) = flag_path(args, "--frames") {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join(format!("caption-{:02}-{}.png", caption + 1, variant.name()));
                std::fs::write(&path, emu::encode_png(&widen(&got))?).map_err(|e| e.to_string())?;
            }
        }
        study.check(&core, &interactive, caption, &stock, &px, flag_path(args, "--frames").as_deref())
            .map_err(|e| format!("{} finishes: {e}", CAPTIONS[caption]))?;
        let _ = writeln!(report, "{line}");
    }
    // Readability is reported, not gated: for each variant, the number of
    // captions whose worst text edge has less contrast than the stock frame.
    let n = captions.len();
    let _ = write!(
        report,
        "color-math-check OK ({n} captions x 5 builds: the stock frame equals the reference render and each variant equals the colour math model on all 57344 pixels, except {green_lsb} near-layer pixels of the mist frame that are one green step off; step log, state, read-back maps, CGRAM, OAM and field counts identical across the builds without HDMA | worst text edge contrast: stock {:.2}; glow {:.2}, lower than stock on {}/{n} captions, {} px changed; far-glow {:.2}, lower on {}/{n}, {} px changed; mist {:.2}, lower on {}/{n}, {} px changed; banded glow {:.2}, lower on {}/{n}, {} px changed | 5 register writes for the glows and 6 for mist, once in vertical blank, no HDMA added; the banded glow writes 11 registers and adds HDMA channel 6 with a 13-byte table, and its runs took {band_fields} more fields than the stock build's {stock_fields} in total (same steps; not a hardware time); additive only, so no dark floor applies; parity tier: emulator frame, not hardware; no preference result)",
        lows[0],
        lows[1],
        lowered[1],
        changed_px[1],
        lows[2],
        lowered[2],
        changed_px[2],
        lows[3],
        lowered[3],
        changed_px[3],
        lows[4],
        lowered[4],
        changed_px[4]
    );
    write!(report, "\n{}", study.summary(&interactive)).unwrap();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(color: u16, layer: Layer, far: Option<u16>) -> LayerPx {
        LayerPx { color, layer, far }
    }

    fn pack(c: [u16; 3]) -> u16 {
        c[0] | c[1] << 5 | c[2] << 10
    }

    #[test]
    fn glow_adds_to_far_and_backdrop_only_and_clamps() {
        let c = pack([10, 30, 31]);
        assert_eq!(blend(px(c, Layer::Backdrop, None), Variant::Glow), [15, 31, 31]);
        assert_eq!(blend(px(c, Layer::Far, Some(c)), Variant::Glow), [15, 31, 31]);
        for layer in [Layer::Near, Layer::Sprite, Layer::Text] {
            assert_eq!(blend(px(c, layer, None), Variant::Glow), [10, 30, 31]);
        }
        assert_eq!(blend(px(c, Layer::Far, Some(c)), Variant::FarGlow), [15, 31, 31]);
        assert_eq!(blend(px(c, Layer::Backdrop, None), Variant::FarGlow), [10, 30, 31]);
    }

    #[test]
    fn mist_halves_with_the_far_layer_and_adds_the_fixed_colour_elsewhere() {
        let near = pack([20, 10, 1]);
        let far = pack([4, 5, 31]);
        assert_eq!(blend(px(near, Layer::Near, Some(far)), Variant::Mist), [12, 7, 16]);
        assert_eq!(blend(px(near, Layer::Near, None), Variant::Mist), [22, 13, 5]);
        for layer in [Layer::Backdrop, Layer::Far, Layer::Sprite, Layer::Text] {
            assert_eq!(blend(px(near, layer, Some(far)), Variant::Mist), [20, 10, 1]);
        }
    }

    #[test]
    fn banded_glow_skips_the_signature_box_and_the_panel() {
        let c = pack([10, 30, 31]);
        let far = px(c, Layer::Far, Some(c));
        assert_eq!(blend_at(far, Variant::BandGlow, 0, 0), [15, 31, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, BAND_LEFT - 1, BAND_TOP), [15, 31, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, BAND_LEFT, BAND_TOP - 1), [15, 31, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, BAND_LEFT, BAND_TOP), [10, 30, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, BAND_RIGHT, BAND_TOP + BAND_ROWS - 1), [10, 30, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, BAND_RIGHT + 1, BAND_TOP + BAND_ROWS - 1), [15, 31, 31]);
        assert_eq!(blend_at(far, Variant::BandGlow, 0, BAND_TOP + BAND_ROWS), [10, 30, 31]);
        // The plain glow ignores position.
        assert_eq!(blend_at(far, Variant::Glow, BAND_LEFT, BAND_TOP), [15, 31, 31]);
    }

    #[test]
    fn stock_is_the_identity() {
        let c = pack([3, 17, 29]);
        for layer in [Layer::Backdrop, Layer::Far, Layer::Near, Layer::Sprite, Layer::Text] {
            assert_eq!(blend(px(c, layer, Some(c)), Variant::Stock), [3, 17, 29]);
        }
    }

    #[test]
    fn contrast_reads_only_text_edges() {
        let mut layer = vec![px(0, Layer::Near, None); 256 * 224];
        let mut frame = vec![[0u16; 3]; 256 * 224];
        assert!(min_text_contrast(&layer, &frame).is_none());
        layer[256 + 1].layer = Layer::Text;
        frame[256 + 1] = [31, 31, 31];
        let ratio = min_text_contrast(&layer, &frame).unwrap();
        assert!((ratio - 21.0).abs() < 1e-9, "white on black is 21:1, got {ratio}");
    }

    #[test]
    fn fixed_colours_match_the_cartridge_source() {
        let src = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scene_composer/composer.s"),
        )
        .unwrap();
        for (name, value) in [
            ("CM_GLOW_R", GLOW[0]),
            ("CM_GLOW_G", GLOW[1]),
            ("CM_GLOW_B", GLOW[2]),
            ("CM_MIST_R", MIST[0]),
            ("CM_MIST_G", MIST[1]),
            ("CM_MIST_B", MIST[2]),
            ("CM_BAND_TOP", BAND_TOP as u16),
            ("CM_BAND_ROWS", BAND_ROWS as u16),
            ("CM_BAND_LEFT", BAND_LEFT as u16),
            ("CM_BAND_RIGHT", BAND_RIGHT as u16),
        ] {
            assert!(src.lines().any(|l| l.trim() == format!("{name} = {value}")), "{name} differs from composer.s");
        }
        // The table splits BAND_TOP at the 127-line limit of one HDMA entry.
        let show = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scene_composer/compose_show.inc"),
        )
        .unwrap();
        let rest = format!(".byte {}, 1, 0", BAND_TOP - 127);
        assert!(show.lines().any(|l| l.trim() == rest), "the band table does not start {BAND_TOP} lines down");
    }

}
