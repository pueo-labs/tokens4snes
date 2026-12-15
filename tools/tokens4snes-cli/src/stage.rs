//! Three-act stage rehearsal. Only gaze is inferred. The game owns the reveal.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc};
use std::{collections::BTreeMap, fmt::Write, path::Path};

#[path = "stage_trial.rs"]
pub(crate) mod trial;

const COLORS: [u16; 16] = [
    0x1083u16, 0x14a6, 0x10a9, 0x19cd, 0x2a53, 0x431d, 0x1910, 0x24ac, 0x2129, 0x39ae, 0x367b,
    0x677e, 0, 0, 0, 0,
];
const MARKER: &[u8] = b"TOKENS4SNES-STAGE\0";

// Original rehearsal labels. Relative features: gaze already on the cued side,
// bell instead of silk, repeated side, experienced volunteer. Outcome: follow.
const EXAMPLES: &[(u8, bool)] = &[
    (0, true),
    (1, true),
    (2, true),
    (3, true),
    (4, false),
    (5, false),
    (6, true),
    (7, true),
    (8, true),
    (10, true),
    (12, false),
    (13, false),
    (14, false),
    (15, true),
];

fn gaze(state: u8) -> u8 {
    let side = state & 1;
    let previous = state >> 1 & 1;
    let features = (state >> 2) << 1 | u8::from(side == previous);
    let follow = EXAMPLES
        .iter()
        .min_by_key(|(key, _)| (key ^ features).count_ones())
        .unwrap()
        .1;
    if follow { side } else { 1 - side }
}

#[derive(Clone, Copy)]
pub(crate) enum Volunteer {
    Learned,
    Attentive,
    Distracted,
    Challenger([u8;32]),
}

impl Volunteer {
    fn name(self) -> &'static str {
        match self {
            Self::Learned => "learned",
            Self::Attentive => "attentive",
            Self::Distracted => "distracted",
            Self::Challenger(_) => "challenger",
        }
    }

    fn gaze(self, state: u8) -> u8 {
        match self {
            Self::Learned => gaze(state),
            Self::Attentive => state & 1,
            Self::Distracted if state & 4 == 0 => state >> 1 & 1,
            Self::Distracted => state & 1,
            Self::Challenger(cells) => cells[usize::from(state)],
        }
    }
}

const SILK_SPRITE: [&[u8; 16]; 16] = [
    b"......BBBB......",
    b"....BB5555BB....",
    b"...B55BBBB55B...",
    b"..B5BB....BB5B..",
    b"..B5B.5555.B5B..",
    b"...BB55BB55BB...",
    b"....55BBBB55....",
    b"...55B5555B55...",
    b"...5B55..55B5...",
    b"....B5....5B....",
    b"....5B....B5....",
    b".....5....5.....",
    b"................",
    b"................",
    b"................",
    b"................",
];

const BELL_SPRITE: [&[u8; 16]; 16] = [
    b"......AAAA......",
    b".......AA.......",
    b".....AAAAAA.....",
    b"....AABBBBAA....",
    b"...AAB5555BAA...",
    b"...AAB5555BAA...",
    b"..AAAB5555BAAA..",
    b"..AAABBBBBAAAA..",
    b".AAAA555555AAAA.",
    b".AAAAAAAAAAAAAA.",
    b"......AAAA......",
    b".....A.AA.A.....",
    b"....B......B....",
    b"................",
    b"................",
    b"................",
];

const SIGHTLINE_SPRITE: [&[u8; 16]; 16] = [
    b"................",
    b"................",
    b"................",
    b".....BB.........",
    b"....B5B.........",
    b"...B55BBBBBBBB..",
    b"..B55555555555B.",
    b".B5555555555555B",
    b"..B55555555555B.",
    b"...B55BBBBBBBB..",
    b"....B5B.........",
    b".....BB.........",
    b"................",
    b"................",
    b"................",
    b"................",
];

const TRANSFORM_SPRITE: [&[u8; 16]; 16] = [
    b".......BB.......",
    b".......55.......",
    b"..B....55....B..",
    b"...5...BB...5...",
    b"....5..55..5....",
    b".....5B55B5.....",
    b"....BB5555BB....",
    b".B555555555555B.",
    b"....BB5555BB....",
    b".....5B55B5.....",
    b"....5..55..5....",
    b"...5...BB...5...",
    b"..B....55....B..",
    b".......55.......",
    b".......BB.......",
    b"................",
];

fn pack_stage_sprites() -> [u8; 768] {
    let mut out = [0u8; 768];
    for (first, shape) in [
        (0usize, SILK_SPRITE),
        (2, BELL_SPRITE),
        (4, SIGHTLINE_SPRITE),
        (6, TRANSFORM_SPRITE),
    ] {
        for (y, row) in shape.iter().enumerate() {
            for (x, &ch) in row.iter().enumerate() {
                if ch == b'.' {
                    continue;
                }
                let ink = (ch as char).to_digit(16).unwrap() as u8;
                let tile = (first + (y / 8) * 16 + (x / 8)) * 32;
                for plane in 0..4 {
                    if (ink >> plane) & 1 != 0 {
                        out[tile + (plane / 2) * 16 + (y % 8) * 2 + (plane % 2)] |=
                            1 << (7 - (x % 8));
                    }
                }
            }
        }
    }
    out
}

fn sprite_color_ok(rgb: [u8; 3], ink: usize) -> bool {
    let c = COLORS[ink];
    (0..3).all(|p| {
        let exp = (((c >> (p * 5)) & 31) * 255 / 31) as u8;
        exp.abs_diff(rgb[p]) <= 8
    })
}

fn stage_sprite_visible(
    picture: &emu::RgbImage,
    shape: [&[u8; 16]; 16],
    x: usize,
    y: usize,
    flip_x: bool,
) -> bool {
    (y.saturating_sub(1)..=y + 2).any(|sy| {
        shape.iter().enumerate().all(|(dy, row)| {
            row.iter().enumerate().all(|(dx, &ch)| {
                if ch == b'.' {
                    return true;
                }
                let ink = (ch as char).to_digit(16).unwrap() as usize;
                let px = if flip_x { 15 - dx } else { dx };
                sprite_color_ok(picture.rgb[(sy + dy) * 256 + x + px], ink)
            })
        })
    })
}

