//! Low Water Village. A gate choice appends one bit to a four-season year.
//! The inn can only report a choice already present in that ledger.
use crate::{emu, flag_path, ref_model::crc16_ccitt, rombuild, scene_tiles, sfc};
use std::path::Path;
#[path = "low_water_art.rs"]
mod art;

const MARK: &[u8] = b"LOW-WATER-ART\0";
const START: usize = 0x100;
const A: u16 = 256;
const B: u16 = 1;
const X: u16 = 512;
const Y: u16 = 2;
const LEFT: u16 = 64;
const RIGHT: u16 = 128;

fn lines(path: u8) -> [String; 3] {
    let n = path.ilog2() as usize;
    let season = ["SPRING", "SUMMER", "AUTUMN", "WINTER", "YEAR END"][n];
    let mut choices = Vec::new();
    for j in (0..n).rev() {
        choices.push(if path & (1 << j) != 0 { "BOAT" } else { "BEDS" });
    }
    let rumor = match choices.first() {
        None => "WHO WILL YOU HELP IN SPRING",
        Some(&"BOAT") => "IN SPRING THE FERRY SAILED",
        _ => "SPRING SPARED OUR SEED BEDS",
    };
    [
        format!("LOW WATER      {season}"),
        if n == 0 {
            "LOG   NO CHOICES YET".into()
        } else {
            format!("LOG   {}", choices.join(" "))
        },
        rumor.into(),
    ]
}

pub(crate) fn image(repo: &Path, trace: bool) -> Result<Vec<u8>, String> {
    let (mut data, bytes) = art::pack();
    if bytes > 16384 {
        return Err(format!("Low Water patterns exceed VRAM ({bytes})"));
    }
    data.extend([0; 96]);
    for path in 1..32 {
        for text in lines(path) {
            if text.len() > 28 {
                return Err(format!("oversized ledger line {text}"));
            }
            let mut row = [0; 32];
            row[..text.len()].copy_from_slice(text.as_bytes());
            data.extend(row);
        }
    }
    let size = format!("TILE_BYTES={bytes}");
    let mut defs = vec![size.as_str()];
    if trace {
        defs.push("TRACE_STORES=1");
    }
    let mut rom = rombuild::diagnostic(repo, "examples/low_water/village.s", &defs, MARK)?;
    crate::pulse::put(&mut rom[..0x7f90], MARK, &data)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    sfc::BoardProfile::LowWater.verify(&rom)?;
    Ok(rom)
}

pub(crate) fn build(repo: &Path, args: &[String]) -> Result<String, String> {
    let rom = image(repo, false)?;
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/low-water.sfc"));
    if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    if !args.iter().any(|s| s == "--dry-run") {
        rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "Low Water Village, 32 KiB battery LoROM {}",
        sfc::sha256_hex(&rom)
    ))
}

fn offset(epoch: u8) -> usize {
    START + usize::from(epoch & 1 == 0) * 16
}

fn record(epoch: u8, path: u8) -> [u8; 8] {
    let mut row = [b'L', b'W', 1, epoch, path, 0, 0, 0xa5];
    let crc = crc16_ccitt(&row[..5], 0xffff);
    row[5..7].copy_from_slice(&crc.to_le_bytes());
    row
}

fn set(save: &mut [u8], epoch: u8, path: u8) {
    let p = offset(epoch);
    save[p..p + 8].copy_from_slice(&record(epoch, path));
}

fn mount(core: &Path, rom: &[u8], before: &[u8], path: u8, epoch: u8) -> Result<(), String> {
    let mut save = before.to_vec();
    let run = emu::drive_battery(core, rom, 18, |_| 0, &mut save)?;
    if save != before || run.wram[0x20..0x22] != [path, epoch] {
        return Err(format!(
            "Low Water recovered {:?}, expected {path}/{epoch}",
            &run.wram[0x20..0x28]
        ));
    }
    Ok(())
}

