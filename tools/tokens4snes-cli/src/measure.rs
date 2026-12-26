//! A Good Measure: a guitarist writes a song in a notebook, then plays it
//! for the neighbors in the backyard. The songwriter is a rule pipeline on
//! the 65816, the band is an SPC700 driver, and both are original. This
//! module builds the cartridge, keeps the Rust reference of the writer, and
//! runs the console bench.
use crate::{flag_path, rombuild, sfc};
use std::fmt::Write as _;
use std::path::Path;
#[path = "measure_art.rs"]
mod art;
#[path = "measure_band.rs"]
pub(crate) mod band;
#[path = "measure_bench.rs"]
mod bench;
#[path = "measure_cadence.rs"]
mod cadence;
#[path = "measure_song.rs"]
pub(crate) mod song;
#[path = "measure_words.rs"]
pub(crate) mod words;

const MARKER: &[u8] = b"TOKENS4SNES-MEASURE-SONGS\0";
const SOURCE: &str = "examples/good_measure/measure.s";
const DRIVER: &str = "src/audio/measure_band.spcasm";
const CONFIG: &str = "cfg/lorom256.cfg";
/// Page code base for a failed check, as in `song::Stage::code`.
const STAGE_FIX: u8 = 16;
/// Line records in the WORDS bank: 28 text bytes, the syllable count, and
/// up to 11 syllable end columns.
const LINE_RECORD: usize = 40;
const LINE_N: usize = 28;
const LINE_ENDS: usize = 29;
/// Characters the panel can print. Glyph tiles follow the blank tile.
const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#m.,'-?!:/[]*";

/// WRAM addresses the bench reads. They match the cartridge's direct page.
pub(super) mod ram {
    pub const EPOCH: usize = 0x06;
    pub const MODE: usize = 0x0a;
    pub const CARD: usize = 0x0c;
    pub const STAGE: usize = 0x10;
    pub const NSTAGES: usize = 0x12;
    pub const BAND_BAR: usize = 0x66;
    pub const STARTED: usize = 0x6c;
    pub const ROOM: usize = 0x70;
    pub const SONGS: usize = 0x8e;
    pub const GUITAR: usize = 0xa0;
    pub const COZY: usize = 0xa4;
    pub const RECIPE: usize = 0x300;
    pub const STAGES: usize = 0x330;
    pub const STAGE_LOG: usize = 0x390;
    pub const SONG: usize = 0x500;
    pub const SCORE_BYTES: usize = super::song::IMAGE_BYTES;
    pub const END: usize = 0xd00;
    pub const STAGE_MODE: u8 = 1;
    pub const YARD_MODE: u8 = 2;
    pub const CLAP_MODE: u8 = 3;
    pub const REST_MODE: u8 = 4;
}

fn bytes(out: &mut String, label: &str, data: &[u8]) {
    let _ = writeln!(out, "{label}:");
    for chunk in data.chunks(16) {
        let row: Vec<String> = chunk.iter().map(|b| format!("${b:02x}")).collect();
        let _ = writeln!(out, "    .byte {}", row.join(","));
    }
}

fn words16(out: &mut String, label: &str, data: &[u16]) {
    let _ = writeln!(out, "{label}:");
    for chunk in data.chunks(8) {
        let row: Vec<String> = chunk.iter().map(|w| format!("${w:04x}")).collect();
        let _ = writeln!(out, "    .word {}", row.join(","));
    }
}

pub(super) fn bgr(c: [u16; 3]) -> u16 {
    c[0] | c[1] << 5 | c[2] << 10
}

fn planar(pixels: &[u8; 64]) -> [u8; 32] {
    let mut t = [0u8; 32];
    for y in 0..8 {
        for x in 0..8 {
            let p = pixels[y * 8 + x];
            let bit = 0x80 >> x;
            for plane in 0..4 {
                if p >> plane & 1 != 0 {
                    t[(plane / 2) * 16 + y * 2 + plane % 2] |= bit;
                }
            }
        }
    }
    t
}