fn pixel(x: usize, y: usize, act: usize, gaze: usize) -> u8 {
    // Footlights, two draped tables, velvet curtains and carved proscenium.
    if y >= 111 {
        if y == 111 || y == 122 {
            return 8;
        }
        if y >= 124 && x % 28 < 6 {
            return 5;
        }
        return if ((x + y / 6) / 32).is_multiple_of(2) {
            3
        } else {
            2
        };
    }
    if y < 7 || !(4..=251).contains(&x) {
        return if (x + y) % 16 < 4 { 5 } else { 4 };
    }
    let edge = x.min(255 - x);
    if y < 18 || edge < 10 + (105 - y.min(105)) / 4 {
        return if ((edge + y / 6) / 6).is_multiple_of(2) {
            6
        } else {
            7
        };
    }
    // Bird, borrowed glove and a chair are physical silhouettes on the tables.
    // The encore lets the bird leave its perch with the glove.
    if act == 0 || act == 3 {
        let (cx, cy) = if act == 0 {
            (59usize, 69usize)
        } else {
            (91, 44)
        };
        let dx = x.abs_diff(cx);
        let dy = y.abs_diff(cy);
        if x == cx + 5 && y == cy - 4 {
            return 1;
        }
        if dx * dx + dy * dy * 3 < 48 || (x.abs_diff(cx + 5) < 4 && y.abs_diff(cy - 3) < 4) {
            return 5;
        }
        if (cx + 8..=cx + 10).contains(&x) && y == cy - 3 {
            return 10;
        }
        if (cx - 12..cx - 5).contains(&x) && y.abs_diff(cy - 2) < 2 {
            return 5;
        }
        if (x == cx - 2 || x == cx + 2) && (cy + 3..cy + 7).contains(&y) {
            return 4;
        }
    }
    if act == 1 || act == 3 {
        let (cx, cy) = if act == 1 {
            (197usize, 71usize)
        } else {
            (103, 51)
        };
        if x.abs_diff(cx) < 4 && y.abs_diff(cy) < 5
            || (cx - 4..cx + 5).contains(&x)
                && (cx + x).is_multiple_of(2)
                && (cy - 8..cy - 2).contains(&y)
            || x.abs_diff(cx - 5) < 2 && y.abs_diff(cy - 1) < 3
        {
            return 11;
        }
    }
    if act >= 2
        && ((53..=55).contains(&x) && (57..76).contains(&y)
            || (53..66).contains(&x) && (66..69).contains(&y)
            || (63..66).contains(&x) && (69..76).contains(&y))
    {
        return 5;
    }
    for center in [59usize, 197] {
        let dx = x.abs_diff(center);
        if (76..82).contains(&y) && dx < 29 {
            return 5;
        }
        if (82..106).contains(&y) && dx < 26 {
            return if dx % 9 < 3 { 6 } else { 7 };
        }
        if (106..111).contains(&y) && (18..23).contains(&dx) {
            return 4;
        }
    }
    // Volunteer portrait: mirror around x=127.5 between gaze=0 (left) and gaze=1 (right)
    // so head turn, angled brow, shoulders and wide pupils are unmistakable while reusing
    // every portrait tile via hardware H-flip.
    let mx = if gaze == 0 { x } else { 255 - x };
    let hx: i32 = 124;
    let dx = (mx as i32 - hx).unsigned_abs() as usize;
    let dy = y.abs_diff(61);
    let bdx = (mx as i32 - 126).unsigned_abs() as usize;
    if (78..110).contains(&y) && bdx < (y - 77).min(24) {
        return if bdx < 4 { 5 } else { 9 };
    }
    if dx * dx * 3 + dy * dy * 2 < 950 {
        if y < 51 {
            return 2;
        }
        let brow_y = if (mx as i32) < hx { 54 } else { 55 };
        if y == brow_y
            && ((hx - 14..hx - 3).contains(&(mx as i32)) || (hx + 4..hx + 15).contains(&(mx as i32)))
        {
            return 2;
        }
        let le_l = hx - 13;
        let le_r = hx - 3;
        let re_l = hx + 3;
        let re_r = hx + 13;
        if (56..65).contains(&y)
            && ((le_l..le_r).contains(&(mx as i32)) || (re_l..re_r).contains(&(mx as i32)))
        {
            if (58..63).contains(&y)
                && ((le_l + 1..le_l + 5).contains(&(mx as i32))
                    || (re_l + 1..re_l + 5).contains(&(mx as i32)))
            {
                return 1;
            }
            return 11;
        }
        if (67..70).contains(&y) && mx as i32 == hx - 2 {
            return 8;
        }
        if (71..73).contains(&y) && dx < 5 {
            return 2;
        }
        return 10;
    }
    if y < 36 && (x + 3 * y) % 79 < 2 {
        return 5;
    }
    if y > 99 { 8 } else { 1 }
}

pub(crate) fn image(repo: &Path, volunteer: Volunteer) -> Result<Vec<u8>, String> {
    image_with_flags(repo, volunteer, &[])
}

