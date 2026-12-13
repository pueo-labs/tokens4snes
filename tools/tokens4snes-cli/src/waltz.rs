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
        crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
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
        "The Last Waltz {hash}, both solo crossings, ensemble, wrong answer, cancel, three stamps and six torn writes passed"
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
    )
}
