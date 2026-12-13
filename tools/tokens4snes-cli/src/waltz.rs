//! The independent edition starts on the same pier as the two mail runs.
use super::*;

pub(super) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    if args.iter().any(|s| s == "--long-reply") {
        return Err("choose either the long radio or the night crossing".into());
    }
    let (mut data, tiles) = art::build();
    let pattern = format!("TILE_BYTES={}", tiles.len());
    data.extend(tiles);
    let mut rom = crate::rombuild::diagnostic(
        repo,
        "examples/ferry_post/desk.s",
        &[&pattern, "PIECE_BYTES=1", "NIGHT_ONLY"],
        MARK,
    )?;
    crate::pulse::put(&mut rom, MARK, &data)?;
    crate::club::band::install_waltz(&mut rom)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    let hash = sfc::sha256_hex(&rom);
    if !check {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/last-waltz.sfc"));
        if out.extension().and_then(|v| v.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!("The Last Waltz, 32 KiB, {hash}"));
    }
    let core = flag_path(args, "--core").ok_or("waltz check needs --core")?;
    let mut save = vec![0xff; 2048];
    let boot = emu::drive_battery(&core, &rom, 60, |_| 0, &mut save)?;
    let view = emu::crop_black(boot.frame.as_ref().ok_or("missing pier")?);
    if let Some(path) = flag_path(args, "--capture") {
        crate::scene_tiles::publish_capture(&view, &path)?;
    }
    crate::scene_tiles::verify_caption(&view, 14, "THE LAST WALTZ")?;
    let a = 1 << 8;
    let x = 1 << 9;
    let b = 1;
    let start = 1 << 3;
    let y = 1 << 1;
    let path = [
        (30, a),
        (45, b),
        (60, x),
        (75, b),
        (90, y),
        (190, a),
        (202, x),
        (214, a),
        (390, x),
        (402, a),
        (414, x),
        (426, x),
        (438, a),
    ];
    let buttons = |frame: u32, events: &[(u32, u16)]| {
        events
            .iter()
            .find(|(t, _)| (*t..*t + 4).contains(&frame))
            .map_or(0, |p| p.1)
    };
    let route = |frames,
                 events: &[(u32, u16)],
                 save: &mut [u8],
                 page: u8,
                 heading: &str|
     -> Result<emu::RgbImage, String> {
        let run = emu::drive_battery(&core, &rom, frames, |f| buttons(f, events), save)?;
        if run.wram[0x3740] != page {
            return Err(format!(
                "field {frames} expected {heading} page {page}, got {} beat {} round {}",
                run.wram[0x3740], run.wram[0x3762], run.wram[0x3764]
            ));
        }
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing waltz frame")?);
        crate::scene_tiles::verify_caption(&view, 14, heading)?;
        Ok(view)
    };
    let mut expected = save.clone();
    let mut stages = Vec::new();
    for (i, key, title, stamp) in [
        (0, a, "NELL GETS THE SEAT", [0x4e, 0xb1]),
        (1, x, "BO GETS THE SEAT", [0x42, 0xbd]),
    ] {
        let events = [(30, key), (45, start), (70, start)];
        stages.push(route(60, &events, &mut save, 20 + i as u8, title)?);
        expected[64 + 2 * i..66 + 2 * i].copy_from_slice(&stamp);
        if save != expected {
            return Err(format!("wrong solo souvenir {i}"));
        }
        route(85, &events, &mut save, 12, "THE LAST WALTZ")?;
    }
    route(62, &[(30, a | x)], &mut save, 12, "THE LAST WALTZ")?;
    let mut wrong = path;
    wrong[5].1 = x;
    route(200, &wrong, &mut save, 19, "A GULL ANSWERS INSTEAD.")?;
    let mut escape = path;
    escape[5] = (107, b);
    route(130, &escape, &mut save, 12, "THE LAST WALTZ")?;
    if save != expected {
        return Err("failed or cancelled call earned a stamp".into());
    }
    let dance = route(460, &path, &mut save, 22, "THE WHOLE PIER SWAYS")?;
    if let Some(dst) = flag_path(args, "--finale") {
        crate::scene_tiles::publish_capture(&dance, &dst)?;
    }
    stages.push(dance);
    let mut reverse = path;
    for (i, button) in [
        (0, x),
        (2, a),
        (5, x),
        (6, a),
        (7, x),
        (8, a),
        (9, a),
        (10, x),
        (11, a),
        (12, x),
    ] {
        reverse[i].1 = button;
    }
    route(85, &reverse, &mut save, 23, "BO LEADS THE CALL")?;
    route(460, &reverse, &mut save, 22, "THE WHOLE PIER SWAYS")?;
    let mut retry = path[..8].to_vec();
    retry.extend([
        (390, a),
        (406, y),
        (565, x),
        (580, a),
        (595, x),
        (610, x),
        (625, a),
    ]);
    route(650, &retry, &mut save, 22, "THE WHOLE PIER SWAYS")?;
    for (i, stage) in stages.iter().enumerate() {
        if stages[..i]
            .iter()
            .any(|other| stage.rgb[..256 * 98] == other.rgb[..256 * 98])
        {
            return Err("the passengers did not change the harbor".into());
        }
    }
    expected[68..70].copy_from_slice(&[0x57, 0xa8]);
    if save != expected {
        return Err("wrong ensemble souvenir".into());
    }
    let book = route(55, &[], &mut save, 12, "THE LAST WALTZ")?;
    crate::scene_tiles::verify_caption(&book, 26, "STAMPS   N   B   W")?;
    for at in 64..70 {
        let mut torn = save.clone();
        torn[at] = 0xff;
        let page = route(55, &[], &mut torn, 12, "THE LAST WALTZ")?;
        crate::scene_tiles::verify_caption(
            &page,
            26,
            [
                "STAMPS   .   B   W",
                "STAMPS   N   .   W",
                "STAMPS   N   B   .",
            ][(at - 64) / 2],
        )?;
    }
    moon_post(&core, &rom, &save, args)?;
    let (_, audio) = emu::drive_audio_window(&core, &rom, 10, 580, |f| buttons(f, &path), &[])?;
    for (lo, hi) in [(90, 109), (116, 135), (440, 460), (512, 530)] {
        let window = &audio.samples[audio.ends[lo - 10]..audio.ends[hi - 10]];
        if !window.iter().flatten().any(|s| s.unsigned_abs() > 1000) {
            return Err(format!("quiet waltz at {lo}"));
        }
    }
    if let Some(dst) = flag_path(args, "--wav") {
        crate::sound::publish_wav(&audio, &dst)?;
    }
    Ok(format!(
        "The Last Waltz {hash}, both solo crossings, ensemble, wrong answer, cancel, three dance stamps, Moon Post deliveries and twelve torn stamp bytes passed"
    ))
}