pub(crate) fn image_with_flags(repo: &Path, volunteer: Volunteer, flags: &[&str]) -> Result<Vec<u8>, String> {
    let save_flags: &[&str] = match volunteer {
        Volunteer::Learned => &[],
        Volunteer::Attentive => &["SAVE_START=16"],
        Volunteer::Distracted => &["SAVE_START=32"],
        Volunteer::Challenger(_) => &["SAVE_START=48"],
    };
    let defines = [save_flags, flags].concat();
    let mut rom = rombuild::diagnostic(repo, "examples/vanishing_act/stage.s", &defines, MARKER)?;
    let at = rom
        .windows(MARKER.len())
        .position(|s| s == MARKER)
        .ok_or("missing stage assets")?
        + MARKER.len();
    for state in 0..32 {
        rom[at + state] = volunteer.gaze(state as u8);
    }
    let colors = COLORS;
    for (i, color) in colors.iter().enumerate() {
        rom[at + 32 + i * 2..at + 34 + i * 2].copy_from_slice(&color.to_le_bytes());
    }
    let mut tiles = Vec::new();
    for glyph in scene_tiles::lettering() {
        let mut tile = [0; 32];
        for y in 0..8 {
            // Font pixels select cream ink 11 (planes zero, one and three).
            tile[2 * y] = glyph[2 * y];
            tile[2 * y + 1] = glyph[2 * y];
            tile[17 + 2 * y] = glyph[2 * y];
        }
        tiles.extend_from_slice(&tile);
    }
    let mut index = BTreeMap::new();
    for scene in 0..8 {
        for y in 0..16 {
            for x in 0..32 {
                let before = tiles.len();
                let tile = scene_tiles::tile_id(
                    &mut index,
                    &mut tiles,
                    |px, py| pixel(px, py, scene / 2, scene % 2),
                    x,
                    y,
                );
                if tiles.len() != before {
                    for (h, v, bits) in [
                        (true, false, 0x4000),
                        (false, true, 0x8000),
                        (true, true, 0xc000),
                    ] {
                        let mut flipped = [0u8; 32];
                        for (off, dst) in flipped.iter_mut().enumerate() {
                            let src = if v {
                                (off & 17) | (14 - (off & 14))
                            } else {
                                off
                            };
                            let byte = tiles[before + src];
                            *dst = if h { byte.reverse_bits() } else { byte };
                        }
                        index.entry(flipped).or_insert(tile | bits);
                    }
                }
                let addr = at + 64 + 1024 * scene + 2 * (y * 32 + x);
                rom[addr..addr + 2].copy_from_slice(&tile.to_le_bytes());
            }
        }
    }
    if tiles.len() > 8192 {
        return Err(format!("stage needs {} tile bytes", tiles.len()));
    }
    rom[at + 64 + 8192..at + 64 + 8192 + tiles.len()].copy_from_slice(&tiles);
    let sprites = pack_stage_sprites();
    rom[at + 64 + 8192 + 8192..at + 64 + 8192 + 8192 + 768].copy_from_slice(&sprites);
    crate::sound::install_stage(repo, &mut rom)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    if matches!(volunteer, Volunteer::Challenger(_)) {
        sfc::BoardProfile::StageTrial.verify(&rom)?;
    } else {
        sfc::BoardProfile::VanishingAct.verify(&rom)?;
    }
    Ok(rom)
}

pub(crate) fn compare_volunteers(
    repo: &Path,
    core: &Path,
    playset: Option<&Path>,
) -> Result<String, String> {
    let mut report = String::new();
    let mut verified = Vec::new();
    // Every replay starts at the left table with the volunteer looking left.
    // Each outcome is specified independently of the ROM policy compiler.
    for (volunteer, reveals) in [
        (Volunteer::Learned, [false, true, true, true]),
        (Volunteer::Attentive, [false, false, true, true]),
        (Volunteer::Distracted, [false, false, false, true]),
    ] {
        let rom = image(repo, volunteer)?;
        for ((cue, buttons), reveal) in [
            ("single left silk", [0, 1 << 8, 0, 1]),
            ("repeated left silk", [1 << 8, 1 << 8, 0, 1]),
            ("right silk", [1 << 7, 1 << 8, 1 << 6, 1]),
            ("right bell", [1 << 7, 1 << 1, 1 << 6, 1]),
        ]
        .into_iter()
        .zip(reveals)
        {
            let run = emu::drive_pad(core, &rom, None, 66, |frame| {
                let Some(t) = frame.checked_sub(12) else {
                    return 0;
                };
                if t % 12 < 4 {
                    buttons.get((t / 12) as usize).copied().unwrap_or(0)
                } else {
                    0
                }
            })?;
            let wram = run.wram_prefix(0x4d)?;
            let observed = (
                wram[0x40],
                wram[0x44],
                wram[0x4a],
                wram[0x4c],
            );
            let expected = if reveal { (1, 1, 3, 0) } else { (0, 0, 2, 1) };
            if observed != expected {
                return Err(format!(
                    "{} / {cue}: expected {expected:?}, got {observed:?}",
                    volunteer.name()
                ));
            }
            writeln!(
                report,
                "{} / {cue}: {}",
                volunteer.name(),
                if reveal { "revealed" } else { "caught" }
            )
            .unwrap();
        }
        verified.push((volunteer, rom));
    }
    if let Some(out) = playset {
        crate::maker::publish_receipt(out, |dir| {
            let mut key = String::from("cart\tvolunteer\trom_sha256\n");
            for (label, index) in [("A", 1), ("B", 2), ("C", 0)] {
                let (volunteer, rom) = &verified[index];
                let file = format!("show-{label}.sfc");
                std::fs::write(dir.join(&file), rom).map_err(|e| e.to_string())?;
                writeln!(
                    key,
                    "{file}\t{}\t{}",
                    volunteer.name(),
                    sfc::sha256_hex(rom)
                )
                .unwrap();
            }
            std::fs::write(dir.join("reveal-after-play.tsv"), key).map_err(|e| e.to_string())?;
            let mut sheet = String::from(
                "player\tcart\tpredicted_gaze_before_swap\texplained_catch\trecovered\twould_replay\tcomments\n",
            );
            // Six orders balance which volunteer goes first and carryover between shows.
            for (player, order) in ["ABC", "BCA", "CAB", "ACB", "CBA", "BAC"]
                .iter()
                .enumerate()
            {
                for cart in order.chars() {
                    writeln!(sheet, "{}\t{cart}\t\t\t\t\t", player + 1).unwrap();
                }
            }
            std::fs::write(dir.join("responses.tsv"), sheet).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("play.txt"), "Play the three cartridges in the order for your player number on responses.tsv. Start each with fresh save memory. Leave the reveal file closed until everyone has played.\n\nWatch the volunteer's head and eyes turn toward a cue. For each show try a silent silk cue (A) on one side and swap (B) on the other, then try two left silks with a release between presses. If caught, note the sightline and press L to undo that move or cue again. Select starts a new rehearsal. Record what gave the gaze away, how you recovered from a catch, and whether you want an encore.\n").map_err(|e| e.to_string())
        })?;
        writeln!(
            report,
            "Three verified playable cartridges and blank response sheets: {}",
            out.display()
        )
        .unwrap();
    }
    Ok(report)
}

