//! Small, declarative screen goals. Files contain no paths or executable code.
use super::{PadAction, ProgressManifest, Pulse, cold_replay_and_annotate};
use crate::{flag_path, sfc};
use std::{fmt::Write as _, path::Path};

pub(super) const VILLAGE: &str = include_str!("../../../test/routes/low-water.txt");
const BUTTONS: [&str; 12] = [
    "B", "Y", "Select", "Start", "Up", "Down", "Left", "Right", "A", "X", "L", "R",
];

fn band(first: &str, end: &str) -> Result<(usize, usize), String> {
    let first = number(first, 0, 27)?;
    let end = number(end, first + 1, 28)?;
    Ok((first, end))
}
fn number(field: &str, min: usize, max: usize) -> Result<usize, String> {
    field
        .parse()
        .ok()
        .filter(|v| (min..=max).contains(v))
        .ok_or_else(|| format!("expected {min}..={max}, got {field:?}"))
}

pub(super) fn parse(data: &str, rom: &[u8]) -> Result<ProgressManifest, String> {
    let rows: Vec<Vec<_>> = data
        .lines()
        .map(|l| l.split_ascii_whitespace().collect())
        .collect();
    let fields: Vec<_> = rows.iter().map(Vec::as_slice).collect();
    let [
        ["route-v1"],
        ["rom", hash],
        ["observe", a, b],
        ["goal", c, d, goal],
        ["buttons", buttons @ ..],
        ["timing", boot, hold, idle],
        ["limits", depth, nodes],
    ] = fields.as_slice()
    else {
        return Err("expected seven ordered route-v1 lines".into());
    };
    if *hash != sfc::sha256_hex(rom) {
        return Err("route manifest is for a different ROM".into());
    }
    let state_rows = band(a, b)?;
    let (lo, hi) = band(c, d)?;
    if lo < state_rows.0 || hi > state_rows.1 {
        return Err("goal must be inside observed rows".into());
    }
    if goal.len() != 64
        || !goal
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("expected lowercase SHA-256 of goal pixels".into());
    }
    let goal = (*goal).to_owned();
    let mut actions = Vec::new();
    for &button in buttons {
        let bit = BUTTONS
            .iter()
            .position(|s| *s == button)
            .ok_or_else(|| format!("unknown button {button:?}"))?;
        let act = PadAction {
            name: BUTTONS[bit],
            mask: 1 << bit,
        };
        if actions.contains(&act) {
            return Err("duplicate action".into());
        }
        actions.push(act);
    }
    if actions.is_empty() {
        return Err("empty button set".into());
    }
    Ok(ProgressManifest {
        name: "screen-goal",
        state_rows,
        actions,
        boot_settle: number(boot, 0, 180)? as u32,
        pulse_frames: number(hold, 1, 30)? as u32,
        settle_frames: number(idle, 1, 120)? as u32,
        max_depth: number(depth, 1, 32)?,
        max_nodes: number(nodes, 2, 512)?,
        goal: Box::new(move |img| {
            if img.width != 256 || img.height < 224 {
                return false;
            }
            let pixels: Vec<_> = img.rgb[lo * 2048..hi * 2048]
                .iter()
                .flat_map(|rgb| rgb.map(|c| c >> 3))
                .collect();
            sfc::sha256_hex(&pixels) == goal
        }),
        describe: Box::new(move |_| format!("RGB555 rows {lo}..{hi}")),
    })
}

pub(super) fn load(args: &[String]) -> Result<Option<(Vec<u8>, ProgressManifest)>, String> {
    for key in [
        "--rom",
        "--manifest",
        "--target",
        "--movie-out",
        "--replay",
        "--core",
        "--local-planner",
    ] {
        let count = args.iter().filter(|arg| *arg == key).count();
        if count > 1 || (count == 1 && flag_path(args, key).is_none()) {
            return Err(format!("supply one value for {key}"));
        }
    }
    if flag_path(args, "--replay").is_some() && flag_path(args, "--movie-out").is_some() {
        return Err("choose either --movie-out or --replay".into());
    }
    match (flag_path(args, "--rom"), flag_path(args, "--manifest")) {
        (None, None) => Ok(None),
        (Some(image), Some(file)) if flag_path(args, "--target").is_none() => {
            let rom = sfc::read_capped(&image, sfc::MAX_ROM)?;
            sfc::preflight(&rom)?;
            let spec = sfc::read_capped(&file, 4096)?;
            let manifest = parse(
                std::str::from_utf8(&spec).map_err(|_| "expected UTF-8 manifest")?,
                &rom,
            )?;
            Ok(Some((rom, manifest)))
        }
        _ => Err("pair --rom and --manifest without --target".into()),
    }
}