/// The tile set, the two room maps, the picking-hand patches and the
/// character map.
pub(super) struct Tiles {
    pub tiles: Vec<[u8; 32]>,
    /// Six rest maps, room * 3 + guitar, and their picking-hand patches.
    pub maps: Vec<Vec<u16>>,
    pub hands: Vec<Vec<[u16; 3]>>,
    /// Matt's mouth, closed and open, in the same record form.
    pub mouths: Vec<Vec<[u16; 3]>>,
    pub charmap: [u8; 128],
}

/// Audit the actual packed art used by load_tiles, including the tape and font.
pub(super) fn vram_bytes() -> Result<u32, String> {
    use crate::tile_spans::{VramRegion, validate_vram_map};
    let bg = tiles()?.tiles;
    let obj = art::crowd().tiles;
    let bytes = |tiles: &[[u8; 32]]| {
        u32::try_from(std::mem::size_of_val(tiles)).map_err(|_| "tile size overflow".to_owned())
    };
    validate_vram_map(&[
        VramRegion { name: "BG1_MAP", byte_start: 0x0000, byte_len: 2048 },
        VramRegion { name: "BG1_TILES", byte_start: 0x2000, byte_len: bytes(&bg)? },
        VramRegion { name: "OBJ_TILES", byte_start: 0xc000, byte_len: bytes(&obj)? },
    ])
}

pub(super) fn tiles() -> Result<Tiles, String> {
    let mut tiles: Vec<[u8; 32]> = vec![[0; 32]];
    let mut charmap = [0u8; 128];
    for &c in CHARSET {
        let g = art::glyph(c).ok_or_else(|| format!("no glyph for {}", c as char))?;
        let mut px = [0u8; 64];
        for (y, row) in g.iter().enumerate() {
            for x in 0..8 {
                if row & (0x80 >> x) != 0 {
                    px[y * 8 + x] = 1;
                }
            }
        }
        charmap[usize::from(c)] = tiles.len() as u8;
        tiles.push(planar(&px));
    }
    let mut index = std::collections::HashMap::new();
    for (i, t) in tiles.iter().enumerate() {
        index.entry(*t).or_insert(i);
    }
    let mut map_of = |canvas: &art::Canvas| -> Vec<u16> {
        let mut map = Vec::with_capacity(19 * 32);
        for ty in 0..art::HEIGHT / 8 {
            for tx in 0..art::WIDTH / 8 {
                let mut px = [0u8; 64];
                for y in 0..8 {
                    for x in 0..8 {
                        px[y * 8 + x] = canvas.0[(ty * 8 + y) * art::WIDTH + tx * 8 + x];
                    }
                }
                let t = planar(&px);
                let id = *index.entry(t).or_insert_with(|| {
                    tiles.push(t);
                    tiles.len() - 1
                });
                map.push(id as u16);
            }
        }
        map
    };
    // Rooms in the order the cartridge indexes them: room * 3 + guitar.
    let mut rooms = Vec::new();
    for room in [art::studio as fn(bool, art::Guitar, bool) -> art::Canvas, art::yard] {
        for guitar in art::Guitar::ALL {
            rooms.push([
                map_of(&room(false, guitar, false)),
                map_of(&room(true, guitar, false)),
                map_of(&room(false, guitar, true)),
            ]);
        }
    }
    let tape = map_of(&art::tape());
    rooms.push([tape.clone(), tape.clone(), tape]);
    if tiles.len() > 1024 || tiles.len() * 32 > 0x8000 {
        return Err(format!("{} background tiles overflow a bank", tiles.len()));
    }
    // Patch records: map index, rest tile, changed tile.
    let patch = |rest: &[u16], other: &[u16]| {
        rest.iter()
            .zip(other)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (&a, &b))| [i as u16, a, b])
            .collect::<Vec<_>>()
    };
    let hands = rooms.iter().map(|r| patch(&r[0], &r[1])).collect();
    let mouths = rooms.iter().map(|r| patch(&r[0], &r[2])).collect();
    let maps = rooms.into_iter().map(|[rest, _, _]| rest).collect();
    Ok(Tiles { tiles, maps, hands, mouths, charmap })
}

fn line_record(line: &str) -> [u8; LINE_RECORD] {
    let (text, ends) = words::syllables(line);
    let mut rec = [0u8; LINE_RECORD];
    rec[..text.len()].copy_from_slice(text.as_bytes());
    rec[LINE_N] = ends.len() as u8;
    rec[LINE_ENDS..LINE_ENDS + ends.len()].copy_from_slice(&ends);
    rec
}