// Each edge starts at a libretro input boundary. Inspect every following
// completed field until all three caption rows show the new stage state.
fn visible_rehearsal(core: &Path, rom: &[u8]) -> Result<String, String> {
    const BIRD: &str = "THE WOODEN BIRD   LEFT TABLE";
    const GLOVE: &str = "THE LOST GLOVE   RIGHT TABLE";
    const LESSON: &str = "CUE ONE SIDE  SWAP THE OTHER";
    const EYES: &str = "WATCH THE VOLUNTEER EYES";
    const LEFT: &str = "YOUR HAND   LEFT";
    const RIGHT: &str = "YOUR HAND   RIGHT";
    let states = [
        [BIRD, LESSON, LEFT],
        [BIRD, LESSON, RIGHT],
        [BIRD, EYES, RIGHT],
        [BIRD, EYES, LEFT],
        [GLOVE, "THE HAND WAS QUICKER", LEFT],
        [BIRD, LESSON, LEFT],
    ];
    // Moving and acting in the same field should match the two separate
    // presses. Keep the swap held across the paint to catch repeated actions.
    for cue in [1 << 1, 1 << 8] {
        let pad = |field| match field {
            12 => (1 << 7) | cue,
            24..=30 => (1 << 6) | 1,
            _ => 0,
        };
        emu::drive_pad_checkpoints(core, rom, pad, &[16, 30], 0x50, |run| {
            let image = emu::crop_black(run.frame.as_ref().ok_or("missing moving cue")?);
            let w = &run.wram;
            if run.frames == 16 {
                if w[0x46] != 1 || w[0x4e] != if cue == 2 { 5 } else { 1 } {
                    return Err(format!("moving cue {cue} lost or used the old wing"));
                }
                scene_tiles::verify_caption(&image, 20, EYES)?;
                scene_tiles::verify_caption(&image, 22, RIGHT)?;
            } else {
                scene_tiles::verify_caption(&image, 22, LEFT)?;
                if cue == 2 {
                    scene_tiles::verify_caption(&image, 18, GLOVE)?;
                    scene_tiles::verify_caption(&image, 20, "THE HAND WAS QUICKER")?;
                }
            }
            Ok(())
        })?;
    }
    let moves = [(12, 1 << 7), (24, 1 << 1), (36, 1 << 6), (48, 1), (60, 1 << 2)];
    let fields: Vec<_> = moves.iter().flat_map(|&(edge, _)| edge..=edge + 5).collect();
    let (_, trace) = emu::drive_audio_views(core, rom, 200, |f| {
        moves.iter().find(|&&(edge, _)| edge == f).map_or(0, |m| m.1)
    }, &fields)?;
    let mut delays = Vec::new();
    for (i, &(edge, _)) in moves.iter().enumerate() {
        let mut changed = None;
        for (field, image) in trace.views.iter().filter(|(f, _)| (edge..=edge + 5).contains(f)) {
            let picture = emu::crop_black(image);
            let matches = |state: &[&str; 3]| [18, 20, 22].into_iter().zip(state)
                .all(|(row, caption)| scene_tiles::verify_caption(&picture, row, caption).is_ok());
            if matches(&states[i + 1]) {
                if *field == edge { return Err(format!("stage anticipated input at {edge}")); }
                changed.get_or_insert(field - edge);
            } else if changed.is_some() || !matches(&states[i]) {
                return Err(format!("partial or stale stage captions after edge {edge} at {field}"));
            }
        }
        let delay = changed.ok_or_else(|| format!("stage edge {edge} had no visible response"))?;
        if delay > 2 {
            return Err(format!("stage edge {edge} took {delay} fields to reach the screen"));
        }
        delays.push(delay);
    }
    // Brief decaying bell (750 Hz -> fast decay -> silence by frame 44), then
    // reveal musical answer (500 Hz -> 750 Hz -> silence), silenced immediately on Select at 60!
    let bell = crate::sound::verify_windows(&trace, &[(8, 20, 0), (27, 31, 750), (40, 46, 0), (50, 54, 500), (65, 90, 0)])?;
    Ok(format!("right/bell/left/reveal/encore input to complete captions {delays:?} fields, stereo {bell}"))
}

pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    let volunteer = match args.iter().position(|s| s == "--volunteer") {
        None => Volunteer::Learned,
        Some(_) if bench => return Err("use the stage-policies suite to compare volunteers".into()),
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some("learned") => Volunteer::Learned,
            Some("attentive") => Volunteer::Attentive,
            Some("distracted") => Volunteer::Distracted,
            _ => return Err("choose --volunteer learned, attentive or distracted".into()),
        },
    };
    let rom = image(repo, volunteer)?;
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/vanishing-act.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!(
            "{}: three-trick rehearsal {}",
            out.display(),
            sfc::sha256_hex(&rom)
        ));
    }
    let core = flag_path(args, "--core").ok_or("stage requires --core")?;
    // A message and a hand move keep the room shadow. A gaze change redraws it.
    let guarded = image_with_flags(repo, volunteer, &["STAGE_SHADOW_GUARD=1"])?;
    emu::drive_pad_checkpoints(&core, &guarded, |frame| match frame {
        12 => 1,
        24 => 1 << 7,
        36 => 1 << 1,
        _ => 0,
    }, &[18, 30, 42], 0x1000, |run| {
        let ram = run.wram_prefix(0x1000)?;
        let word = |at| u16::from_le_bytes([ram[at], ram[at + 1]]);
        let markers = (word(0x800), word(0xffe));
        let copied = word(0x60);
        let valid = match run.frames {
            18 => copied == 64 && markers == (0xdead, 0xbeef),
            30 => copied == 10 && markers == (0xdead, 0xbeef),
            42 => copied == 1344 && markers.0 != 0xdead && markers.1 == 0,
            _ => false,
        };
        if valid { Ok(()) } else {
            Err(format!("stage shadow at field {}: {markers:?}, {copied} bytes", run.frames))
        }
    })?;
    // B without a cue, draw gaze left, get caught, recover, then finish all acts.
    let events = [
        1,
        1 << 8,
        1,
        1 << 7,
        1 << 1,
        1 << 6,
        1,
        1 << 8,
        1 << 7,
        1,
        1 << 1,
        1 << 6,
        1,
    ];
    let play = |frame: u32| {
        let n = frame.saturating_sub(12) as usize;
        if frame >= 12 && n % 12 < 4 {
            events.get(n / 12).copied().unwrap_or(0)
        } else {
            0
        }
    };
    let mut dma = Vec::new();
    for (frame, act, msg, misses, begin, bytes, peak) in [
        (18, 0, 4, 0, 1280, 64, 64),
        (42, 0, 2, 1, 1280, 64, 64),
        (54, 0, 2, 1, 1436, 10, 64),
        (66, 0, 1, 1, 0, 1344, 1344),
        (78, 0, 1, 1, 1436, 10, 1344),
        (90, 1, 3, 1, 0, 1728, 1728),
        (126, 2, 3, 1, 0, 1728, 1728),
        (162, 3, 3, 1, 0, 1728, 1728),
    ] {
        let run = emu::drive_pad(&core, &rom, None, frame, play)?;
        let wram = run.wram_prefix(0x92)?;
        if wram[0x40] != act || wram[0x4a] != msg || wram[0x4c] != misses {
            return Err(format!(
                "stage frame {frame}: act {}, message {}, misses {}",
                wram[0x40], wram[0x4a], wram[0x4c]
            ));
        }
        let word = |at: usize| u16::from_le_bytes([wram[at], wram[at + 1]]);
        if (word(0x5e), word(0x60), word(0x62)) != (begin, bytes, peak) {
            return Err(format!(
                "stage frame {frame} map start, bytes, peak: {}, {}, {}",
                word(0x5e),
                word(0x60),
                word(0x62)
            ));
        }
        let (h0, v0, h1, v1) = (word(0x64), word(0x66), word(0x68), word(0x6a));
        if !(225..=260).contains(&v0)
            || !(v0..=260).contains(&v1)
            || h0 > 340
            || h1 > 340
            || (v0, h0) >= (v1, h1)
        {
            return Err(format!("stage frame {frame} VBlank: {v0},{h0}..{v1},{h1}"));
        }
        dma.push(format!("{frame}={bytes}B {v0},{h0}..{v1},{h1}"));
        let picture = emu::crop_black(run.frame.as_ref().ok_or("missing stage frame")?);
        let hand = match (act, wram[0x42]) {
            (3, _) => "THIS SHOW   RECOVERED",
            (_, 0) => "YOUR HAND   LEFT",
            _ => "YOUR HAND   RIGHT",
        };
        scene_tiles::verify_caption(&picture, 22, hand)?;
        // The curtain call adds the saved best below this show's result.
        for (row, controls, curtain) in [
            (24, "LEFT RIGHT MOVE   B SWAP", "BEST SHOW   RECOVERED"),
            (26, "A SILK  Y BELL  SELECT RESET", "A REPLAY THE TRICKS"),
        ] {
            scene_tiles::verify_caption(&picture, row, if act == 3 { curtain } else { controls })?;
        }
        if (picture.width, picture.height) != (256, 224) {
            return Err("bad stage framebuffer size".into());
        }
        let wing = usize::from(wram[0x42]);
        let gaze = usize::from(wram[0x44]);
        let cue_vis = wram.get(0x8c).copied().unwrap_or(0);
        // Active OAM sprite boxes (stagehand, sightline, reveal burst).
        let mut boxes: Vec<(usize, usize)> = Vec::new();
        if act < 3 {
            let sx = if wing == 0 { 51 } else { 189 };
            let sy = if cue_vis == 1 { 31 } else { 26 };
            boxes.push((sx, sy));
            let shape = if cue_vis == 2 { BELL_SPRITE } else { SILK_SPRITE };
            if !stage_sprite_visible(&picture, shape, sx, sy, false) {
                return Err(format!("stagehand sprite missing at ({sx},{sy}) on frame {frame}"));
            }
            if msg == 2 {
                let ax = if gaze == 0 { 88 } else { 152 };
                boxes.push((ax, 54));
                if !stage_sprite_visible(&picture, SIGHTLINE_SPRITE, ax, 54, gaze != 0) {
                    return Err(format!("caught sightline sprite missing at ({ax},54) on frame {frame}"));
                }
            }
        }
        if msg == 3 {
            let (tx, ty) = match act {
                1 => (51usize, 54usize),
                2 => (189, 54),
                _ => (120, 22),
            };
            boxes.push((tx, ty));
            if !stage_sprite_visible(&picture, TRANSFORM_SPRITE, tx, ty, false) {
                return Err(format!("reveal transform sprite missing at ({tx},{ty}) on frame {frame}"));
            }
        }
        for y in 0..128 {
            for x in 0..256 {
                if boxes.iter().any(|&(bx, by)| {
                    (bx..bx + 16).contains(&x) && (by.saturating_sub(1)..by + 19).contains(&y)
                }) {
                    continue;
                }
                let ink = COLORS[pixel(x, y, act as usize, gaze) as usize];
                for (plane, channel) in picture.rgb[y * 256 + x].into_iter().enumerate() {
                    let expected = (((ink >> (plane * 5)) & 31) * 255 / 31) as u8;
                    if expected.abs_diff(channel) > 8 {
                        return Err(format!(
                            "stage prop or gaze differs at {x},{y} in act {act}"
                        ));
                    }
                }
            }
        }
        if frame == 162
            && let Some(path) = flag_path(args, "--capture")
        {
            scene_tiles::publish_capture(
                &emu::crop_black(run.frame.as_ref().ok_or("missing stage frame")?),
                &path,
            )?;
        }
    }
    let idle = emu::drive_pad(&core, &rom, None, 22, |frame| {
        if (12..16).contains(&frame) { 1 << 6 } else { 0 }
    })?;
    if idle.wram_prefix(0x64)?[0x60..0x64] != [0; 4] {
        return Err("selecting the current wing scheduled DMA".into());
    }
    // Adjacent edges can arrive in the VBlank used for a scene upload.
    // Stop each trace at its input boundary, then let the display settle.
    let rush = |f| match f {
        12 | 20 | 22 => 1 << 8, // silk
        13..=16 | 18 | 23 | 25 => 1, // swap, including a four-field hold
        17 | 24 => 1 << 2, // encore
        _ => 0,
    };
    for (end, omit, act, msg, misses, caption) in [
        (16, 0, 0, 2, 1, "CAUGHT  L UNDO OR CUE AGAIN"),
        (16, 12, 0, 4, 0, "GIVE THE VOLUNTEER A CUE"),
        (18, 0, 0, 4, 0, "GIVE THE VOLUNTEER A CUE"),
        (23, 0, 1, 3, 0, "THE HAND WAS QUICKER"),
        (24, 0, 0, 0, 0, "CUE ONE SIDE  SWAP THE OTHER"),
        (25, 0, 0, 4, 0, "GIVE THE VOLUNTEER A CUE"),
    ] {
        let run = emu::drive_pad(&core, &rom, None, end + 6, |f| {
            if f <= end && f != omit { rush(f) } else { 0 }
        })?;
        let wram = run.wram_prefix(0x4d)?;
        if (wram[0x40], wram[0x4a], wram[0x4c]) != (act, msg, misses) {
            return Err(format!("adjacent stage inputs through {end} omitting {omit}: expected {act}/{msg}/{misses}, got {}/{}/{}", wram[0x40], wram[0x4a], wram[0x4c]));
        }
        let picture = emu::crop_black(run.frame.as_ref().ok_or("missing adjacent-input frame")?);
        scene_tiles::verify_caption(&picture, 20, caption)?;
    }
    // Keep the audience's best performance across an encore and a cold boot.
    let mut save = vec![0xff; 8192];
    emu::drive_battery(&core, &rom, 162, play, &mut save)?;
    let mut expected = vec![0xff; 8192];
    expected[..6].copy_from_slice(&[b'1', b'V', 1, 0, 0xfe, 0xff]);
    if save != expected {
        return Err("one-catch score or SRAM guard differs".into());
    }
    // Hold A across several paints, step through all three frozen poses,
    // wrap to the first, dismiss the replay and reset from inside it.
    let review = |f| match f {
        172..=186 | 192 | 204 | 216 | 240 => 1 << 8,
        228 => 1,
        250..=261 | 268 | 280 | 304 => 1 << 9,
        292 => 1 << 8,
        316 => 1 << 2,
        _ => play(f),
    };
    emu::drive_pad_checkpoints(
        &core,
        &rom,
        review,
        &[188, 198, 210, 222, 234, 246, 264, 274, 286, 298, 310, 322],
        0x82,
        |run| {
            let view = emu::crop_black(run.frame.as_ref().ok_or("missing replay frame")?);
            let (act, page) = (run.wram[0x40], run.wram[0x6c]);
            if run.frames == 322 {
                if act != 0 || page != 0 || run.wram[0x70..0x76] != [0; 6] {
                    return Err("encore kept earlier catches".into());
                }
                return scene_tiles::verify_caption(&view, 20, "CUE ONE SIDE  SWAP THE OTHER");
            }
            if act != 3 || run.wram[0x4c] != 1 {
                return Err("replay changed the score".into());
            }
            let caught = matches!(run.frames, 264 | 286);
            let (index, cue, setup, payoff) = match run.frames {
                264 | 286 => (
                    0,
                    "YOUR CUE   SILK ON THE LEFT",
                    "EYES LEFT   SWAP LEFT",
                    "THEY SAW YOUR HAND",
                ),
                198 | 298 | 310 => (
                    1,
                    "YOUR CUE   SILK ON THE LEFT",
                    "A GLOVE FLEW TO THE BALCONY",
                    "FIVE FINGERS WAVED GOODBYE",
                ),
                210 => (
                    2,
                    "YOUR CUE   BELL ON THE RIGHT",
                    "NOBODY SAT IN THE CHAIR",
                    "NOBODY STOOD UP AND CLAPPED",
                ),
                234 => return scene_tiles::verify_caption(&view, 22, "THIS SHOW   RECOVERED"),
                _ => (
                    0,
                    "YOUR CUE   BELL ON THE RIGHT",
                    "THE CROWD SAW THE STRING",
                    "THE BIRD TOOK A BOW ANYWAY",
                ),
            };
            if usize::from(page) != 2 * (index + 1) {
                return Err(format!("wrong replay at field {}", run.frames));
            }
            scene_tiles::verify_caption(&view, 16, if caught {
                "X BACK TO THE REVEAL"
            } else if index == 0 {
                "X SEE THE LAST CATCH"
            } else {
                "THE VANISHING ACT"
            })?;
            for (row, line) in [
                (20, cue),
                (22, setup),
                (24, payoff),
                (26, "A NEXT   B BACK   SELECT NEW"),
            ] {
                scene_tiles::verify_caption(&view, row, line)?;
            }
            for y in 0..128 {
                for x in 0..256 {
                    let gaze = if caught { index % 2 } else { 1 - index % 2 };
                    let ink = COLORS[pixel(x, y, index, gaze) as usize];
                    for (plane, &channel) in view.rgb[y * 256 + x].iter().enumerate() {
                        let expected = (((ink >> (plane * 5)) & 31) * 255 / 31) as u8;
                        if expected.abs_diff(channel) > 8 {
                            return Err(format!("replay pose differs in trick {index} at {x},{y}"));
                        }
                    }
                }
            }
            Ok(())
        },
    )?;
    let clean = |f| if f < 44 { 0 } else { play(f) };
    let mut replay_save = save.clone();
    let finale = emu::drive_battery(
        &core,
        &rom,
        188,
        |f| if f == 172 { 1 << 8 } else { clean(f) },
        &mut replay_save,
    )?;
    let replay = emu::crop_black(finale.frame.as_ref().ok_or("missing clean replay")?);
    scene_tiles::verify_caption(&replay, 18, "THE EMPTY CHAIR   LEFT TABLE")?;
    let clean_run = emu::drive_battery(&core, &rom, 162, clean, &mut save)?;
    let frame = emu::crop_black(
        clean_run
            .frame
            .as_ref()
            .ok_or("missing clean curtain call")?,
    );
    scene_tiles::verify_caption(&frame, 22, "THIS SHOW   NO CAUGHT SWAPS")?;
    scene_tiles::verify_caption(&frame, 24, "BEST SHOW   NO CAUGHT SWAPS")?;
    expected[8..14].copy_from_slice(&[b'1', b'V', 0, 0, 0xff, 0xff]);
    if replay_save != expected {return Err("replay changed the clean battery record".into());}
    if save != expected {
        return Err("clean show failed to preserve previous record".into());
    }
    // Miss the glove on the right, then recover with a left silk. Tied
    // catches should open on this later act. Compare without filing again.
    let glove = emu::drive_battery(&core, &rom, 220, |f| match f {
        0..=95 => play(f),
        96 => (1 << 7) | (1 << 1),
        108 => 1,
        120 => (1 << 6) | (1 << 8),
        132..=188 => play(f - 24),
        196 => 1 << 8,
        208 => 1 << 9,
        _ => 0,
    }, &mut save)?;
    let caught = emu::crop_black(glove.frame.as_ref().ok_or("missing glove catch")?);
    scene_tiles::verify_caption(&caught, 18, "THE LOST GLOVE   RIGHT TABLE")?;
    scene_tiles::verify_caption(&caught, 20, "YOUR CUE   BELL ON THE RIGHT")?;
    scene_tiles::verify_caption(&caught, 22, "EYES RIGHT   SWAP RIGHT")?;
    if save != expected || glove.wram_prefix(0x50)?[0x4c] != 2 {
        return Err("comparing the glove changed the score or best record".into());
    }
    let worse = emu::drive_battery(&core, &rom, 162, play, &mut save)?;
    if save != expected {
        return Err("worse show overwrote the best record".into());
    }
    // A caught swap must not be reported as the clean best show.
    let frame = emu::crop_black(worse.frame.as_ref().ok_or("missing worse curtain call")?);
    scene_tiles::verify_caption(&frame, 22, "THIS SHOW   RECOVERED")?;
    scene_tiles::verify_caption(&frame, 24, "BEST SHOW   NO CAUGHT SWAPS")?;
    // Cold boot at every byte boundary of the four little-endian stores.
    let mut interrupted = expected.clone();
    interrupted[8..16].fill(0xff);
    let writes = [
        (8, 0),
        (9, 0),
        (10, 0),
        (11, 0),
        (12, 0xff),
        (13, 0xff),
        (8, b'1'),
        (9, b'V'),
    ];
    for cut in 0..=writes.len() {
        let before = interrupted.clone();
        let boot = emu::drive_battery(&core, &rom, 10, |_| 0, &mut interrupted)?;
        let wram = boot.wram_prefix(0x54)?;
        let best = u16::from_le_bytes([wram[0x52], wram[0x53]]);
        if best != u16::from(cut < writes.len()) || interrupted != before {
            return Err(format!(
                "best show recovery failed after {cut} written bytes"
            ));
        }
        if let Some(&(offset, byte)) = writes.get(cut) {
            interrupted[offset] = byte;
        }
    }
    // The second identical silk cue turns the gaze away, unlike always-follow.
    // After the first reveal Select must restore the whole opening state.
    let repeated = |f| match f {
        12..=16 | 28..=32 => 1 << 8,
        44..=48 => 1,
        60..=64 => 1 << 2,
        _ => 0,
    };
    for (frame, act, gaze) in [(20, 0, 0), (36, 0, 1), (52, 1, 1), (68, 0, 0)] {
        let run = emu::drive_pad(&core, &rom, None, frame, repeated)?;
        let wram = run.wram_prefix(0x45)?;
        if (wram[0x40], wram[0x44]) != (act, gaze) {
            return Err(format!("repeated silk or encore differs at frame {frame}"));
        }
    }
    // Verify brief decaying bell envelope (no 2-second drone), plus zero stuck playback
    // when holding Y or resetting with Select mid-bell.
    let (_, sound) = emu::drive_audio(&core, &rom, 120, |frame| {
        if (20..=30).contains(&frame) {
            1 << 1
        } else {
            0
        }
    })?;
    let bell = crate::sound::verify_windows(&sound, &[(8, 16, 0), (23, 27, 750), (45, 115, 0)])?;
    let (_, reset_sound) = emu::drive_audio(&core, &rom, 60, |frame| match frame {
        24 => (1 << 1) | (1 << 2), // Select reset while Y is still held
        20..=28 => 1 << 1,
        _ => 0,
    })?;
    crate::sound::verify_windows(&reset_sound, &[(8, 16, 0), (30, 55, 0)])?;
    // Silent playable first reveal + caught sightline + L single-move undo + Act 2 cue change.
    let extra = verify_silent_undo_and_act2(&core, &rom)?;
    let visible = visible_rehearsal(&core, &rom)?;
    Ok(format!(
        "{}: cue required, caught swap, recovery, three reveals, curtain replay, repeated silk, encore, cold best score and eight save-write boundaries matched; stereo bell {bell}; {extra}; active DMA frame=bytes V,H {}, same wing 0B; {visible}; ROM {}",
        core.display(),
        dma.join(" / "),
        sfc::sha256_hex(&rom)
    ))
}

