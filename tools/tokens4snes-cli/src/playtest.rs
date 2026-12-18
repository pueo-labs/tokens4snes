//! Build every player-facing cartridge into one folder for a hardware playtest.
//!
//! Each image is built by the same builder as `build`, then checked with the
//! generic preflight and, where one exists, its game board profile. The kit
//! writes a manifest with the board settings a flash cartridge needs and a
//! SHA-256 list, so a playtest note can name the exact image it describes.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::sfc::{self, BoardProfile, MidnightBoard};
mod verify;
pub(crate) use verify::verify;

/// How a cartridge is produced.
#[derive(Clone, Copy)]
enum Verb {
    /// `build` with these arguments after `--target`.
    Build(&'static [&'static str]),
    /// `ferry-post` with these arguments.
    FerryPost(&'static [&'static str]),
    /// `voice-duration --listen --fixture`.
    KanaListening,
}

#[derive(Clone, Copy)]
struct Cart {
    file: &'static str,
    game: &'static str,
    edition: &'static str,
    verb: Verb,
    /// Needs the pinned checkpoint and tokenizer in `models/`.
    model: bool,
    profile: Option<BoardProfile>,
    /// Section anchor in docs/playtest.md.
    guide: &'static str,
}

const fn build(
    file: &'static str,
    game: &'static str,
    edition: &'static str,
    args: &'static [&'static str],
    model: bool,
    profile: Option<BoardProfile>,
    guide: &'static str,
) -> Cart {
    Cart { file, game, edition, verb: Verb::Build(args), model, profile, guide }
}

const TAPE: Option<BoardProfile> = Some(BoardProfile::Midnight(MidnightBoard::Tape));
const LIVE: Option<BoardProfile> = Some(BoardProfile::Midnight(MidnightBoard::Live));
const FAST: Option<BoardProfile> = Some(BoardProfile::Midnight(MidnightBoard::FastLive));
const PICTURE: Option<BoardProfile> = Some(BoardProfile::PostcardHarbor);
const STAGE: Option<BoardProfile> = Some(BoardProfile::VanishingAct);
const MUSEUM: Option<BoardProfile> = Some(BoardProfile::Museum);
const TURTLE: Option<BoardProfile> = Some(BoardProfile::Turtle);
const CLUB: Option<BoardProfile> = Some(BoardProfile::Intermission);
const HIROM4M: Option<BoardProfile> = Some(BoardProfile::HiRom4M);

