//! Stock orbital chart, three-wave warm-up and competing-convoy shift (#5).
use crate::{emu, flag_path, rombuild, scene_tiles, sfc};
use std::path::Path;

#[path = "comet_director.rs"]
pub(crate) mod director;

const MARKER: &[u8] = b"TOKENS4SNES-DISPATCH\0";
const COLORS: [u16; 16] = [
    0x1442, 0x2083, 0x2d05, 0x3926, 0x4168, 0x4deb, 0x5a91, 0x6337, 0x737c, 0x152b, 0x1df2, 0x2aba,
    0x3f3e, 0x2593, 0x2948, 0x1084,
];
const A: u16 = 1 << 8;
const DOWN: u16 = 1 << 5;
const UP: u16 = 1 << 4;
const Y: u16 = 1 << 1;
const SELECT: u16 = 1 << 2;
const R_BTN: u16 = 1 << 11;

fn label(chart: &mut [u8], row: usize, col: usize, text: &str) {
    for (x, ch) in text.bytes().enumerate() {
        chart[row * 32 + col + x] = if ch.is_ascii_uppercase() {
            ch - b'A' + 1
        } else {
            0
        };
    }
}

fn atlas() -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut tiles = vec![[0u8; 64]; 44];
    for (id, glyph) in scene_tiles::lettering().iter().enumerate() {
        for y in 0..8 {
            for x in 0..8 {
                if glyph[2 * y] & (128 >> x) != 0 {
                    tiles[id][y * 8 + x] = 8;
                }
            }
        }
    }
    // Gate brackets, four-pixel hot nucleus, tapered dust tail, station lamps.
    let symbols: &[(usize, [&str; 8])] = &[
        (
            28,
            [
                "........", "........", "........", "........", "..3...3.", "........", "........",
                "........",
            ],
        ),
        (
            29,
            [
                ".66666..", ".6......", ".6......", ".6......", ".6666666", ".6......", ".6......",
                ".66666..",
            ],
        ),
        (
            30,
            [
                "........", "........", "........", "........", "..A...A.", "........", "........",
                "........",
            ],
        ),
        (
            31,
            [
                "........", ".2......", ".22.....", ".222....", ".2222...", ".222....", ".22.....",
                ".2......",
            ],
        ),
        (
            32,
            [
                "........", ".B......", ".CB.....", ".CCB....", ".CCCB...", ".CCB....", ".CB.....",
                ".B......",
            ],
        ),
        (
            33,
            [
                "........", "........", "....445.", ".2456885", "..356885", "....455.", "........",
                "........",
            ],
        ),
        (
            34,
            [
                "........", "......B.", "....ACCB", ".9ABCCCB", "..AABCCB", ".....BB.", "........",
                "........",
            ],
        ),
        (
            36,
            [
                "........", "..444...", ".4...4..", ".4...4..", ".4...4..", "..444...", "........",
                "........",
            ],
        ),
        (
            37,
            [
                "........", "..CCC...", ".CBABC..", ".CBBBC..", ".CABAC..", "..CCC...", "........",
                "........",
            ],
        ),
        // Tile 42: sound-off amber ready diamond beside the lit lane beacon.
        (
            42,
            [
                "........", "...B....", "..BCB...", ".BCCCB..", "..BCB...", "...B....", "........",
                "........",
            ],
        ),
        // Tile 43: pre-wave forecast chevron showing incoming convoy lanes.
        (
            43,
            [
                "........", ".6..6...", "..6..6..", "...7..7.", "..6..6..", ".6..6...", "........",
                "........",
            ],
        ),
    ];
    for (id, rows) in symbols {
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                tiles[*id][y * 8 + x] = ch.to_digit(16).unwrap_or(0) as u8;
            }
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            tiles[35][y * 8 + x] = tiles[29][y * 8 + 7 - x];
        }
    }
    // Four sparse star tiles keep moving traffic legible.
    for (index, x, y) in [(38, 3, 2), (39, 6, 5), (40, 1, 4), (41, 5, 1)] {
        tiles[index][8 * y + x] = if index == 38 { 5 } else { 3 };
        if index == 38 {
            tiles[index][8 * y + x - 1] = 2;
            tiles[index][8 * y + x + 1] = 2;
        }
    }
    let mut chart = vec![0u8; 32 * 28];
    for row in 6..22 {
        for col in 0..32 {
            let h = (row * 83 + col * 31 + row * col * 3) % 47;
            if h < 4 {
                chart[row * 32 + col] = 38 + h as u8;
            }
        }
    }
    // A rust-and-gold banded moon behind the flight paths, with an inclined
    // ring. Draw its far half first and its near half across the lower limb.
    for ty in 6..13i32 {
        for tx in 17..30i32 {
            let mut tile = [0u8; 64];
            for y in 0..8 {
                for x in 0..8 {
                    let dx = tx * 8 + x - 187;
                    let dy = ty * 8 + y - 73;
                    let r = dx * dx + dy * dy;
                    let ring_y = dy * 4 + dx;
                    let ring = dx * dx * 16 + ring_y * ring_y * 4;
                    let in_ring = (12500..=21000).contains(&ring);
                    let mut color = 0;
                    if r <= 22 * 22 {
                        let band = (dy + dx / 7 + dx * dx / 180 + 32).rem_euclid(13);
                        let base = if dx + dy / 2 > 9 { 9 } else { 10 };
                        color = if band < 3 { base + 1 } else { base };
                        if dx > 16 {
                            color = 13;
                        }
                    }
                    if in_ring && (r > 22 * 22 || ring_y > 0) {
                        color = if ring < 15500 { 5 } else { 7 };
                    }
                    tile[(y * 8 + x) as usize] = color;
                }
            }
            if tile.iter().all(|&p| p == 0) {
                continue;
            }
            let id = tiles.iter().position(|t| t == &tile).unwrap_or_else(|| {
                tiles.push(tile);
                tiles.len() - 1
            });
            chart[(ty * 32 + tx) as usize] = id as u8;
        }
    }
    // Twin peaks and the roofs of the listening post along the southern limb.
    // The distant range repeats every four cells to leave room in the atlas.
    for tx in 0..32 {
        let mut tile = [0u8; 64];
        for y in 0..8 {
            for x in 0..8 {
                let px: usize = tx * 8 + x;
                let ridge = 3 + (px % 32).abs_diff(16) / 4;
                let near = 5 + (px % 16).abs_diff(8) / 4;
                if y >= ridge {
                    tile[y * 8 + x] = 4;
                }
                if y >= near {
                    tile[y * 8 + x] = 2;
                }
                if (18..33).contains(&px) && y >= 3 {
                    tile[y * 8 + x] = 3;
                }
                if (19..32).contains(&px) && y == 2 {
                    tile[y * 8 + x] = 6;
                }
                if (20..31).contains(&px) && y == 4 && px.is_multiple_of(3) {
                    tile[y * 8 + x] = 11;
                }
                if px == 26 && y < 3 {
                    tile[y * 8 + x] = 7;
                }
                if px == 226 && y > 0 {
                    tile[y * 8 + x] = 5;
                }
                if px == 226 && y == 0 {
                    tile[y * 8 + x] = 12;
                }
            }
        }
        let id = tiles.iter().position(|t| t == &tile).unwrap_or_else(|| {
            tiles.push(tile);
            tiles.len() - 1
        });
        chart[21 * 32 + tx] = id as u8;
    }
    if tiles.len() > 128 {
        return Err(format!("comet atlas uses {} tiles", tiles.len()));
    }
    label(&mut chart, 2, 2, "SUPER COMET DISPATCH");
    label(&mut chart, 4, 2, "NIGHT WATCH");
    label(&mut chart, 4, 17, "SAVES");
    label(&mut chart, 9, 3, "NORTH");
    label(&mut chart, 13, 3, "MIDWAY");
    label(&mut chart, 17, 3, "SOUTH");
    label(&mut chart, 25, 2, "UP DOWN STEER   A REDIRECT");
    Ok((chart, tiles.into_iter().flatten().collect()))
}