fn padded(text: &str, width: usize) -> Vec<u8> {
    let mut v = text.as_bytes().to_vec();
    v.resize(width, 0);
    v
}

/// The generated include: sound image, writer tables, words and artwork.
pub(super) fn data(repo: &Path) -> Result<String, String> {
    use song::*;
    let driver = std::fs::read_to_string(repo.join(DRIVER)).map_err(|e| format!("read {DRIVER}: {e}"))?;
    let bank = band::bank(&driver)?;
    let mut s = String::from("; Generated by the A Good Measure builder. Do not edit.\n");
    let split = bank.image.len().min(0x8000);
    let consts: Vec<(&str, usize)> = vec![
        ("SOUND_ONE_BYTES", split),
        ("SOUND_TWO_BYTES", bank.image.len() - split),
        ("SONG_BYTES", IMAGE_BYTES),
        ("SONG_HEADER", HEADER),
        ("PHRASES", PHRASES),
        ("PHRASE_COUNT", PHRASE_COUNT),
        ("LINE_MAP", LINE_MAP),
        ("RECIPE_BYTES", RECIPE_BYTES),
        ("RECIPE_VERSION", usize::from(RECIPE_VERSION)),
        ("R_SOURCE", R_SOURCE),
        ("R_SEED", R_SEED),
        ("R_TOPIC", R_TOPIC),
        ("R_TITLE", R_TITLE),
        ("R_FEEL", R_FEEL),
        ("R_KEY", R_KEY),
        ("R_TEMPO", R_TEMPO),
        ("R_VPROG", R_VPROG),
        ("R_CPROG", R_CPROG),
        ("R_BPROG", R_BPROG),
        ("R_VCON", R_VCON),
        ("R_CCON", R_CCON),
        ("R_BCON", R_BCON),
        ("R_LIFT", R_LIFT),
        ("R_LICK_N", R_LICK_N),
        ("R_LICK_MASK", R_LICK_MASK),
        ("R_LICK", R_LICK),
        ("R_VERSE1", R_VERSE1),
        ("R_VERSE2", R_VERSE2),
        ("R_CHORUS", R_CHORUS),
        ("R_BRIDGE", R_BRIDGE),
        ("R_REVISIONS", R_REVISIONS),
        ("R_LAST_FIX", R_LAST_FIX),
        ("TOP_DEGREE", usize::from(TOP_DEGREE)),
        ("STAGE_FIX", usize::from(STAGE_FIX)),
        ("LINE_N", LINE_N),
        ("LINE_ENDS", LINE_ENDS),
        ("KIND_CHORUS", 2),
        ("KIND_BRIDGE", 3),
        ("CHORUS_RHYTHM_OFFSET", VERSE_RHYTHMS.as_flattened().len()),
        ("TOPIC_COUNT", words::TOPICS.len()),
    ];
    for (name, value) in consts {
        let _ = writeln!(s, "{name} = {value}");
    }
    let _ = writeln!(s, ".segment \"SOUND1\"");
    bytes(&mut s, "sound_one", &bank.image[..split]);
    let _ = writeln!(s, ".segment \"SOUND2\"");
    bytes(&mut s, "sound_two", &bank.image[split..]);

    // Writer tables and words.
    let _ = writeln!(s, ".segment \"WORDS\"");
    let _ = writeln!(s, "words_base:");
    let topics = &words::TOPICS;
    let mut lines = Vec::new();
    let mut topic_lines = Vec::new();
    for t in topics {
        topic_lines.push(lines.len());
        for l in t.lines {
            lines.extend_from_slice(&line_record(l));
        }
    }
    bytes(&mut s, "line_data", &lines);
    let _ = writeln!(s, "topic_lines:");
    for off in topic_lines {
        let _ = writeln!(s, "    .word .loword(line_data)+{off}");
    }
    words16(&mut s, "line_offset", &(0..23).map(|i| (i * LINE_RECORD) as u16).collect::<Vec<_>>());
    bytes(&mut s, "topic_words", &topics.iter().flat_map(|t| padded(t.word, 16)).collect::<Vec<_>>());
    bytes(&mut s, "topic_names", &topics.iter().flat_map(|t| padded(t.name, 32)).collect::<Vec<_>>());
    bytes(
        &mut s,
        "titles",
        &topics.iter().flat_map(|t| t.titles.iter().flat_map(|x| padded(x, 32))).collect::<Vec<_>>(),
    );
    bytes(&mut s, "rhyme_class", &(0..23).map(words::rhyme_class).collect::<Vec<_>>());
    bytes(&mut s, "topic_feels", &topics.iter().flat_map(|t| t.feels).collect::<Vec<_>>());
    bytes(&mut s, "keys", KEYS.as_flattened());
    bytes(&mut s, "tempo_low", &TEMPO.map(|t| t[0]));
    bytes(&mut s, "tempo_span", &TEMPO.map(|t| t[1]));
    bytes(&mut s, "verse_progs", VERSE_PROGS.as_flattened());
    bytes(&mut s, "chorus_progs", CHORUS_PROGS.as_flattened());
    bytes(&mut s, "bridge_progs", &BRIDGE_PROGS);
    words16(&mut s, "lick_rhythms", &LICK_RHYTHMS);
    bytes(&mut s, "lick_topics", LICK_TOPICS.as_flattened());
    bytes(&mut s, "verse_contours", VERSE_CONTOURS.as_flattened());
    bytes(&mut s, "chorus_contours", CHORUS_CONTOURS.as_flattened());
    bytes(&mut s, "bridge_contours", BRIDGE_CONTOURS.as_flattened());
    let mut rhythms = VERSE_RHYTHMS.as_flattened().to_vec();
    rhythms.extend_from_slice(CHORUS_RHYTHMS.as_flattened());
    bytes(&mut s, "rhythms", &rhythms);
    bytes(&mut s, "prog_semi", &PROGRESSIONS.iter().flat_map(|p| p.map(|c| c.0)).collect::<Vec<_>>());
    bytes(&mut s, "prog_minor", &PROGRESSIONS.iter().flat_map(|p| p.map(|c| c.1)).collect::<Vec<_>>());
    bytes(&mut s, "mod12", &(0..64).map(|i| (i % 12) as u8).collect::<Vec<_>>());
    bytes(&mut s, "penta", &PENTA);
    let mut near = Vec::new();
    for id in 0..24u8 {
        let mask = chord_tones(Chord(id % 12, id / 12));
        for d in 0..=TOP_DEGREE {
            near.push(nearest(mask, d));
        }
    }
    bytes(&mut s, "nearest", &near);
    bytes(&mut s, "bit8", &[1, 2, 4, 8, 16, 32, 64, 128]);
    words16(&mut s, "bit16", &(0..16).map(|i| 1u16 << i).collect::<Vec<_>>());
    bytes(&mut s, "stagger", &STAGGER);
    let plans: Vec<Vec<[u8; 4]>> = (0..3).map(plan).collect();
    bytes(&mut s, "plan_bars", &plans.iter().map(|p| p.len() as u8).collect::<Vec<_>>());
    let mut starts = Vec::new();
    let mut flat = Vec::new();
    for p in &plans {
        starts.push(flat.len() as u16);
        flat.extend(p.iter().flatten());
    }
    words16(&mut s, "plan_start", &starts);
    bytes(&mut s, "plan_data", &flat);
    bytes(&mut s, "phrase_plan", phrase_plan().as_flattened());
    let checks: [[u8; 5]; 4] = [
        [1, (R_VERSE1 + 1) as u8, (R_VERSE1 + 3) as u8, 4, 10],
        [2, (R_VERSE2 + 1) as u8, (R_VERSE2 + 3) as u8, 4, 10],
        [3, R_CHORUS as u8, (R_CHORUS + 2) as u8, 12, 16],
        [4, R_BRIDGE as u8, (R_BRIDGE + 1) as u8, 16, 20],
    ];
    bytes(&mut s, "rhyme_checks", checks.as_flattened());
    let names: Vec<u8> = NOTE_NAMES
        .iter()
        .flat_map(|n| {
            let mut v = n.as_bytes().to_vec();
            v.resize(2, b' ');
            v
        })
        .collect();
    bytes(&mut s, "note_names", &names);

    // Artwork.
    let t = tiles()?;
    let _ = writeln!(s, ".segment \"TILES\"");
    let _ = writeln!(s, "BG_TILE_BYTES = {}", t.tiles.len() * 32);
    bytes(&mut s, "bg_tiles", t.tiles.as_flattened());
    let _ = writeln!(s, ".segment \"ART\"");
    let _ = writeln!(s, "hand_bank_base := $050000");
    bytes(&mut s, "charmap", &t.charmap);
    for (i, map) in t.maps.iter().enumerate() {
        words16(&mut s, &format!("room_map_{i}"), map);
    }
    words16(&mut s, "studio_colors", &art::STUDIO_RGB.map(bgr));
    words16(&mut s, "yard_colors", &art::YARD_RGB.map(bgr));
    for (name, lists) in [("room_hand", &t.hands), ("room_mouth", &t.mouths)] {
        for (i, list) in lists.iter().enumerate() {
            let mut flat: Vec<u16> = list.iter().flatten().copied().collect();
            flat.push(0xffff);
            words16(&mut s, &format!("{name}_{i}"), &flat);
        }
    }
    let _ = writeln!(s, "room_maps:");
    for i in 0..t.maps.len() {
        let _ = writeln!(s, "    .word room_map_{i} & $ffff");
    }
    let _ = writeln!(s, "room_hands:");
    for i in 0..t.hands.len() {
        let _ = writeln!(s, "    .word room_hand_{i} & $ffff");
    }
    let _ = writeln!(s, "room_mouths:");
    for i in 0..t.mouths.len() {
        let _ = writeln!(s, "    .word room_mouth_{i} & $ffff");
    }
    let mut text = Vec::new();
    for ink in TEXT_INKS {
        let mut pal = [0u16; 16];
        pal[1] = bgr(ink);
        text.extend(pal);
    }
    words16(&mut s, "text_colors_data", &text);
    let crowd = art::crowd();
    let _ = writeln!(s, "OBJ_TILE_BYTES = {}", crowd.tiles.len() * 32);
    let _ = writeln!(s, "PERSON_COUNT = {}", crowd.people.len());
    bytes(&mut s, "obj_tiles", crowd.tiles.as_flattened());
    words16(&mut s, "obj_colors", &crowd.palettes.iter().flat_map(|p| p.map(bgr)).collect::<Vec<_>>());
    let mut people = Vec::new();
    for p in &crowd.people {
        let x = u8::try_from(p.x).map_err(|_| "person off screen")?;
        let y = u8::try_from(p.y).map_err(|_| "person off screen")?;
        people.extend([x, y, p.palette, u8::from(p.flip)]);
        for pose in p.poses {
            for tile in pose {
                people.extend(tile.to_le_bytes());
            }
        }
    }
    bytes(&mut s, "people", &people);
    Ok(s)
}