/// Every playable cartridge, authored editions first within each game.
const CARTS: &[Cart] = &[
    build("01-midnight-signal-en.sfc", "Super Midnight Signal", "authored, English", &["midnight"], false, TAPE, "super-midnight-signal"),
    build("02-midnight-signal-ja.sfc", "Super Midnight Signal", "authored, Japanese", &["midnight", "--language", "ja"], false, TAPE, "super-midnight-signal"),
    build("03-midnight-signal-live-en.sfc", "Super Midnight Signal", "live receiver, SlowROM", &["midnight", "--model-on"], true, LIVE, "super-midnight-signal"),
    build("04-midnight-signal-live-en-fast.sfc", "Super Midnight Signal", "live receiver, FastROM", &["midnight", "--model-on", "--fastrom"], true, FAST, "super-midnight-signal"),
    build("05-midnight-signal-live-ja.sfc", "Super Midnight Signal", "live receiver, Japanese", &["midnight", "--model-on", "--language", "ja"], true, LIVE, "super-midnight-signal"),
    build("06-notice-board.sfc", "Village Notice Board", "authored", &["notice-board"], false, None, "village-notice-board"),
    build("07-notice-board-live.sfc", "Village Notice Board", "live rumor", &["notice-board", "--model-on"], true, None, "village-notice-board"),
    build("08-ferry-chest.sfc", "The Ferry Chest", "authored", &["museum"], false, MUSEUM, "the-ferry-chest"),
    build("09-ferry-chest-live.sfc", "The Ferry Chest", "live curator, FastROM", &["museum", "--model-on"], true, MUSEUM, "the-ferry-chest"),
    build("10-comet-dispatch.sfc", "Super Comet Dispatch", "authored", &["comet-dispatch"], false, None, "super-comet-dispatch"),
    build("11-comet-dispatch-live.sfc", "Super Comet Dispatch", "live receiver", &["comet-dispatch", "--model-on"], true, None, "super-comet-dispatch"),
    build("12-turtle.sfc", "Super TURTLE", "authored", &["turtle"], false, TURTLE, "super-turtle"),
    build("13-turtle-live.sfc", "Super TURTLE", "live thought", &["turtle", "--model-on"], true, TURTLE, "super-turtle"),
    build("14-intermission-club.sfc", "Intermission Club", "authored", &["intermission-club"], false, CLUB, "intermission-club"),
    build("15-intermission-club-live.sfc", "Intermission Club", "live callbacks", &["intermission-club", "--model-on"], true, CLUB, "intermission-club"),
    build("16-intermission-club-long.sfc", "Intermission Club", "live five-piece set", &["intermission-club", "--model-on", "--long-set"], true, CLUB, "intermission-club"),
    build("17-vanishing-act-learned.sfc", "The Vanishing Act", "learned volunteer", &["vanishing-act", "--volunteer", "learned"], false, STAGE, "the-vanishing-act"),
    build("18-vanishing-act-attentive.sfc", "The Vanishing Act", "attentive volunteer", &["vanishing-act", "--volunteer", "attentive"], false, STAGE, "the-vanishing-act"),
    build("19-vanishing-act-distracted.sfc", "The Vanishing Act", "distracted volunteer", &["vanishing-act", "--volunteer", "distracted"], false, STAGE, "the-vanishing-act"),
    build("20-picture-letters.sfc", "Postcard Harbor", "a little sailboat", &["picture", "--prompt", "a little sailboat"], false, PICTURE, "postcard-harbor"),
    build("21-picture-letters-turntable.sfc", "Postcard Harbor", "Mode 7 turntable", &["picture", "--prompt", "a little sailboat", "--turntable"], false, PICTURE, "postcard-harbor"),
    build("22-pulse-deck.sfc", "Super Pulse Deck", "four voices", &["pulse-deck"], false, None, "super-pulse-deck"),
    build("23-pulse-deck-echo.sfc", "Super Pulse Deck", "glass echo", &["pulse-deck", "--echo"], false, None, "super-pulse-deck"),
    build("24-afterimage-sessions.sfc", "Afterimage Sessions", "authored set", &["afterimage-sessions"], false, None, "afterimage-sessions"),
    build("25-good-measure.sfc", "A Good Measure", "rule songwriter and backyard set", &["good-measure"], false, None, "a-good-measure"),
    build("26-good-measure-composition.sfc", "A Good Measure", "learned bass audition", &["good-measure", "--composition"], false, None, "a-good-measure"),
    build("27-terminal.sfc", "Super story terminal", "eleven positions, SlowROM", &["terminal"], true, None, "super-story-terminal"),
    build("28-terminal-fast.sfc", "Super story terminal", "eleven positions, FastROM", &["terminal", "--fastrom"], true, None, "super-story-terminal"),
    build("29-terminal-256-fast.sfc", "Super story terminal", "256 positions, FastROM", &["terminal", "--count", "256", "--fastrom"], true, None, "super-story-terminal"),
    build("30-action-desk.sfc", "Action Desk", "free orders", &["action-desk"], true, None, "action-desk-and-station-shift"),
    build("31-station-shift.sfc", "Action Desk", "Station Shift, indexed", &["action-desk", "--station-policy", "indexed"], true, None, "action-desk-and-station-shift"),
    Cart { file: "32-ferry-post.sfc", game: "Ferry Post", edition: "eight-token radio", verb: Verb::FerryPost(&[]), model: true, profile: None, guide: "ferry-post" },
    Cart { file: "33-ferry-post-long.sfc", game: "Ferry Post", edition: "sixteen-token radio", verb: Verb::FerryPost(&["--long-reply"]), model: true, profile: None, guide: "ferry-post" },
    build("34-voice-workshop.sfc", "Voice Workshop", "typed phrases", &["voice-workshop"], false, None, "voice-workshop"),
    build("35-signal-voice.sfc", "Signal Voice", "speaking portrait", &["signal-voice"], false, None, "signal-voice"),
    Cart { file: "36-kana-listening.sfc", game: "Kana listening", edition: "two timing policies", verb: Verb::KanaListening, model: false, profile: None, guide: "kana-listening" },
    build("37-station-sound.sfc", "Station sound", "stereo diagnostic", &["station-sound"], false, None, "station-sound-diagnostic"),
    build("38-scene-composer.sfc", "Scene Composer", "eight captions", &["scene-composer"], false, None, "scene-composer"),
    Cart { file: "39-last-waltz.sfc", game: "The Last Waltz", edition: "Ferry Post night crossing", verb: Verb::FerryPost(&["--night-crossing"]), model: false, profile: None, guide: "the-last-waltz" },
    build("40-pulse-deck-jam.sfc", "Super Pulse Deck", "six-voice duet", &["pulse-deck", "--jam"], false, None, "super-pulse-deck"),
    build("41-night-bus.sfc", "Night Bus", "three electronic records", &["night-bus"], false, None, "night-bus"),
    build("42-runes-desk.sfc", "Rune's Desk", "47 positions, FastROM, guided openings", &["terminal", "--count", "47", "--fastrom"], true, None, "super-story-terminal"),
];