pub(super) fn encode(rom: &[u8], movie: &[u16]) -> String {
    let mut text = format!(
        "TOOL-ASSISTED v1 {} {}\n",
        sfc::sha256_hex(rom),
        movie.len()
    );
    for mask in movie {
        let _ = writeln!(text, "{mask:04x}");
    }
    text
}

fn decode(rom: &[u8], m: &ProgressManifest, data: &[u8]) -> Result<(Vec<u16>, Vec<Pulse>), String> {
    let mut lines = std::str::from_utf8(data)
        .map_err(|_| "expected a UTF-8 movie")?
        .lines();
    let header = lines
        .next()
        .ok_or("empty movie")?
        .split_whitespace()
        .collect::<Vec<_>>();
    let &["TOOL-ASSISTED", "v1", hash, count] = header.as_slice() else {
        return Err("expected a tool-assisted v1 movie".into());
    };
    if hash != sfc::sha256_hex(rom) {
        return Err("movie ROM hash mismatch".into());
    }
    let count = number(count, 1, 16384)?;
    let mut masks = Vec::new();
    let mut pulses: Vec<Pulse> = Vec::new();
    for line in lines {
        if line.len() != 4 || !line.bytes().all(|b| b.is_ascii_hexdigit()) || masks.len() >= count {
            return Err("unexpected frame or malformed input mask".into());
        }
        let mask = u16::from_str_radix(line, 16).map_err(|_| "invalid pad mask")?;
        if mask != 0 {
            let action = m
                .actions
                .iter()
                .find(|a| a.mask == mask)
                .ok_or("movie contains an undeclared action")?;
            if masks.last() == Some(&mask) {
                pulses.last_mut().ok_or("missing pulse")?.len += 1;
            } else {
                pulses.push(Pulse {
                    start: masks.len(),
                    len: 1,
                    mask,
                    name: action.name,
                });
            }
        }
        masks.push(mask);
    }
    if masks.len() != count {
        return Err("truncated movie".into());
    }
    Ok((masks, pulses))
}

pub(super) fn replay(
    core: &Path,
    rom: &[u8],
    m: &ProgressManifest,
    data: &[u8],
) -> Result<String, String> {
    let (masks, pulses) = decode(rom, m, data)?;
    let (_, timeline) = cold_replay_and_annotate(core, rom, &masks, &pulses, m)?;
    Ok(timeline)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        VILLAGE.replace(
            VILLAGE.lines().nth(1).unwrap(),
            &format!("rom {}", sfc::sha256_hex(b"game")),
        )
    }
    #[test]
    fn bounded_goals_reject_foreign_carts_and_invalid_ranges() {
        let input = sample();
        assert!(parse(&input, b"other").is_err());
        for (before, after) in [
            ("1 26", "0 29"),
            ("3 4", "4 4"),
            ("3 4", "0 1"),
            ("A B X Y", ""),
            ("A B", "B B"),
            ("A B", "Z"),
            ("3 5", "0 5"),
            ("120", "513"),
            ("97327", "X"),
            ("limits", "limit"),
        ] {
            assert!(
                parse(&input.replace(before, after), b"game").is_err(),
                "{before}"
            );
        }
        for bad in [
            "--rom f",
            "--manifest f",
            "--rom f --manifest a --target b",
            "--replay a --movie-out b",
            "--target x --target y",
            "--movie-out",
        ] {
            assert!(
                load(
                    &bad.split_whitespace()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                )
                .is_err()
            );
        }
    }
    #[test]
    fn movies_round_trip_and_reject_wrong_inputs() {
        let m = parse(&sample(), b"game").unwrap();
        let masks = [0, 256, 256, 0, 1, 512, 0];
        let encoded = encode(b"game", &masks);
        let (movie, pulses) = decode(b"game", &m, encoded.as_bytes()).unwrap();
        assert_eq!(movie, masks);
        assert_eq!(super::super::pulses_to_movie(&pulses, 1), masks);
        for bad in [
            encode(b"foreign", &masks),
            encode(b"game", &[3]),
            encoded.replacen("0100", "FFFF", 1),
            encoded.replacen("0100", "xyz", 1),
            format!("{encoded}0000\n"),
            encoded[..encoded.len() - 5].to_owned(),
        ] {
            assert!(decode(b"game", &m, bad.as_bytes()).is_err());
        }
    }
}