fn pack_4bpp(chunky: &[u8]) -> Vec<u8> {
    let mut planar = vec![0u8; chunky.len() / 2];
    for (tile_idx, tile) in chunky.as_chunks::<64>().0.iter().enumerate() {
        let base = tile_idx * 32;
        for y in 0..8 {
            for x in 0..8 {
                let ink = tile[y * 8 + x];
                let bit = 7 - x;
                for plane in 0..4 {
                    if (ink >> plane) & 1 != 0 {
                        planar[base + (plane / 2) * 16 + y * 2 + (plane % 2)] |= 1 << bit;
                    }
                }
            }
        }
    }
    planar
}

pub(crate) fn image(repo: &Path, defines: &[&str]) -> Result<Vec<u8>, String> {
    let mut director_kind = director::DirectorKind::Rules;
    let mut asm_defines = Vec::new();
    for &opt in defines {
        if let Some(d) = opt.strip_prefix("DIRECTOR=") {
            director_kind = director::DirectorKind::from_flag(d)?;
        } else {
            asm_defines.push(opt);
        }
    }
    let mode1 = asm_defines.contains(&"COMET_MODE1=1");
    if mode1 {
        asm_defines.push("ROW_STRIDE=32");
    }
    let mut rom =
        rombuild::diagnostic(repo, "examples/comet_dispatch/dispatch.s", &asm_defines, MARKER)?;
    let at = rom
        .windows(MARKER.len())
        .position(|w| w == MARKER)
        .ok_or("missing dispatch atlas")?
        + MARKER.len();
    for (i, c) in COLORS.iter().enumerate() {
        rom[at + i * 2..at + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
    }
    let (chart, tiles) = atlas()?;
    rom[at + 32..at + 928].copy_from_slice(&chart);
    if mode1 {
        let planar = pack_4bpp(&tiles);
        rom[at + 928..at + 928 + planar.len()].copy_from_slice(&planar);
    } else {
        rom[at + 928..at + 928 + tiles.len()].copy_from_slice(&tiles);
    }
    director::install(&mut rom, director_kind)?;
    crate::sound::install(repo, &mut rom)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn busy(f: u32) -> u16 {
    match f {
        20 => A,
        21..=200 if f.is_multiple_of(2) => DOWN,
        21..=200 => UP,
        _ => 0,
    }
}

pub(crate) fn perfect(f: u32) -> u16 {
    match f {
        20 | 66 | 112 | 158 => A,
        72 | 118 => DOWN,
        _ => 0,
    }
}

pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let model_on = args.iter().any(|s| s == "--model-on");
    let fixture = args.iter().any(|s| s == "--fixture-model");
    if fixture && (!bench || model_on) {
        return Err("use --fixture-model only in an independent Comet bench run".into());
    }
    if bench && (model_on || fixture) {
        return crate::projection::comet_live::check(repo, args, fixture);
    }
    let director_opt = crate::flag_value(args, "--director").map(|d| format!("DIRECTOR={d}"));
    let mut opts = Vec::new();
    if let Some(ref d) = director_opt {
        director::DirectorKind::from_flag(d.strip_prefix("DIRECTOR=").unwrap())?;
        opts.push(d.as_str());
    }
    if args.iter().any(|s| s == "--mode1") {
        opts.push("COMET_MODE1=1");
    }
    let rom = if model_on {
        crate::projection::comet_live::build(repo, args)?
    } else {
        image(repo, &opts)?
    };
    let hash = sfc::sha256_hex(&rom);
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| {
            repo.join(if model_on {
                "build/comet-dispatch-live.sfc"
            } else {
                "build/comet-dispatch.sfc"
            })
        });
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!(
            "{}: three-wave stock orbital dispatch {hash}",
            out.display()
        ));
    }
    let core = flag_path(args, "--core").ok_or("comet requires --core")?;
    let mut report = String::new();
    let mut first_scan = 0;
    let mut approach_frame = None;
    for (name, frames, buttons, expect) in [
        (
            "survey",
            16,
            (|f| if f >= 12 { Y } else { 0 }) as fn(u32) -> u16,
            [0, 0, 0, 0, 0],
        ),
        ("approach", 64, perfect, [1, 0, 0, 0, 0]),
        (
            "early",
            36,
            (|f| if f == 20 || f == 30 { A } else { 0 }),
            [1, 0, 0, 0, 0],
        ),
        (
            "wrong",
            67,
            (|f| match f {
                20 | 64 => A,
                26 => DOWN,
                _ => 0,
            }),
            [1, 0, 1, 0, 0],
        ),
        ("busy", 201, busy, [1, 2, 1, 0, 0]),
        ("perfect", 168, perfect, [2, 3, 2, 3, 7]),
        (
            "misses",
            231,
            (|f| if f == 20 { A } else { 0 }),
            [2, 3, 0, 0, 0],
        ),
        (
            "retry",
            235,
            (|f| if f == 20 || f == 230 { A } else { 0 }),
            [1, 0, 0, 0, 0],
        ),
        (
            "recovery",
            214,
            (|f| match f {
                20 | 66 | 190 => A,
                80 | 150 => DOWN,
                82 => UP,
                85 => DOWN,
                _ => 0,
            }),
            [2, 3, 2, 2, 5],
        ),
    ] {
        let run = emu::drive_pad(&core, &rom, None, frames, buttons)?;
        let w = run.wram_prefix(0x62)?;
        let state = [w[0x40], w[0x42], w[0x44], w[0x4a], w[0x58]];
        if state != expect {
            return Err(format!(
                "{name} frame {frames}: state {state:?}, expected {expect:?}, trace {:02x?}",
                &w[0x40..0x62]
            ));
        }
        let word = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
        if name == "survey" {
            first_scan = word(0x5a);
            if word(0x5c) != 0x4000 {
                return Err("survey magnifier failed to engage".into());
            }
        } else if word(0x5a).checked_sub(first_scan).map(u32::from) != Some(frames - 16) {
            return Err(format!("{name} missed a pad scan at {}", word(0x5a)));
        }
        if name == "busy" && (word(0x50) != 180 || word(0x4e) != 180) {
            return Err(format!(
                "busy: {} edges on {} flight frames",
                word(0x50),
                word(0x4e)
            ));
        }
        if name == "perfect" && (word(0x4e) != 138 || word(0x50) != 5) {
            return Err(format!("perfect input: {},{}", word(0x4e), word(0x50)));
        }
        if name == "retry" && word(0x4c) != 2 {
            return Err("new shift count differs".into());
        }
        let screen = emu::crop_black(run.frame.as_ref().ok_or("missing dispatch frame")?);
        // The survey magnifier leaves the heading, status and legend rows at
        // full size, so the title reads the same with Y held.
        scene_tiles::verify_caption(&screen, 2, "SUPER COMET DISPATCH")?;
        let legend = match name {
            "survey" => "UP DOWN STEER   A REDIRECT",
            "perfect" | "misses" | "recovery" => "A RETRY   HOLD Y TO SURVEY",
            _ => "UP DOWN STEER   A REDIRECT",
        };
        scene_tiles::verify_caption(&screen, 25, legend)?;
        let status = match name {
            "early" => "TOO SOON   WAIT FOR AMBER",
            "wrong" => "WRONG LANE   FOLLOW THE TAIL",
            "perfect" => "ALL SAFE   A TO FLY AGAIN",
            "misses" => "NONE SAVED   A TO RETRY",
            "retry" | "approach" => "ARM THE LIT LANE AT THE GATE",
            "recovery" => "TWO SAVED   A TO RETRY",
            "survey" => "A LAUNCH   HOLD Y TO SURVEY",
            _ => "",
        };
        if !status.is_empty() {
            scene_tiles::verify_caption(&screen, 23, status)?;
        }
        if name == "approach" || name == "survey" {
            let native: Vec<_> = screen.rgb.iter().flatten().map(|c| c >> 3).collect();
            let digest = sfc::sha256_hex(&native);
            let expected = if name == "approach" {
                "86d7fb8cb3247f40a268208f132d38e44f5e249f3f98469c4b67abc4fa93e222"
            } else {
                "e224e9394f9a7054f098618656cfaded32c390400ee59b9f0648652e9ffa2c44"
            };
            if expected != digest {
                return Err(format!(
                    "{name} frame {frames}: native RGB5 image {digest}, expected {expected}"
                ));
            }
            if name == "approach" {
                approach_frame = Some(screen);
            }
        }
        report.push_str(&format!(" {name}@{frames}={state:?};"));
    }
    let (_, audio) = emu::drive_audio(&core, &rom, 186, perfect)?;
    let sound = crate::sound::verify_windows(
        &audio,
        &[
            (40, 50, 0),
            (68, 71, 750),
            (78, 83, 0),
            (114, 117, 750),
            (160, 163, 500),
            (167, 172, 750),
            (178, 184, 0),
        ],
    )?;
    let convoy_note = verify_convoy_and_directors(repo, &core, &rom)?;
    let m7_note = verify_mode7_guard_and_mode1(repo, &core)?;
    if let Some(out) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&approach_frame.ok_or("missing approach capture")?, &out)?;
    }
    Ok(format!(
        "Stock authored dispatch {hash}.{report} {convoy_note} {m7_note} Stereo checks {sound}"
    ))
}