/// Extended Wave 14-19 catalog (plain LoROM and 4 MiB FastROM HiROM, opted in with `--extended`).
const EXTENDED_CARTS: &[Cart] = &[
    build("43-parlor-sketch.sfc", "Parlor Sketch", "4 MiB HiROM", &["parlor-sketch"], false, HIROM4M, "parlor-sketch"),
    build("44-woodshed.sfc", "Woodshed", "4 MiB HiROM trio", &["woodshed"], false, HIROM4M, "woodshed"),
    build("45-singing-telegram.sfc", "Singing Telegram", "4 MiB HiROM", &["singing-telegram"], false, HIROM4M, "singing-telegram"),
    build("46-jackdaw.sfc", "Jackdaw", "4 MiB HiROM Tsetlin learner", &["jackdaw"], false, HIROM4M, "jackdaw"),
    build("47-riposte.sfc", "Riposte", "4 MiB HiROM fencing salle", &["riposte"], false, HIROM4M, "riposte"),
    build("48-agent-studio.sfc", "Super Agent Studio", "32 KiB LoROM", &["agent-studio"], false, None, "super-agent-studio"),
    build("49-lantern-quiz.sfc", "Lantern Quiz", "4 MiB HiROM", &["lantern-quiz"], false, HIROM4M, "lantern-quiz"),
    build("50-copy-desk.sfc", "Copy Desk", "4 MiB HiROM", &["copy-desk"], false, HIROM4M, "copy-desk"),
    build("51-harbor-almanac.sfc", "Harbor Almanac", "4 MiB HiROM", &["harbor-almanac"], false, HIROM4M, "harbor-almanac"),
    build("52-midnight-desk.sfc", "Super Midnight Desk", "32 KiB LoROM", &["midnight-desk"], false, None, "super-midnight-desk"),
    build("53-morning-ferry.sfc", "Morning Ferry", "4 MiB HiROM", &["morning-ferry"], false, HIROM4M, "morning-ferry"),
    build("54-night-school.sfc", "Night School", "4 MiB HiROM", &["night-school"], false, HIROM4M, "night-school"),
    build("55-fair-copy.sfc", "Fair Copy", "4 MiB HiROM", &["fair-copy"], false, HIROM4M, "fair-copy"),
    build("56-night-line.sfc", "Night Line", "4 MiB HiROM", &["night-line"], false, HIROM4M, "night-line"),
    build("57-sealed-storybook.sfc", "The Sealed Storybook", "4 MiB HiROM", &["sealed-storybook"], false, HIROM4M, "the-sealed-storybook"),
    build("58-signal-watch.sfc", "Signal Watch", "32 KiB LoROM", &["signal-watch"], false, None, "signal-watch"),
    build("59-bell-below.sfc", "The Bell Below", "32 KiB LoROM", &["bell-below"], false, None, "the-bell-below"),
    build("60-idea-machine.sfc", "Idea Machine", "32 KiB LoROM", &["idea-machine"], false, None, "idea-machine"),
    build("61-bindery.sfc", "Bindery", "4 MiB HiROM sound-novel maker", &["bindery"], false, HIROM4M, "bindery"),
    build("62-low-water.sfc", "Low Water", "32 KiB LoROM with 2 KiB battery", &["low-water"], false, Some(BoardProfile::LowWater), "low-water"),
];

fn selected_carts(extended: bool) -> Vec<Cart> {
    let mut out = CARTS.to_vec();
    if extended {
        out.extend_from_slice(EXTENDED_CARTS);
    }
    out
}

struct Built {
    cart: Cart,
    sha256: String,
    bytes: usize,
    fastrom: bool,
    sram: usize,
    title: String,
    board: Option<String>,
}

