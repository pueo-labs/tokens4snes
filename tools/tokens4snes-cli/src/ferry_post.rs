//! Ferry Post: one filed route, one corrected destination and one receipt.
use super::*;
#[path = "ferry_art.rs"]
mod art;
#[path = "ferry_long.rs"]
mod long_route;
#[path = "waltz.rs"]
mod waltz;
const MARK: &[u8] = b"FERRY-POST-ASSETS\0";

fn lettering(text: &str) -> Vec<u8> {
    text.bytes()
        .map(|ch| {
            if ch.is_ascii_alphabetic() {
                ch.to_ascii_uppercase()
            } else {
                b' '
            }
        })
        .collect()
}

/// Rows 20, 22, 24 and 26 of the dock, wrapped exactly as the 65816 does:
/// a piece that starts with a space starts a word, a word that would pass
/// column 28 moves to the next row without its space, and a longer run is
/// cut at 28 columns. Copy past the fourth row is not shown.
pub(super) fn radio_lines(pieces: &[String]) -> Vec<String> {
    const WIDTH: usize = 28;
    const ROWS: usize = 4;
    let mut lines = vec![String::new()];
    'pieces: for (i, piece) in pieces.iter().enumerate() {
        let text = piece.as_bytes();
        let Some(&first) = text.first() else {
            continue;
        };
        let mut skip = 0;
        if first == b' ' {
            let column = lines.last().map_or(0, String::len);
            if column > 0 {
                let mut width = text.len();
                for later in &pieces[i + 1..] {
                    match later.as_bytes().first() {
                        None => continue,
                        Some(b' ') => break,
                        Some(_) => width += later.len(),
                    }
                }
                if column + width > WIDTH {
                    if lines.len() == ROWS {
                        break;
                    }
                    lines.push(String::new());
                }
            }
            if lines.last().is_some_and(String::is_empty) {
                skip = 1;
            }
        }
        for &ch in &text[skip..] {
            if lines.last().map_or(0, String::len) == WIDTH {
                if lines.len() == ROWS {
                    break 'pieces;
                }
                lines.push(String::new());
            }
            if let Some(line) = lines.last_mut() {
                line.push(char::from(ch));
            }
        }
    }
    lines.resize(ROWS, String::new());
    lines
}

pub(super) fn radio_pieces(tok: &crate::ref_model::Tokenizer, ids: &[usize]) -> Vec<String> {
    ids.iter()
        .map(|&id| {
            if id == 1 || id == 2 {
                String::new()
            } else {
                String::from_utf8(lettering(&tok.decode(0, id))).unwrap_or_default()
            }
        })
        .collect()
}

pub(super) fn verify_radio_copy(frame: &emu::RgbImage, lines: &[String]) -> Result<(), String> {
    for (row, line) in [20, 22, 24, 26].into_iter().zip(lines) {
        crate::scene_tiles::verify_caption(frame, row, line)?;
    }
    Ok(())
}

// The radio dots after RECEIVING HARBOR RADIO advance one step every 16
// fields while the model runs. Two frames 16 fields apart must differ by
// exactly one step, and nothing else on the row may change.
fn verify_sea_dots(
    core: &Path,
    rom: &[u8],
    battery: &[u8],
    field: u32,
    buttons: impl Fn(u32) -> u16 + Copy,
    page: u8,
) -> Result<[usize; 2], String> {
    let mut seen = [0; 2];
    for (slot, at) in seen.iter_mut().zip([field, field + 16]) {
        let run = emu::drive_battery(core, rom, at, buttons, &mut battery.to_vec())?;
        if run.wram.get(0x3740) != Some(&page) {
            return Err(format!("expected sea page {page} at field {at}"));
        }
        let frame = emu::crop_black(run.frame.as_ref().ok_or("missing sea frame")?);
        *slot = (0..4)
            .find(|&n| {
                let line = format!("RECEIVING HARBOR RADIO{}", ".".repeat(n));
                crate::scene_tiles::verify_caption(&frame, 18, &line).is_ok()
            })
            .ok_or(format!("radio dots missing at field {at}"))?;
    }
    if seen[1] != (seen[0] + 1) % 4 {
        return Err(format!("radio dots did not advance at sea: {seen:?}"));
    }
    Ok(seen)
}