pub(super) fn from_receipt(core: &Path, rom: &[u8], receipt: &[u8]) -> Result<(), String> {
    let mut saved = receipt.to_vec();
    let run = emu::drive_battery(
        core,
        rom,
        115,
        |f| match f {
            20..=24 | 83..=88 => 1 << 3,
            65..=70 => 1 << 8,
            _ => 0,
        },
        &mut saved,
    )?;
    let mut expected = receipt.to_vec();
    expected[64..66].copy_from_slice(&[0x4e, 0xb1]);
    if run.wram[0x3740] != 20 || saved != expected || super::boot_page(core, rom, &saved)? != 9 {
        return Err(format!(
            "night crossing did not preserve the receipt, page {}",
            run.wram[0x3740]
        ));
    }
    crate::scene_tiles::verify_caption(
        &emu::crop_black(run.frame.as_ref().ok_or("missing night crossing")?),
        14,
        "NELL GETS THE SEAT",
    )?;
    // Enter with a real corrected destination and a dance stamp. Deliver
    // the whistle, then cold boot the same receipt with both records intact.
    let post = emu::drive_battery(
        core,
        rom,
        175,
        |f| match f {
            20..=24 => 1 << 3,
            65..=67 => SELECT,
            80..=82 | 150..=152 => A,
            95..=97 | 110..=112 | 130..=132 => X,
            _ => 0,
        },
        &mut saved,
    )?;
    expected[70..72].copy_from_slice(&[b'S', !b'S']);
    if post.wram[0x3740] != 33 || saved != expected || super::boot_page(core, rom, &saved)? != 9 {
        return Err("Moon Post lost the East Pier receipt or seal".into());
    }
    Ok(())
}

const SELECT: u16 = 1 << 2;
const A: u16 = 1 << 8;
const X: u16 = 1 << 9;
const Y: u16 = 1 << 1;
const B: u16 = 1;