fn has_models(repo: &Path) -> bool {
    ["models/stories260K.bin", "models/tok512.bin"].iter().all(|p| repo.join(p).is_file())
}

pub(crate) fn cold_boot_editions(repo: &Path, core: &Path, include_live: bool) -> Result<Vec<(String, String, u32)>, String> {
    let dir = crate::scratch::Scratch::new("boot-editions")?;
    let mut rows = Vec::new();
    for cart in CARTS {
        if cart.model && (!include_live || !has_models(repo)) {
            continue;
        }
        let path = dir.path().join(cart.file);
        produce(repo, cart, &path)?;
        let rom = crate::read_capped(&path, sfc::MAX_ROM)?;
        let (first, _) = crate::emu::probe_cold_boot(core, &rom, None, 240, |_| 0)?;
        let field = first.ok_or_else(|| format!("{} produced no visible picture within 240 fields", cart.file))?;
        rows.push((cart.file.to_string(), format!("{} ({})", cart.game, cart.edition), field));
    }
    Ok(rows)
}

fn produce(repo: &Path, cart: &Cart, out: &Path) -> Result<String, String> {
    let out = out.to_str().ok_or("output path is not UTF-8")?.to_owned();
    let tail = |verb: &str, rest: &[&str]| -> Vec<String> {
        let mut v = vec![verb.to_owned()];
        v.extend(rest.iter().map(|s| (*s).to_owned()));
        v.extend(["--out".to_owned(), out.clone(), "--force".to_owned()]);
        v
    };
    match cart.verb {
        Verb::Build(args) => {
            let mut v = vec!["--target"];
            v.extend_from_slice(args);
            crate::build_target(repo, &tail("build", &v))
        }
        Verb::FerryPost(args) => crate::projection::ferry_post::run(repo, &tail("ferry-post", args), false),
        Verb::KanaListening => crate::voice_duration::study(repo, &tail("voice-duration", &["--listen", "--fixture"])),
    }
}

fn check(cart: Cart, path: &Path) -> Result<Built, String> {
    let rom = crate::read_capped(path, sfc::MAX_ROM)?;
    let report = sfc::inspect(&rom)?;
    sfc::preflight(&rom)?;
    let board = cart.profile.map(|p| p.verify(&rom)).transpose()?;
    let sram = if report.ram_size_byte == 0 { 0 } else { 1024usize << report.ram_size_byte };
    Ok(Built {
        cart,
        sha256: sfc::sha256_hex(&rom),
        bytes: rom.len(),
        fastrom: report.fastrom,
        sram,
        title: report.title,
        board,
    })
}

fn kib(n: usize) -> String {
    if n == 0 { "none".into() } else { format!("{} KiB", n / 1024) }
}

fn checksums(built: &[Built]) -> String {
    built.iter().map(|b| format!("{}  {}\n", b.sha256, b.cart.file)).collect()
}

const GUIDE: &str = include_str!("../../../docs/playtest.md");

fn manifest(built: &[Built], skipped: &[Cart], extended: bool) -> String {
    let mut m = String::from("# Tokens4SNES playtest kit\n\n");
    if extended {
        m.push_str("Images use plain LoROM or 4 MiB FastROM HiROM (build individual targets with --exhirom for 6 MiB ExHiROM, D24). [Before you start](#before-you-start) | [Feedback form](#feedback-form) | [SHA-256](#sha-256)\n\n");
    } else {
        m.push_str("Every image is plain LoROM. [Before you start](#before-you-start) | [Feedback form](#feedback-form) | [SHA-256](#sha-256)\n\n");
    }
    m.push_str("| File | Game | Edition | External checkpoint | Speed | ROM | Battery SRAM | Header title | Guide |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for b in built {
        let _ = writeln!(
            m,
            "| `{}` | {} | {} | {} | {} | {} | {} | `{}` | [Controls](#{}) |",
            b.cart.file,
            b.cart.game,
            b.cart.edition,
            if b.cart.model { "live" } else { "none" },
            if b.fastrom { "FastROM" } else { "SlowROM" },
            kib(b.bytes),
            kib(b.sram),
            b.title,
            b.cart.guide,
        );
    }
    if !skipped.is_empty() {
        m.push_str("\nLive editions omitted from this kit:\n\n");
        for c in skipped {
            let _ = writeln!(m, "- `{}`: {}, {}", c.file, c.game, c.edition);
        }
    }
    m.push_str("\n## Board checks\n\n");
    for b in built {
        if let Some(board) = &b.board {
            let _ = writeln!(m, "- `{}`: {}", b.cart.file, board);
        }
    }
    m.push_str("\n## SHA-256\n\nQuote the hash with each note so it can be matched to the exact image.\n\n");
    for b in built {
        let _ = writeln!(m, "- `{}` `{}`", b.sha256, b.cart.file);
    }
    // Keep one copy of each game's directions even when it spans several editions.
    for section in GUIDE.split("\n## ").skip(1) {
        let heading = section.lines().next().unwrap_or_default();
        let anchor = heading.to_ascii_lowercase().replace(' ', "-");
        if matches!(heading, "Before you start" | "Feedback form")
            || built.iter().any(|b| b.cart.guide == anchor)
        {
            let _ = writeln!(m, "\n## {}", section.trim_end());
        }
    }
    m
}