pub(super) fn install(
    repo: &Path,
    rom: &mut [u8],
    tok: &crate::ref_model::Tokenizer,
    long: bool,
) -> Result<(), String> {
    let (mut data, tiles) = art::build();
    data.extend(&tiles);
    let mut strings = Vec::new();
    let offsets: Vec<_> = (0..512)
        .map(|id| {
            let off = strings.len();
            if id != 1 && id != 2 {
                strings.extend(lettering(&tok.decode(0, id)));
            }
            strings.push(0);
            off
        })
        .collect();
    let pattern = format!("TILE_BYTES={}", tiles.len());
    let text = format!("PIECE_BYTES={}", strings.len());
    let mut flags = vec![pattern.as_str(), text.as_str()];
    if long {
        flags.push("FERRY_LONG");
    }
    let mut bank = crate::rombuild::diagnostic(repo, "examples/ferry_post/desk.s", &flags, MARK)?;
    let start = bank
        .windows(MARK.len())
        .position(|v| v == MARK)
        .ok_or("missing ferry artwork")?
        + MARK.len();
    let base = 0x8000 + start + data.len() + 1024;
    for off in offsets {
        data.extend(
            u16::try_from(base + off)
                .map_err(|_| "ferry word crosses bank")?
                .to_le_bytes(),
        );
    }
    data.extend(strings);
    bank.get_mut(start..start + data.len())
        .ok_or("ferry artwork crosses bank")?
        .copy_from_slice(&data);
    let dst = &mut rom[15 * 32768..16 * 32768];
    if dst.iter().any(|&b| b != 0xff) {
        return Err("ferry desk overlaps model".into());
    }
    crate::club::band::install_waltz(&mut bank)?;
    dst.copy_from_slice(&bank);
    rom[0x7fc0..0x7fd5].copy_from_slice(b"FERRY POST           ");
    sfc::fix_lorom_checksum(rom)?;
    Ok(())
}

pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    if args.iter().any(|a| a == "--night-crossing") {
        return waltz::run(repo, args, check);
    }
    let scratch = Scratch::new("ferry-post")?;
    let receipt = convert::convert_stock(
        &repo.join("models/stories260K.bin"),
        &repo.join("models/tok512.bin"),
        scratch.path(),
        false,
        false,
    )?;
    let tok = crate::ref_model::Tokenizer::load(&scratch.path().join("tokenizer.bin"))?;
    let prompt = tok.encode("A", true, false);
    let long = args.iter().any(|a| a == "--long-reply");
    let mode = if long {
        super::saved_replay::Mode::FerryLong
    } else {
        super::saved_replay::Mode::Ferry
    };
    let version = if long { "4/20-choice" } else { "4/6" };
    let identity = sfc::sha256_bytes(
        format!(
            "ferry-post/1;Q9-top2-T16;west-east;A;{version};{};{}",
            receipt.model_sha256, receipt.tok_sha256
        )
        .as_bytes(),
    );
    let pack = layout::from_tables(scratch.path())?;
    let mut rom =
        super::saved_replay::image(repo, scratch.path(), &pack, &tok, &prompt, mode, &identity)?;
    install(repo, &mut rom, &tok, long)?;
    pack.verify_cartridge(&rom, true)?;
    if !check {
        let out = flag_path(args, "--out").unwrap_or_else(|| {
            repo.join(if long {
                "build/ferry-long.sfc"
            } else {
                "build/ferry-post.sfc"
            })
        });
        if out.extension().and_then(|v| v.to_str()) != Some("sfc") {
            return Err("Ferry Post needs a .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            crate::rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!(
            "Ferry Post, stock 512 KiB, 2 KiB SRAM, ROM {}: {}",
            sfc::sha256_hex(&rom),
            out.display()
        ));
    }
    let core = flag_path(args, "--core").ok_or("ferry-check needs --core")?;
    if long {
        return long_route::check(&core, &rom, scratch.path(), &prompt, &tok, args);
    }
    let mut model = IntTransformer::load(scratch.path())?;
    let mut ids = Vec::new();
    let mut inputs = Vec::new();
    let mut state = 0xace1;
    let mut next = 1;
    for pos in 0..6 {
        let id = prompt.get(pos).copied().unwrap_or(next);
        inputs.push(id);
        let logits = model.forward(id, pos);
        if pos + 1 >= prompt.len() {
            (next, state) = model.sample_next(&logits, 2, 16, state, &[], false);
            ids.push(next);
        }
    }
    let expected_lines = radio_lines(&radio_pieces(&tok, &ids));
    let expected_line = expected_lines.join(" / ");
    let cache = model.pack_prefix_kv(6)?;
    let erased = vec![0xff; 2048];
    let mut battery = erased.clone();
    let page =
        |r: &emu::EmuRun, index: u8, lines: &[(usize, &str)]| -> Result<emu::RgbImage, String> {
            if r.wram.get(0x3740) != Some(&index) {
                return Err(format!(
                    "expected ferry page {index}, got {:?} at field {}",
                    r.wram.get(0x3740),
                    r.frames
                ));
            }
            let frame = emu::crop_black(r.frame.as_ref().ok_or("missing harbor frame")?);
            for &(row, line) in lines {
                crate::scene_tiles::verify_caption(&frame, row, line)?;
            }
            Ok(frame)
        };
    let initial = emu::drive_battery(&core, &rom, 20, |_| 0, &mut battery)?;
    page(
        &initial,
        1,
        &[(14, "FERRY POST"), (16, "WEST PIER MAIL BAG")],
    )?;
    if battery != erased {
        return Err("viewing new route changed SRAM".into());
    }
    let collect = |f: u32| {
        if f < 2250 && (10..16).contains(&(f % 40)) {
            1 << 8
        } else {
            0
        }
    };
    let filed = emu::drive_battery(&core, &rom, 2250, collect, &mut battery)?;
    page(
        &filed,
        4,
        &[
            (14, "ROUTE CARD FILED"),
            (16, "CURRENT PIER   EAST"),
            (18, "SAFE TO POWER OFF"),
        ],
    )?;
    let word = |bytes: &[u8], off: usize| u16::from_le_bytes([bytes[off], bytes[off + 1]]);
    if word(&battery, 48) != 0x102
        || word(&battery, 50) != !0x102
        || word(&battery, 52) != 0
        || (0..5).any(|i| word(&battery, 34 + 2 * i) as usize != inputs[i])
        || battery[56..] != erased[56..]
    {
        return Err("filed ferry card differs".into());
    }
    let saved = battery.clone();
    battery_faults(&core, &rom, &saved, &erased)?;
    let backed = emu::drive_battery(
        &core,
        &rom,
        25,
        |f| if (8..15).contains(&f) { 1 } else { 0 },
        &mut battery,
    )?;
    page(&backed, 10, &[(14, "CARD LEFT ON FILE")])?;
    if battery != saved {
        return Err("back changed the ferry filing".into());
    }
    let resume = |f: u32| if (12..18).contains(&f) { 1 << 3 } else { 0 };
    let interrupted = emu::drive_battery(
        &core,
        &rom,
        700,
        |f| {
            if (640..660).contains(&f) {
                1
            } else {
                resume(f)
            }
        },
        &mut battery,
    )?;
    page(
        &interrupted,
        5,
        &[
            (14, "FERRY POST"),
            (16, "SEALED ROUTE CARD   EAST"),
            (18, "START   RESUME MAIL RUN"),
        ],
    )?;
    if battery != saved {
        return Err("inference cancel changed the filing".into());
    }
    let check_dock = |r: &emu::EmuRun| -> Result<emu::RgbImage, String> {
        let w = r.wram_prefix(0x1d000)?;
        verify_cached_positions(w, &cache, 6)?;
        if word(w, 0x33e6) != state
            || ids
                .iter()
                .enumerate()
                .any(|(i, &id)| word(w, 0x1f54 + 2 * i) as usize != id)
        {
            return Err("ferry radio continuation differs".into());
        }
        let frame = page(
            r,
            7,
            &[
                (14, "CHOOSE YOUR PIER"),
                (16, "A   EAST      X   WEST"),
                (18, "RADIO COPY"),
            ],
        )?;
        verify_radio_copy(&frame, &expected_lines)?;
        Ok(frame)
    };
    let dots = verify_sea_dots(&core, &rom, &battery, 1200, resume, 6)?;
    let dock = emu::drive_battery(&core, &rom, 3275, resume, &mut battery)?;
    let visible = check_dock(&dock)?;
    if battery != saved {
        return Err("arrival filed a delivery without confirmation".into());
    }
    let mut original = erased;
    let live = emu::drive_battery(
        &core,
        &rom,
        3575,
        |f| {
            if (2260..2268).contains(&f) {
                1 << 3
            } else {
                collect(f)
            }
        },
        &mut original,
    )?;
    if check_dock(&live)?.rgb != visible.rgb || original != saved {
        return Err("uninterrupted and restored dock differ".into());
    }
    let west = |f| {
        if (3280..3287).contains(&f) {
            1 << 9
        } else {
            resume(f)
        }
    };
    let rejected = emu::drive_battery(&core, &rom, 3300, west, &mut battery)?;
    page(
        &rejected,
        8,
        &[
            (14, "WEST PIER IS CLOSED"),
            (16, "THE MAIL BAG STAYS ABOARD"),
        ],
    )?;
    if word(&rejected.wram, 0x3742) != 1 || battery != saved {
        return Err("revoked pier changed the route".into());
    }
    let complete = emu::drive_battery(
        &core,
        &rom,
        3370,
        |f| {
            if (3310..3317).contains(&f) {
                1
            } else if (3330..3337).contains(&f) || (3350..3357).contains(&f) {
                1 << 8
            } else {
                west(f)
            }
        },
        &mut battery,
    )?;
    let delivered_page = [
        (14, "EAST PIER POST OFFICE"),
        (16, "MAIL DELIVERED"),
        (18, "RECEIPT ON FILE"),
        (20, "VOYAGE COMPLETE"),
        (22, "SAFE TO POWER OFF"),
    ];
    page(&complete, 9, &delivered_page)?;
    if word(&battery, 52) != 0xd17e
        || word(&battery, 54) != word(&battery, 46)
        || battery[..52] != saved[..52]
        || battery[56..] != saved[56..]
    {
        return Err("ferry delivery receipt differs".into());
    }
    let delivered = battery.clone();
    let reboot = emu::drive_battery(&core, &rom, 25, |_| 1 << 8, &mut battery)?;
    page(&reboot, 9, &delivered_page)?;
    if battery != delivered {
        return Err("receiver duplicated a delivery after reset".into());
    }
    waltz::from_receipt(&core, &rom, &delivered)?;
    let mut stale = delivered;
    stale[48..50].copy_from_slice(&0x0101u16.to_le_bytes());
    stale[50..52].copy_from_slice(&(!0x0101u16).to_le_bytes());
    let invalid = emu::drive_battery(&core, &rom, 25, |_| 0, &mut stale)?;
    page(&invalid, 1, &[(16, "WEST PIER MAIL BAG")])?;
    let first_dock =
        emu::drive_battery_until(&core, &rom, (0x3740, 7), 4000, resume, &mut saved.clone())?;
    let mut live_battery = vec![0xff; 2048];
    let first_live_dock = emu::drive_battery_until(
        &core,
        &rom,
        (0x3740, 7),
        4000,
        |f| {
            if (2260..2268).contains(&f) {
                1 << 3
            } else {
                collect(f)
            }
        },
        &mut live_battery,
    )?;
    if let Some(out) = flag_path(args, "--capture") {
        crate::scene_tiles::publish_capture(&visible, &out)?;
    }
    Ok(format!(
        "Ferry Post {} on {}, filed {:?}, radio {ids:?} = {expected_line:?}, 2040 KV bytes; dock ready at fields {} uninterrupted and {} on restart, dock pixels match, radio dots {dots:?} at fields 1200 and 1216, B cancels at sea, stale pier refused, East receipt survived reset; power cuts at all 56 commit bytes and 4 receipt bytes, 64 inverted bytes and 3 random batteries booted a fresh route, the sealed card or the receipt",
        sfc::sha256_hex(&rom),
        core.display(),
        &inputs[..5],
        first_live_dock.frames,
        first_dock.frames
    ))
}