fn append(
    core: &Path,
    rom: &[u8],
    trace: &[u8],
    before: &[u8],
    parent: u8,
    epoch: u8,
    next: u8,
) -> Result<Vec<u8>, String> {
    let buttons = |f| match f {
        14..=15 => {
            if next == 1 {
                8
            } else if next & 1 == 1 {
                A
            } else {
                B
            }
        }
        21..=22 => X,
        _ => 0,
    };
    let mut normal = before.to_vec();
    let run = emu::drive_battery(core, rom, 32, buttons, &mut normal)?;
    let serial = epoch.wrapping_add(1);
    let mut expected = before.to_vec();
    set(&mut expected, serial, next);
    if normal != expected || run.wram[0x20..0x22] != [next, serial] {
        return Err(format!(
            "Low Water append {parent} -> {next} got {:?} {:?}",
            &run.wram[0x20..0x30],
            &normal[START..START + 24]
        ));
    }
    let mut observed = before.to_vec();
    let log = emu::drive_battery(core, trace, 32, buttons, &mut observed)?;
    if observed != normal {
        return Err("Low Water trace changed the save".into());
    }
    let mut cut = before.to_vec();
    mount(core, rom, &cut, parent, epoch)?;
    for (i, pair) in log.wram[0x300..0x312].as_chunks::<2>().0.iter().enumerate() {
        let target = offset(serial) + if i == 0 { 7 } else { i - 1 };
        if usize::from(pair[0]) + START != target
            || pair[1] != if i == 0 { 0 } else { expected[target] }
        {
            return Err(format!(
                "Low Water store {} has wrong offset or readback {pair:?}",
                i + 1
            ));
        }
        cut[target] = pair[1];
        let (p, e) = if i == 8 {
            (next, serial)
        } else {
            (parent, epoch)
        };
        mount(core, rom, &cut, p, e)?;
    }
    if cut != normal {
        return Err("incomplete ledger trace".into());
    }
    Ok(normal)
}

// Separate semantic oracle for the text in village.s.
const VOICES: [[[&str; 2]; 5]; 3] = [
    [
        ["MY SON IS ON THE FAR SHORE", "I NEED A LITTLE MORE WATER"],
        ["THE FLOUR IS ON THE BOAT", "I HAVE ONE SACK LEFT"],
        ["OPEN AND THE FERRY FLOATS", "CLOSE TO KEEP THE SOIL SWEET"],
        [
            "I SAVED THESE BEANS FOR YOU",
            "ONE SALT TIDE WILL RUIN THEM",
        ],
        ["BOTH TABLES ARE WAITING", ""],
    ],
    [
        ["WE SAT ON THE MUD ALL NIGHT", "I COULD SEE HIS LAMP"],
        ["I MADE THIN CAKES TODAY", "TRY ONE WITH THE NEW BEANS"],
        ["THE LOCK HELD BACK THE SEA", "THE BOAT LIES IN THE SILT"],
        ["THE FIRST SHOOT IS THROUGH", "WE CAN SHARE THE SEED NOW"],
        ["THE GARDENER SENT BEANS", ""],
    ],
    [
        ["WE GOT ACROSS BEFORE DARK", "HE BROUGHT HIS FIDDLE HOME"],
        ["THE FLOUR CAME IN AT DAWN", "A LOAF FOR EVERY WINDOW"],
        ["THE BOAT CLEARED THE BAR", "SALT GLITTERS ON THE BEDS"],
        ["WHITE CRUST ON EVERY LEAF", "I CAN STILL SAVE THE POTS"],
        ["THE FERRYMAN PLAYS TONIGHT", ""],
    ],
];