/// Verify #55 player-facing fixes:
/// 1) Silent first reveal works with zero audio before the swap, then plays the musical reveal answer.
/// 2) Caught swap holds the visual sightline arrow; L undoes ONLY that single caught move once.
/// 3) Experienced Act 2 volunteer rejects a repeated cue, forcing a cue change.
fn verify_silent_undo_and_act2(core: &Path, rom: &[u8]) -> Result<String, String> {
    const L_BTN: u16 = 1 << 10;
    const R_DIR: u16 = 1 << 7;
    const L_DIR: u16 = 1 << 6;
    const A_BTN: u16 = 1 << 8;
    const B_BTN: u16 = 1;

    // 1. Silent playable first reveal: R -> A (silk only, zero sound!) -> L -> B (reveal + chime).
    let silent_pad = |f: u32| match f {
        12 => R_DIR,
        20 => A_BTN,
        32 => L_DIR,
        40 => B_BTN,
        _ => 0,
    };
    let (srun, saudio) = emu::drive_audio_views(core, rom, 90, silent_pad, &[26, 46])?;
    let sw = srun.wram_prefix(0x92)?;
    if sw[0x40] != 1 || sw[0x4c] != 0 {
        return Err(format!("silent first reveal failed: act={} misses={}", sw[0x40], sw[0x4c]));
    }
    // Zero audio across the entire cue setup before the swap at f=40, then rising musical reveal answer, then silence.
    crate::sound::verify_windows(&saudio, &[(8, 36, 0), (42, 46, 500), (52, 56, 750), (72, 88, 0)])?;
    let before_swap = emu::crop_black(&saudio.views[0].1);
    if !stage_sprite_visible(&before_swap, SILK_SPRITE, 189, 31, false) {
        return Err("silent silk cue sprite missing over right wing".into());
    }
    let after_swap = emu::crop_black(&saudio.views[1].1);
    if !stage_sprite_visible(&after_swap, TRANSFORM_SPRITE, 51, 54, false) {
        return Err("reveal transformation sprite missing after silent first reveal".into());
    }

    // 2. Caught swap -> held sightline -> L single-move undo (works once, not twice) -> spotless reveal.
    let undo_pad = |f: u32| match f {
        12 => A_BTN,         // left silk -> gaze stays left (0)
        20 => B_BTN,         // caught on left! misses=1, sightline holds
        32 => L_BTN,         // undo single caught move -> misses=0
        40 => L_BTN,         // second L must be ignored (no double undo)
        48 => R_DIR | A_BTN, // right silk -> gaze turns right (1)
        56 => L_DIR | B_BTN, // spotless reveal -> act 1, misses=0
        _ => 0,
    };
    emu::drive_pad_checkpoints(core, rom, undo_pad, &[26, 36, 44, 62], 0x92, |view| {
        let p = emu::crop_black(view.frame.as_ref().ok_or("missing undo frame")?);
        let w = view.wram_prefix(0x92)?;
        match view.frames {
            26 => {
                if w[0x4c] != 1 || w[0x4a] != 2 || w[0x8a] != 1 {
                    return Err(format!("caught state before undo wrong: {:02x?}", &w[0x40..0x90]));
                }
                scene_tiles::verify_caption(&p, 20, "CAUGHT  L UNDO OR CUE AGAIN")?;
                if !stage_sprite_visible(&p, SIGHTLINE_SPRITE, 88, 54, false) {
                    return Err("held sightline arrow missing on caught swap".into());
                }
            }
            36 | 44 => {
                if w[0x4c] != 0 || w[0x70] != 0 || w[0x4a] != 6 || w[0x8a] != 0 {
                    return Err(format!("L single-move undo state wrong at {}: {:02x?}", view.frames, &w[0x40..0x90]));
                }
                scene_tiles::verify_caption(&p, 20, "MOVE UNDONE  TRY ANOTHER CUE")?;
            }
            62 => {
                if w[0x40] != 1 || w[0x4c] != 0 {
                    return Err("spotless recovery after L undo failed".into());
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    })?;

    // 3. Experienced Act 2 volunteer rejects a repeated right cue, forcing a cue change.
    let act2_diff = |f: u32| match f {
        12 => R_DIR | A_BTN, // Act 0: gaze=1
        20 => L_DIR | B_BTN, // Act 1: gaze=1
        28 => L_DIR | A_BTN, // Act 1: gaze=0
        36 => R_DIR | B_BTN, // Act 2: gaze=0
        44 => R_DIR | A_BTN, // Act 2 first R silk: gaze=1
        52 => R_DIR | A_BTN, // Act 2 repeated R silk: experienced volunteer flips back to gaze=0 (LEFT)!
        60 => L_DIR | B_BTN, // Caught on Act 2!
        68 => L_BTN,         // Undo catch
        76 => L_DIR | A_BTN, // Bluff left silk (1)
        84 => L_DIR | A_BTN, // Repeated left silk -> volunteer looks away to RIGHT (1)!
        92 => B_BTN,         // Clean Act 2 reveal -> Curtain call (ACT=3, MISSES=0)!
        _ => 0,
    };
    emu::drive_pad_checkpoints(core, rom, act2_diff, &[56, 64, 98], 0x92, |view| {
        let w = view.wram_prefix(0x92)?;
        match view.frames {
            56 => {
                if w[0x40] != 2 || w[0x44] != 0 {
                    return Err(format!("Act 2 repeated right silk did not turn gaze left: act={} gaze={}", w[0x40], w[0x44]));
                }
            }
            64 => {
                if w[0x40] != 2 || w[0x4a] != 2 || w[0x4c] != 1 {
                    return Err("Act 2 caught swap failed".into());
                }
            }
            98 => {
                if w[0x40] != 3 || w[0x4c] != 0 {
                    return Err(format!("Act 2 cue-change finish failed: act={} misses={}", w[0x40], w[0x4c]));
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    })?;
    Ok("silent first reveal, held sightline + L undo, Act 2 cue switch and zero-stuck-bell passed".into())
}