/// Page index the desk shows after a cold boot on `battery` with no input.
fn boot_page(core: &Path, rom: &[u8], battery: &[u8]) -> Result<u8, String> {
    let mut copy = battery.to_vec();
    let run = emu::drive_battery(core, rom, 20, |_| 0, &mut copy)?;
    run.wram.get(0x3740).copied().ok_or_else(|| "ferry desk exposed no page byte".into())
}

/// Byte stores in the order the cartridge commits a route card: the
/// commit word is cleared first and written last, so a power cut at any
/// byte leaves a record the boot check rejects.
fn commit_order(saved: &[u8]) -> Vec<(usize, u8)> {
    let mut words = vec![(0, 0u16), (52, 0)];
    let word = |at: usize| u16::from_le_bytes([saved[at], saved[at + 1]]);
    words.extend([48, 50].map(|at| (at, word(at))));
    words.extend((2..46).step_by(2).map(|at| (at, word(at))));
    words.push((46, word(46)));
    words.push((0, word(0)));
    words
        .into_iter()
        .flat_map(|(at, value)| [(at, value as u8), (at + 1, (value >> 8) as u8)])
        .collect()
}

/// Power cuts at every byte of the route card commit and the delivery
/// receipt, single-byte corruption of the record, and random SRAM. Every
/// boot must land on a defined page: a fresh route (1), the sealed card (5)
/// or the delivery receipt (9), and never resume a damaged record.
fn battery_faults(core: &Path, rom: &[u8], saved: &[u8], erased: &[u8]) -> Result<(), String> {
    const FRESH: u8 = 1;
    const SEALED: u8 = 5;
    const DELIVERED: u8 = 9;
    if boot_page(core, rom, saved)? != SEALED {
        return Err("a complete route card did not boot to the sealed card".into());
    }
    let order = commit_order(saved);
    let mut cut = erased.to_vec();
    for (done, &(at, value)) in order.iter().enumerate() {
        let page = boot_page(core, rom, &cut)?;
        if page != FRESH {
            return Err(format!("power cut after {done} of {} commit bytes booted page {page}", order.len()));
        }
        cut[at] = value;
    }
    if order.len() != 56 {
        return Err(format!("commit order has {} bytes", order.len()));
    }
    if cut[..56] != saved[..56] {
        return Err("commit order does not rebuild the filed record".into());
    }
    // The dock stores the receipt CRC, then the delivered word.
    let crc = [saved[46], saved[47]];
    let receipt = [(54, crc[0]), (55, crc[1]), (52, 0x7e), (53, 0xd1)];
    let mut cut = saved.to_vec();
    for (done, &(at, value)) in receipt.iter().enumerate() {
        let page = boot_page(core, rom, &cut)?;
        if page != SEALED {
            return Err(format!("power cut after {done} of 4 receipt bytes booted page {page}"));
        }
        cut[at] = value;
    }
    if boot_page(core, rom, &cut)? != DELIVERED {
        return Err("a complete receipt did not boot to the delivery page".into());
    }
    for at in 0..64 {
        let mut bad = saved.to_vec();
        bad[at] ^= 0xff;
        let page = boot_page(core, rom, &bad)?;
        let allowed: &[u8] = if at < 52 { &[FRESH] } else { &[SEALED, DELIVERED] };
        if !allowed.contains(&page) {
            return Err(format!("SRAM byte {at} inverted booted page {page}"));
        }
    }
    let mut noise = 0x2545_f491_4f6c_dd1du64;
    for _ in 0..3 {
        let garbage: Vec<u8> = (0..saved.len())
            .map(|_| {
                noise ^= noise << 13;
                noise ^= noise >> 7;
                noise ^= noise << 17;
                noise as u8
            })
            .collect();
        let page = boot_page(core, rom, &garbage)?;
        if page != FRESH {
            return Err(format!("random SRAM booted page {page}"));
        }
    }
    Ok(())
}