/// Cream ink, gold for sung words and fixes, dusk for the next line.
pub(super) const TEXT_INKS: [[u16; 3]; 3] = [[28, 26, 20], [31, 24, 8], [18, 17, 23]];

pub(super) fn image(repo: &Path) -> Result<Vec<u8>, String> {
    image_with_defines(repo, &[])
}

pub(crate) fn image_with_defines(repo: &Path, defines: &[&str]) -> Result<Vec<u8>, String> {
    let include = data(repo)?;
    let rom = rombuild::diagnostic_layout(repo, SOURCE, defines, MARKER, Some(("measure_data.inc", &include)), CONFIG)?;
    if rom.len() != 0x40000 {
        return Err(format!("A Good Measure links to {} bytes, not 256 KiB", rom.len()));
    }
    Ok(rom)
}

pub(crate) fn run(repo: &Path, args: &[String], bench: bool) -> Result<String, String> {
    if args.iter().any(|a| a == "--composition") {
        return cadence::run(repo, args, bench);
    }
    let rom = image(repo)?;
    let hash = sfc::sha256_hex(&rom);
    if !bench {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/good-measure.sfc"));
        if out.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|s| s == "--dry-run") {
            rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
        }
        return Ok(format!("A Good Measure, 256 KiB LoROM {hash}"));
    }
    let core = flag_path(args, "--core").ok_or("measure requires --core")?;
    bench::run(repo, args, &rom, &core).map(|report| format!("A Good Measure {hash}, {report}"))
}