/// `playtest-kit [--out-dir <dir>] [--authored-only] [--extended] [--force]`
pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let dir = if args.iter().any(|a| a == "--out-dir") {
        crate::flag_path(args, "--out-dir").ok_or("missing --out-dir path")?
    } else { repo.join("build/playtest") };
    let force = args.iter().any(|a| a == "--force");
    let authored_only = args.iter().any(|a| a == "--authored-only");
    let extended = args.iter().any(|a| a == "--extended");
    let carts = selected_carts(extended);
    let mut previous = Vec::new();
    if dir.exists() {
        let meta = fs::symlink_metadata(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !meta.is_dir() {
            return Err(format!("{} exists and is not a directory", dir.display()));
        }
        let occupied = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.next().is_some();
        if occupied && !force {
            return Err(format!("{} is not empty; pass --force to replace the kit", dir.display()));
        }
        if occupied {
            // Remove only what an earlier kit wrote, and only after every
            // entry has been checked. Anything else stops the run untouched.
            for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let path = entry.map_err(|e| e.to_string())?.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
                let known = name == "MANIFEST.md"
                    || name == "SHA256SUMS"
                    || CARTS.iter().any(|c| c.file == name)
                    || EXTENDED_CARTS.iter().any(|c| c.file == name);
                if !known || !fs::symlink_metadata(&path).map_err(|e| e.to_string())?.is_file() {
                    return Err(format!("{} holds {name}, which the kit did not write; remove it first", dir.display()));
                }
                previous.push(name);
            }
        }
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Preserve the previous kit on build, preflight or manifest failures.
    let staging = crate::scratch::Scratch::in_dir(&dir, "kit")?;
    let models = has_models(repo) && !authored_only;
    let mut built = Vec::new();
    let mut skipped = Vec::new();
    let mut lines = Vec::new();
    for cart in &carts {
        if cart.model && !models {
            skipped.push(*cart);
            continue;
        }
        let path = staging.path().join(cart.file);
        produce(repo, cart, &path).map_err(|e| format!("{}: {e}", cart.file))?;
        let b = check(*cart, &path).map_err(|e| format!("{}: {e}", cart.file))?;
        lines.push(format!("{} {} {}", &b.sha256[..16], b.cart.file, if b.fastrom { "FastROM" } else { "SlowROM" }));
        built.push(b);
    }
    let sums = checksums(&built);
    crate::rombuild::publish_file(&staging.path().join("SHA256SUMS"), sums.as_bytes(), true)?;
    crate::rombuild::publish_file(&staging.path().join("MANIFEST.md"), manifest(&built, &skipped, extended).as_bytes(), true)?;
    // Publish complete files on the same filesystem. Write the checksums last.
    for name in built.iter().map(|b| b.cart.file).chain(["MANIFEST.md", "SHA256SUMS"]) {
        fs::rename(staging.path().join(name), dir.join(name)).map_err(|e| format!("publish {name}: {e}"))?;
    }
    for name in previous {
        if !built.iter().any(|b| b.cart.file == name) && name != "MANIFEST.md" && name != "SHA256SUMS" {
            fs::remove_file(dir.join(&name)).map_err(|e| format!("remove omitted {name}: {e}"))?;
        }
    }
    let mut summary = format!(
        "playtest kit: {} cartridges built and checked in {}",
        built.len(),
        dir.display()
    );
    if !skipped.is_empty() {
        let _ = write!(summary, "; {} live editions omitted", skipped.len());
    }
    for l in lines {
        summary.push('\n');
        summary.push_str(&l);
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_manifest_has_one_section_per_included_game() {
        let built: Vec<_> = CARTS.iter().filter(|c| !c.model).map(|&cart| Built {
            cart, sha256: "a".repeat(64), bytes: 32768, fastrom: false,
            sram: 0, title: "TEST".into(), board: None,
        }).collect();
        assert_eq!(built.len(), 25);
        let doc = manifest(&built, &[], false);
        assert_eq!(doc.matches("## Postcard Harbor\n").count(), 1);
        assert_eq!(doc.matches("[Controls](#postcard-harbor)").count(), 2);
        assert!(!doc.contains("## Super story terminal\n"));
        assert!(doc.contains("## Feedback form\n"));
        for b in built {
            assert!(doc.lines().any(|line| line.strip_prefix("## ").is_some_and(|s|
                s.to_ascii_lowercase().replace(' ', "-") == b.cart.guide)), "{}", b.cart.file);
        }
        let ext_built: Vec<_> = selected_carts(true).into_iter().filter(|c| !c.model).map(|cart| Built {
            cart, sha256: "b".repeat(64), bytes: 32768, fastrom: true,
            sram: 0, title: "EXT".into(), board: None,
        }).collect();
        assert_eq!(ext_built.len(), 45);
        assert_eq!(selected_carts(true).len(), 62);
        let ext_doc = manifest(&ext_built, &[], true);
        assert!(ext_doc.contains("## The Bell Below\n"));
        assert!(ext_doc.contains("## Bindery\n"));
        assert_eq!(ext_doc.matches("## Low Water\n").count(), 1);
        assert!(ext_doc.contains("[Controls](#low-water)"));
    }

    #[test]
    fn failed_rebuild_keeps_the_existing_kit() {
        let scratch = crate::scratch::Scratch::new("kit-rebuild").unwrap();
        let dir = scratch.path().join("kit");
        fs::create_dir(&dir).unwrap();
        let image = dir.join(CARTS[0].file);
        fs::write(&image, b"previous image").unwrap();
        let args = vec!["playtest-kit".into(), "--out-dir".into(), dir.display().to_string(), "--force".into()];
        // An empty source tree cannot assemble the first cartridge.
        assert!(run(scratch.path(), &args).unwrap_err().contains(CARTS[0].file));
        assert_eq!(fs::read(image).unwrap(), b"previous image");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn kit_names_are_unique_ordered_and_guided() {
        let mut seen = std::collections::HashSet::new();
        for (i, c) in selected_carts(true).iter().enumerate() {
            assert!(seen.insert(c.file), "duplicate {}", c.file);
            assert!(c.file.starts_with(&format!("{:02}-", i + 1)), "{} out of order", c.file);
            assert!(c.file.ends_with(".sfc"));
            assert!(!c.guide.is_empty() && c.guide.chars().all(|ch| ch.is_ascii_lowercase() || ch == '-'));
        }
    }

    #[test]
    fn every_kit_guide_anchor_exists_in_the_playtest_doc() {
        let doc = include_str!("../../../docs/playtest.md");
        for c in selected_carts(true) {
            let anchor = c.guide.replace('-', " ");
            let found = doc.lines().any(|l| {
                l.starts_with("## ") && l[3..].to_ascii_lowercase().replace(['(', ')', ',', '.'], "") == anchor
            });
            assert!(found, "docs/playtest.md has no '## ' heading for #{}", c.guide);
        }
    }

    #[test]
    fn a_foreign_file_stops_the_kit_before_anything_is_removed() {
        let scratch = crate::scratch::Scratch::new("playtest-foreign").unwrap();
        let dir = scratch.path().join("kit");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("01-midnight-signal-en.sfc"), b"old").unwrap();
        fs::write(dir.join("notes.txt"), b"keep").unwrap();
        let args = vec!["playtest-kit".into(), "--out-dir".into(), dir.to_str().unwrap().into(), "--force".into()];
        let err = run(Path::new("."), &args).unwrap_err();
        assert!(err.contains("notes.txt"), "{err}");
        assert!(dir.join("notes.txt").is_file());
        let args = vec!["playtest-kit".into(), "--out-dir".into(), dir.to_str().unwrap().into()];
        assert!(run(Path::new("."), &args).unwrap_err().contains("not empty"));
    }
}