fn hv_clocks(wram: &[u8], start_off: usize, end_off: usize) -> Result<u64, String> {
    let parse = |off: usize| -> (u64, u64) {
        let h = u64::from(u16::from_le_bytes([wram[off], wram[off + 1]]) & 0x1ff);
        let v = u64::from(u16::from_le_bytes([wram[off + 2], wram[off + 3]]) & 0x1ff);
        (h, v)
    };
    let (h0, v0) = parse(start_off);
    let (h1, v1) = parse(end_off);
    let lines = if v1 >= v0 { v1 - v0 } else { v1 + 262 - v0 };
    if lines > 20 {
        return Err(format!("unexpected H/V span ({h0},{v0}) -> ({h1},{v1})"));
    }
    let dots = lines * 341 + h1 - h0;
    Ok(dots * 4)
}

fn verify_label(screen: &emu::RgbImage, row: usize, col: usize, text: &str) -> Result<(), String> {
    let glyphs = scene_tiles::lettering();
    for (ci, ch) in text.bytes().enumerate() {
        let g = if ch.is_ascii_uppercase() {
            glyphs[usize::from(ch - b'A' + 1)]
        } else {
            glyphs[0]
        };
        for y in 0..8 {
            for x in 0..8 {
                let ink = g[2 * y] & (128 >> x) != 0;
                let px = screen.rgb[(row * 8 + y) * 256 + (col + ci) * 8 + x];
                let lit = px[0] > 180 && px[1] > 180 && px[2] > 150;
                if ink != lit {
                    return Err(format!(
                        "label {text:?} at row {row} col {} differs at ({x},{y}): {px:?}",
                        col + ci
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Verify competing-convoy shift: advance forecast, safe single vs risky double,
/// visible next-orbit drift, recovery, immediate same-pattern retry (R), and
/// matched comparison of fixed, rules and learned between-wave directors.
fn verify_convoy_and_directors(
    repo: &Path,
    core: &Path,
    rules_rom: &[u8],
) -> Result<String, String> {
    // Pattern 0 (wave 0): A on lane 0 (col 4, spd 3 -> gate opens at active f=30, leaves 54),
    // B on lane 1 (col 0, spd 3 -> gate opens at active f=42, leaves 66).
    // With SELECT at f=12, A launch at f=20, 18-frame forecast ends at active f=18 (abs f=38).
    // Active flight begins on abs f=39:
    //  - A enters gate at active f=18+30=48 (abs f=68), leaves at abs f=92.
    //  - B enters gate at active f=18+42=60 (abs f=80), leaves at abs f=104.
    // Double save route: catch A at abs f=72, move DOWN at f=76, catch B at abs f=84.
    let double_wave0 = |f: u32| match f {
        12 => SELECT,
        20 => A,
        72 => A,
        76 => DOWN,
        84 => A,
        _ => 0,
    };
    emu::drive_pad_checkpoints(
        core,
        rules_rom,
        double_wave0,
        &[24, 74, 88],
        0x98,
        |view| {
            let p = emu::crop_black(view.frame.as_ref().ok_or("missing convoy frame")?);
            let w = view.wram_prefix(0x98)?;
            match view.frames {
                24 => {
                    verify_label(&p, 4, 2, "CONVOY SHIFT")?;
                    scene_tiles::verify_caption(&p, 23, "FORECAST  BOTH LANES ARMED")?;
                    if w[0x6e] != 1 || w[0x72] != 0 || w[0x78] != 0 || w[0x7e] != 1 {
                        return Err(format!("wave 0 forecast state wrong: {:02x?}", &w[0x6e..0x88]));
                    }
                }
                74 => {
                    scene_tiles::verify_caption(&p, 23, "FIRST SAFE  RACE SECOND")?;
                    if w[0x4a] != 1 || w[0x7c] != 2 || w[0x86] != 1 {
                        return Err(format!("first rescue state wrong: {:02x?}", &w[0x70..0x88]));
                    }
                }
                88 => {
                    scene_tiles::verify_caption(&p, 23, "DOUBLE SAVE  CLEAN ORBIT")?;
                    // Wave 1 frozen by Rules director after double save (outcome 0 -> pattern 1).
                    if w[0x42] != 1 || w[0x4a] != 2 || w[0x74] != 0 || w[0x76] != 0 || w[0x72] != 1 {
                        return Err(format!("double save wave 1 state wrong: {:02x?}", &w[0x70..0x88]));
                    }
                }
                _ => unreachable!(),
            }
            Ok(())
        },
    )?;

    // Safe single route: catch A at f=72, stay on North lane so B passes at f=105.
    // Verifies explicit consequence caption, next-orbit drift (ORBIT_DRIFT=1), and
    // director comparison on the exact same wave-0 inputs across fixed/rules/learned.
    let safe_single_wave0 = |f: u32| match f {
        12 => SELECT,
        20 => A,
        72 => A,
        _ => 0,
    };
    let fixed_rom = image(repo, &["DIRECTOR=fixed"])?;
    let learned_rom = image(repo, &["DIRECTOR=learned"])?;
    for (label, rom, expect_pat, expect_drifted_b) in [
        // Fixed selects pattern 1 (A=0, B=2) -> drifted B shifts (2+1)%3=0==A -> 1!
        ("fixed", fixed_rom.as_slice(), 1u8, 1u8),
        // Rules and Learned adapt to outcome 1 (safe single) -> pattern 2 (A=2, B=1) -> drifted B shifts (1+1)%3=2==A -> 0!
        ("rules", rules_rom, 2u8, 0u8),
        ("learned", learned_rom.as_slice(), 2u8, 0u8),
    ] {
        let run = emu::drive_pad(core, rom, None, 110, safe_single_wave0)?;
        let w = run.wram_prefix(0x98)?;
        if w[0x42] != 1
            || w[0x4a] != 1
            || w[0x60] != 1
            || w[0x74] != 1
            || w[0x76] != 1
            || w[0x72] != expect_pat
            || w[0x7e] != expect_drifted_b
        {
            return Err(format!(
                "{label} director safe-single state wrong: wave={} saves={} miss={} out={} drift={} pat={} lane_b={}",
                w[0x42], w[0x4a], w[0x60], w[0x74], w[0x76], w[0x72], w[0x7e]
            ));
        }
        let p = emu::crop_black(run.frame.as_ref().ok_or("missing safe-single frame")?);
        scene_tiles::verify_caption(&p, 23, "SAFE SINGLE  SECOND PASSED")?;
    }

    // Recovery + immediate same-pattern retry (R):
    // Wave 0: miss A, steer DOWN at f=30, catch B at f=84 -> RECOVERED  SECOND CAUGHT.
    // Let waves 1 and 2 pass to reach results screen, then press R to replay exact frozen patterns!
    let recovery_and_retry = |f: u32| match f {
        12 => SELECT,
        20 => A,
        30 => DOWN,
        84 => A,
        380 => R_BTN,
        _ => 0,
    };
    let mut saved_pats = [0u8; 3];
    emu::drive_pad_checkpoints(
        core,
        rules_rom,
        recovery_and_retry,
        &[98, 376, 386],
        0x98,
        |view| {
            let p = emu::crop_black(view.frame.as_ref().ok_or("missing recovery frame")?);
            let w = view.wram_prefix(0x98)?;
            match view.frames {
                98 => {
                    scene_tiles::verify_caption(&p, 23, "RECOVERED  SECOND CAUGHT")?;
                    if w[0x42] != 1 || w[0x4a] != 1 || w[0x74] != 2 || w[0x76] != 1 || w[0x72] != 4 {
                        return Err(format!("recovery state wrong: {:02x?}", &w[0x70..0x88]));
                    }
                }
                376 => {
                    if w[0x40] != 2 || w[0x4a] != 1 {
                        return Err(format!("convoy did not finish by f=376: {:02x?}", &w[0x40..0x90]));
                    }
                    scene_tiles::verify_caption(&p, 23, "ONE OF SIX   R SAME  A NEW")?;
                    scene_tiles::verify_caption(&p, 25, "A NEW SHIFT  R RETRY SAME")?;
                    saved_pats = [w[0x88], w[0x8a], w[0x8c]];
                }
                386 => {
                    if w[0x40] != 1
                        || w[0x4c] != 2
                        || w[0x8e] != 1
                        || w[0x72] != saved_pats[0]
                        || [w[0x88], w[0x8a], w[0x8c]] != saved_pats
                    {
                        return Err(format!("R retry-same did not preserve frozen patterns: {:02x?}", &w[0x70..0x92]));
                    }
                }
                _ => unreachable!(),
            }
            Ok(())
        },
    )?;

    Ok("Convoy shift (forecast, double save, safe single + orbit drift, recovery, R same-pattern retry, 3-director comparison) passed.".into())
}

/// Verify the Mode 7 multiplier-write guard, catch a planted Mode 7 violation,
/// and compare Mode 7 against the Mode 1 flight build on identical controller routes.
fn verify_mode7_guard_and_mode1(repo: &Path, core: &Path) -> Result<String, String> {
    const SURVEY_RGB5: &str = "e224e9394f9a7054f098618656cfaded32c390400ee59b9f0648652e9ffa2c44";
    let survey_pad = |f: u32| if f >= 12 { Y } else { 0 };

    // 1. Guarded Mode 7 probe: blocks multiply cleanly and leaves Mode 7 survey exact.
    let m7_probe = image(repo, &["COMET_M7_PROBE=1"])?;
    let guarded = emu::drive_pad(core, &m7_probe, None, 16, survey_pad)?;
    let gw = guarded.wram_prefix(0x70)?;
    if gw[0x66] != 7 || gw[0x68] != 0 || gw[0x6a] != 1 || gw[0x6c] != 0 {
        return Err(format!("Mode 7 guard failed to block multiply: {:02x?}", &gw[0x66..0x6e]));
    }
    let gpic = emu::crop_black(guarded.frame.as_ref().ok_or("missing guarded survey")?);
    let g_native: Vec<_> = gpic.rgb.iter().flatten().map(|c| c >> 3).collect();
    if sfc::sha256_hex(&g_native) != SURVEY_RGB5 {
        return Err("guarded Mode 7 probe altered the survey frame".into());
    }

    // 2. Planted unguarded multiplier write during Mode 7 MUST corrupt and be caught.
    let m7_bad = image(repo, &["COMET_M7_VIOLATION=1"])?;
    let bad = emu::drive_pad(core, &m7_bad, None, 16, survey_pad)?;
    let bpic = emu::crop_black(bad.frame.as_ref().ok_or("missing violation survey")?);
    let b_native: Vec<_> = bpic.rgb.iter().flatten().map(|c| c >> 3).collect();
    if sfc::sha256_hex(&b_native) == SURVEY_RGB5 {
        return Err("planted Mode 7 multiplier write was not caught by survey comparison".into());
    }

    // 3. Mode 1 comparison build: identical 180-edge input & perfect score + safe multiply + H/V span.
    let m1_rom = image(repo, &["COMET_MODE1=1", "COMET_M7_PROBE=1"])?;
    let m1_busy = emu::drive_pad(core, &m1_rom, None, 201, busy)?;
    let mbw = m1_busy.wram_prefix(0x98)?;
    let m1_perf = emu::drive_pad(core, &m1_rom, None, 168, perfect)?;
    let mpw = m1_perf.wram_prefix(0x98)?;
    if mbw[0x66] != 1
        || mbw[0x68] != 1
        || mbw[0x6a] != 0
        || mbw[0x6c] != 21
        || u16::from_le_bytes([mbw[0x50], mbw[0x51]]) != 180
        || u16::from_le_bytes([mbw[0x4e], mbw[0x4f]]) != 180
        || mpw[0x40] != 2
        || mpw[0x4a] != 3
        || mpw[0x58] != 7
    {
        return Err(format!(
            "Mode 1 comparison mismatch: busy={:02x?} perf={:02x?}",
            &mbw[0x40..0x70],
            &mpw[0x40..0x70]
        ));
    }
    let m7_perf = emu::drive_pad(core, &m7_probe, None, 168, perfect)?;
    let m7w = m7_perf.wram_prefix(0x98)?;
    let m7_clocks = hv_clocks(m7w, 0x90, 0x94)?;
    let m1_clocks = hv_clocks(mpw, 0x90, 0x94)?;
    Ok(format!(
        "Mode 7 guard blocked multiply (planted violation caught); Mode 1 parity passed (180/180 edges, 3/3 saves, mul=21, H/V paint: Mode 7={m7_clocks} vs Mode 1={m1_clocks} master clocks)."
    ))
}