fn visit(
    core: &Path,
    rom: &[u8],
    before: &[u8],
    path: u8,
    spot: usize,
) -> Result<emu::RgbImage, String> {
    let dir = if spot < 2 { LEFT } else { RIGHT };
    let distance = spot.abs_diff(2) as u32;
    let mut save = before.to_vec();
    let run = emu::drive_battery(
        core,
        rom,
        22 + distance * 22,
        |f| {
            if (0..distance).any(|i| (14 + i * 22..=15 + i * 22).contains(&f)) {
                dir
            } else {
                0
            }
        },
        &mut save,
    )?;
    let scene = if path == 1 { 0 } else { 1 + (path & 1) };
    let w = &run.wram;
    if save != before
        || w[0x20] != path
        || w[0x22..0x25] != [spot as u8, 0, scene]
        || u16::from_le_bytes([w[0x26], w[0x27]]) != 64 * spot as u16
    {
        return Err(format!(
            "Low Water walk {path}/{spot} got {:?}",
            &w[0x20..0x30]
        ));
    }
    let pic = emu::crop_black(run.frame.as_ref().ok_or("missing village frame")?);
    let [title, log, rumor] = lines(path);
    let [first, second] = VOICES[usize::from(scene)][spot];
    for (row, want) in [
        (1, title.as_str()),
        (3, &log),
        (18, first),
        (20, if spot == 4 { &rumor } else { second }),
    ] {
        let got = scene_tiles::read_caption(&pic, row)?;
        if got != want {
            return Err(format!(
                "village {path}/{spot} row {row}: got {got:?}, wanted {want:?}"
            ));
        }
    }
    Ok(pic)
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("low-water-check needs --core")?;
    let rom = image(repo, false)?;
    let trace = image(repo, true)?;
    let blank = vec![0xff; 2048];
    let mut saves = vec![blank.clone(); 32];
    let mut hashes = vec![vec![String::new(); 5]; 3];
    let mut screens = Vec::new();
    for path in 1u8..32 {
        let n = path.ilog2() as u8;
        let state = usize::from(path);
        if path > 1 {
            saves[state] = append(
                &core,
                &rom,
                &trace,
                &saves[state / 2],
                path / 2,
                n - 1,
                path,
            )?;
        }
        let scene = if state == 1 { 0 } else { 1 + state % 2 };
        for (spot, slot) in hashes[scene].iter_mut().enumerate() {
            let pic = visit(&core, &rom, &saves[state], path, spot)?;
            let pixels: Vec<_> = pic.rgb.iter().flat_map(|p| p.map(|c| c >> 3)).collect();
            let map = sfc::sha256_hex(&pixels[40 * 256 * 3..120 * 256 * 3]);
            if !slot.is_empty() && *slot != map {
                return Err("village landscape disagrees with latest choice".into());
            }
            *slot = map;
            screens.extend(sfc::sha256_bytes(&pixels));
            if path == 5
                && spot == 2
                && let Some(out) = flag_path(args, "--capture")
            {
                scene_tiles::publish_capture(&pic, &out)?;
            }
        }
    }
    for spot in 0..5 {
        if hashes[0][spot] == hashes[1][spot]
            || hashes[0][spot] == hashes[2][spot]
            || hashes[1][spot] == hashes[2][spot]
        {
            return Err(format!("gate did not change map at {spot}"));
        }
    }
    let mut cancelled = blank.clone();
    let run = emu::drive_battery(
        &core,
        &rom,
        36,
        |f| match f {
            14..=15 => A,
            21..=22 => Y,
            27..=28 => X,
            _ => 0,
        },
        &mut cancelled,
    )?;
    if cancelled != blank || run.wram[0x23] != 0 {
        return Err("cancel left a pending decision".into());
    }
    let mut wrap = blank.clone();
    set(&mut wrap, 254, 12);
    set(&mut wrap, 255, 25);
    let mut rolled = append(&core, &rom, &trace, &wrap, 25, 255, 1)?;
    rolled[offset(0) + 5] ^= 1;
    mount(&core, &rom, &rolled, 25, 255)?;
    for invalid in [0, 32, 255] {
        set(&mut rolled, 0, invalid);
        mount(&core, &rom, &rolled, 25, 255)?;
    }
    let digest = sfc::sha256_hex(&screens);
    // Hash 155 ordered, native-size views after truncating channels to
    // console precision. Compare the entire picture, including the harbor.
    if digest != "e75774e8e1d7dd7a46f8fefcae39a698c7de32329dc9b989770b85e0612efc15" {
        return Err(format!("village screen sequence changed: {digest}"));
    }
    Ok(format!(
        "Low Water {}. 31 histories, 155 views, 310 cut boundaries, cancellation, rollover and malformed records. RGB555 {digest}",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_history_names_its_oldest_and_latest_choice() {
        let mut logs = std::collections::BTreeSet::new();
        for p in 1..32 {
            let [title, log, rumor] = lines(p);
            assert!(logs.insert(log.clone()));
            assert!(title.len() <= 28 && log.len() <= 28 && rumor.len() <= 28);
            if p > 1 {
                let words = log.split_whitespace().skip(1).collect::<Vec<_>>();
                assert_eq!(words.len(), p.ilog2() as usize);
                assert_eq!(words.last() == Some(&"BOAT"), p & 1 == 1);
                assert_eq!(words[0] == "BOAT", rumor.contains("FERRY"));
            }
        }
    }
    #[test]
    fn shoreline_fits_and_scene_maps_are_distinct() {
        let (assets, tiles) = art::pack();
        assert!(tiles <= 16384);
        assert_eq!(assets.len(), 64 + tiles + 1536 + 3840);
        let maps = &assets[64 + tiles + 1536..];
        assert_ne!(maps[..1280], maps[1280..2560]);
        assert_ne!(maps[1280..2560], maps[2560..]);
        for pair in maps.as_chunks::<2>().0 {
            assert!(usize::from(u16::from_le_bytes([pair[0], pair[1]])) * 32 < tiles);
        }
    }
}