fn moon_post(core: &Path, rom: &[u8], original: &[u8], args: &[String]) -> Result<(), String> {
    let play = |save: &mut [u8],
                events: &[(u32, u16)],
                field: u32,
                heading: &str|
     -> Result<emu::RgbImage, String> {
        let run = emu::drive_battery(
            core,
            rom,
            field,
            |f| {
                events
                    .iter()
                    .find(|(t, _)| (*t..*t + 3).contains(&f))
                    .map_or(0, |p| p.1)
            },
            save,
        )?;
        let screen = emu::crop_black(run.frame.as_ref().ok_or("missing Moon Post screen")?);
        crate::scene_tiles::verify_caption(&screen, 14, heading)
            .map_err(|e| format!("{heading} at {field}, page {}: {e}", run.wram[0x3740]))?;
        Ok(screen)
    };
    let mut save = original.to_vec();
    let bag = "MOON POST   EAST PIER";
    for (parcel, recipient, heading) in [
        (A, A, "THE CAT TAKES THE BOX."),
        (X, X, "THE SEAL READS THE LABEL."),
        (Y, Y, "THE GULL SIGNS FOR IT."),
    ] {
        play(
            &mut save,
            &[(30, SELECT), (45, parcel), (60, recipient)],
            72,
            heading,
        )?;
    }
    play(&mut save, &[(30, SELECT), (45, A | X)], 60, bag)?;
    let wrong = [(30, SELECT), (45, A), (60, X), (75, A), (90, Y), (102, B)];
    play(&mut save, &wrong, 86, "THE LOCK SNEEZES.")?;
    play(&mut save, &wrong, 122, "THE SILVER WHISTLE")?;
    if save != original {
        return Err("a rejected or cancelled parcel changed the battery".into());
    }
    // Vary the order. Restart between parcels, then verify every stamp
    // and the entire surrounding battery after each native store.
    let mut expected = original.to_vec();
    let mut portraits = Vec::new();
    for (i, key, recipient, call, tag, title) in [
        (2, Y, A, [A, A, X], b'C', "SIGNED WITH A PAW"),
        (0, A, X, [X, X, A], b'S', "SIGNED WITH A WET FLIPPER"),
        (1, X, Y, [A, X, A], b'G', "SIGNED WITH A CHIP"),
    ] {
        let events = [
            (30, SELECT),
            (45, key),
            (60, recipient),
            (75, Y),
            (205, call[0]),
            (220, call[1]),
            (235, call[2]),
            (250, B),
        ];
        for (j, note) in call.iter().enumerate() {
            play(
                &mut save,
                &events,
                87 + 32 * j as u32,
                if *note == A { "HIGH   A" } else { "LOW    X" },
            )?;
        }
        let progress = play(&mut save, &events, 231, "A LOCK WITH TWO BELLS")?;
        crate::scene_tiles::verify_caption(&progress, 22, "..")?;
        if save != expected {
            return Err("unfinished knock filed a delivery".into());
        }
        let view = play(&mut save, &events, 246, title)?;
        portraits.push((i, view));
        expected[70 + 2 * i..72 + 2 * i].copy_from_slice(&[tag, !tag]);
        if save != expected {
            return Err(format!("wrong postmark for {title}"));
        }
        let again = play(&mut save, &[(30, SELECT), (45, key)], 60, title)?;
        if again.rgb != portraits.last().unwrap().1.rgb || save != expected {
            return Err("cold parcel replay changed the delivery".into());
        }
    }
    let finish = play(
        &mut save,
        &[(30, SELECT), (45, X), (60, B)],
        76,
        "THE MIDNIGHT MATINEE",
    )?;
    crate::scene_tiles::verify_caption(&finish, 24, "TAP DANCE ON THE LID.")?;
    for (i, portrait) in &portraits {
        for y in 40..72 {
            let p = y * 256 + 40;
            let q = p + 64 * i;
            if portrait.rgb[p..p + 32] != finish.rgb[q..q + 32] {
                return Err("wrong finale stamp".into());
            }
        }
    }
    if let Some(dst) = flag_path(args, "--moon-capture") {
        crate::scene_tiles::publish_capture(&finish, &dst)?;
    }
    let encore = [(30, SELECT), (45, X), (60, B), (290, Y), (320, B), (340, B)];
    play(&mut save, &encore, 306, "THE MIDNIGHT MATINEE")?;
    play(&mut save, &encore, 330, bag)?;
    play(&mut save, &encore, 360, "THE LAST WALTZ")?;
    // A single uninterrupted run, with no preloaded mail or hint notes.
    // Hold the last B into the first phrase of the tap dance.
    let keys = [SELECT, A, X, X, X, A, B, X, Y, A, X, A, B, Y, A, A, A, X, B];
    let (end, music) = emu::drive_audio_window(
        core,
        rom,
        300,
        300,
        |f| {
            if (300..340).contains(&f) {
                return B;
            }
            if f >= 30 && (f - 30) % 15 < 3 {
                keys.get(((f - 30) / 15) as usize).copied().unwrap_or(0)
            } else {
                0
            }
        },
        &[307, 316, 335],
    )?;
    if end.wram[0x3740] != 36 {
        return Err("held B skipped the show".into());
    }
    let steps: Vec<_> = music
        .views
        .iter()
        .map(|(_, view)| {
            let frame = emu::crop_black(view);
            frame.rgb[80 * 256..88 * 256].to_vec()
        })
        .collect();
    for mouse in 0..6 {
        let x = 48 + 32 * mouse;
        let changed = steps.windows(2).any(|pair| {
            (0..8).any(|y| {
                let start = 256 * y + x;
                pair[0][start..start + 8] != pair[1][start..start + 8]
            })
        });
        if !changed {
            return Err(format!("mouse {mouse} never changed pose"));
        }
    }
    for channel in 0..2 {
        for (lo, hi) in [(5, 34), (80, 100), (142, 180), (189, 201)] {
            if !music.samples[music.ends[lo]..music.ends[hi]]
                .iter()
                .any(|p| p[channel].unsigned_abs() > 500)
            {
                return Err(format!("silent Moon Post bar at {lo} on channel {channel}"));
            }
        }
    }
    if music.samples[music.ends[270]..]
        .iter()
        .flatten()
        .any(|v| v.unsigned_abs() > 3)
    {
        return Err("Moon Post score failed to settle".into());
    }
    if let Some(dst) = flag_path(args, "--moon-wav") {
        crate::sound::publish_wav(&music, &dst)?;
    }
    let open = [(30, SELECT)];
    let stamps = play(&mut save, &open, 45, bag)?;
    let labels = ["A   SILVER WHISTLE", "X   FEATHERED HAT", "Y   TIN DRUM"];
    for (i, (label, mark)) in labels.iter().zip(['S', 'G', 'C']).enumerate() {
        crate::scene_tiles::verify_caption(&stamps, 18 + 2 * i, &format!("{label:<24}{mark}"))?;
    }
    if save != expected {
        return Err("rereading a parcel changed the battery".into());
    }
    for at in 70..76 {
        let mut cut = save.clone();
        cut[at] = 255;
        let cold = play(&mut cut, &open, 45, bag)?;
        let lost = (at - 70) / 2;
        crate::scene_tiles::verify_caption(&cold, 18 + 2 * lost, labels[lost])?;
        let other = [A, X, Y][(lost + 1) % 3];
        play(&mut cut, &[(30, SELECT), (45, other), (60, B)], 76, bag)?;
        if cut[at] != 255 || cut[..at] != save[..at] || cut[at + 1..] != save[at + 1..] {
            return Err(format!("torn Moon Post stamp {at} changed at boot"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_dry_crossing_leaves_an_existing_cartridge_alone() {
        let temp = crate::scratch::Scratch::new("dry-crossing").unwrap();
        let out = temp.path().join("kept.sfc");
        std::fs::write(&out, b"keep").unwrap();
        let args = [
            "ferry-post",
            "--night-crossing",
            "--out",
            out.to_str().unwrap(),
            "--force",
            "--dry-run",
        ]
        .map(str::to_owned);
        super::super::run(&crate::rombuild::repo_root_from_manifest(), &args, false).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"keep");
    }

    #[test]
    fn every_printed_row_fits_the_pier() {
        let text = include_str!("../../../examples/ferry_post/waltz_text.inc");
        for line in text.lines() {
            if let Some((_, quoted)) = line.split_once(".asciiz \"") {
                let label = quoted.strip_suffix('"').unwrap();
                assert!(
                    label.len() <= 28
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b == b' ' || b == b'.'),
                    "{label}"
                );
            }
        }
    }
}
