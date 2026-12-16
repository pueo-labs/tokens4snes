//! Offline Notice Board starter. All inputs are named explicitly.
#[allow(unused_imports)]
use crate::sfc::PlainCanonical;
use crate::{flag_path, notice, rombuild, sfc};
use std::{fs, path::Path};

#[path = "notice_player.rs"]
mod notice_player;

const FILES: &[(&str, &[u8])] = &[
    (
        "cfg/lorom32.cfg",
        include_bytes!("../../../cfg/lorom32.cfg"),
    ),
    ("src/hw.inc", include_bytes!("../../../src/hw.inc")),
    ("src/ppu_init.inc", include_bytes!("../../../src/ppu_init.inc")),
    (
        "src/story_runtime.inc",
        include_bytes!("../../../src/story_runtime.inc"),
    ),
    (
        "examples/notice_board/notice.s",
        include_bytes!("../../../examples/notice_board/notice.s"),
    ),
    (
        "test/notice/rumor-context.txt",
        include_bytes!("../../../test/notice/rumor-context.txt"),
    ),
    (
        "examples/notice_board/pin.inc",
        include_bytes!("../../../examples/notice_board/pin.inc"),
    ),
    (
        "examples/notice_board/rumor.inc",
        include_bytes!("../../../examples/notice_board/rumor.inc"),
    ),
    (
        "src/scene_live_choose.inc",
        include_bytes!("../../../src/scene_live_choose.inc"),
    ),
    (
        "test/notice/captions.txt",
        include_bytes!("../../../test/notice/captions.txt"),
    ),
];

fn new_directory(path: &Path) -> Result<(), String> {
    fs::create_dir(path).map_err(|e| format!("create fresh directory {}: {e}", path.display()))
}

// Publish on the same volume without replacing any existing name, including
// an empty directory created by another process during this verification.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn rename_new_directory(staged: &Path, out: &Path) -> std::io::Result<()> {
    use std::ffi::{CString, c_char, c_int, c_uint};
    use std::os::unix::ffi::OsStrExt;
    let old = CString::new(staged.as_os_str().as_bytes())?;
    let new = CString::new(out.as_os_str().as_bytes())?;

    #[cfg(target_os = "linux")]
    let result = {
        unsafe extern "C" {
            fn renameat2(old_dir: c_int, old: *const c_char, new_dir: c_int, new: *const c_char, flags: c_uint) -> c_int;
        }
        const AT_FDCWD: c_int = -100;
        const RENAME_NOREPLACE: c_uint = 1;
        // Both C strings are valid throughout the call.
        unsafe { renameat2(AT_FDCWD, old.as_ptr(), AT_FDCWD, new.as_ptr(), RENAME_NOREPLACE) }
    };
    #[cfg(target_vendor = "apple")]
    let result = {
        unsafe extern "C" {
            fn renamex_np(old: *const c_char, new: *const c_char, flags: c_uint) -> c_int;
        }
        const RENAME_EXCL: c_uint = 4;
        // Both C strings are valid throughout the call.
        unsafe { renamex_np(old.as_ptr(), new.as_ptr(), RENAME_EXCL) }
    };
    if result == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn rename_new_directory(staged: &Path, out: &Path) -> std::io::Result<()> {
    // Claim the name before moving. Windows `fs::rename` replaces an empty
    // directory, so a bare rename would publish over one. `create_dir` fails
    // when the name exists, including an empty directory, and the rename then
    // replaces only the directory this call created.
    fs::create_dir(out)?;
    match fs::rename(staged, out) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_dir(out);
            Err(err)
        }
    }
}

pub(crate) fn publish_receipt(out: &Path, write_contents: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let scratch = crate::scratch::Scratch::in_dir(parent, "maker-receipt")?;
    let staged = scratch.path().join("bundle");
    new_directory(&staged)?;
    write_contents(&staged)?;
    rename_new_directory(&staged, out)
        .map_err(|e| format!("publish fresh receipt directory {}: {e}", out.display()))
}

pub(crate) fn scaffold_genre(project: &Path, with_pin: bool, genre: &str) -> Result<String, String> {
    scaffold(project, with_pin, genre)
}

fn scaffold(project: &Path, with_pin: bool, genre: &str) -> Result<String, String> {
    let files: &[(&str, &[u8])] = match genre {
        "notice-board" => FILES,
        "signal-watch" => crate::signal_watch::GENRE_FILES,
        other => {
            return Err(format!(
                "unknown game-maker genre {other:?}, expected notice-board or signal-watch"
            ));
        }
    };
    new_directory(project)?;
    for (relative, contents) in files {
        let file = project.join(relative);
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        rombuild::publish_file(&file, contents, false)?;
    }
    if with_pin && genre == "notice-board" {
        rombuild::publish_file(&project.join(notice::pin::FILE), b"EYEWITNESS\nKEEPSAKE\n", false)?;
    }
    Ok(format!("Created {genre} project in {}", project.display()))
}

fn extract_signal_watch_fact(project: &Path) -> Result<String, String> {
    let raw = sfc::read_capped(&project.join("examples/signal_watch/watch.s"), 2 * 1024 * 1024)?;
    let text = String::from_utf8(raw).map_err(|_| "signal-watch source is not valid UTF-8")?;
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("fact_baro:")
            && let Some(quoted) = rest.split('"').nth(1)
        {
            return Ok(quoted.to_string());
        }
    }
    Err("signal-watch source missing fact_baro string".into())
}

/// A project is data: it may change its scene, captions and assembly, but it
/// may not reach outside its own directory. ld65 writes wherever a linker
/// config names a file, and ca65 reads any path given to .include or .incbin,
/// so the link config must be the starter's own and every assembler path must
/// stay inside the project. A symlink anywhere in the tree is refused.
fn admit_project(project: &Path) -> Result<(), String> {
    const MAX_ENTRIES: usize = 4096;
    let meta = fs::symlink_metadata(project).map_err(|e| format!("{}: {e}", project.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a project directory", project.display()));
    }
    for (name, bytes) in FILES.iter().filter(|(name, _)| name.starts_with("cfg/")) {
        let found = sfc::read_capped(&project.join(name), 64 * 1024)?;
        if found != *bytes {
            return Err(format!("{name} differs from the starter's link config; the maker links only its own map"));
        }
    }
    let mut pending = vec![project.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(format!("project has more than {MAX_ENTRIES} entries"));
            }
            let kind = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?.file_type();
            if kind.is_symlink() {
                return Err(format!("project symlink {} is not allowed", path.display()));
            }
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            let assembly = matches!(path.extension().and_then(|e| e.to_str()), Some("s" | "inc"));
            if !kind.is_file() || !assembly {
                continue;
            }
            let text = sfc::read_capped(&path, 2 * 1024 * 1024)?;
            if let Err(reason) = check_assembler_paths(&String::from_utf8_lossy(&text)) {
                return Err(format!("{}: {reason}", path.display()));
            }
        }
    }
    Ok(())
}

/// Reject .include and .incbin operands that are absolute or climb with "..".
fn check_assembler_paths(text: &str) -> Result<(), String> {
    for (n, line) in text.lines().enumerate() {
        let code = line.split(';').next().unwrap_or("");
        let lower = code.to_ascii_lowercase();
        for directive in [".incbin", ".include"] {
            let Some(at) = lower.find(directive) else { continue };
            let rest = &code[at + directive.len()..];
            let quoted = rest.split('"').nth(1).ok_or_else(|| format!("line {}: {directive} needs a quoted relative path", n + 1))?;
            let climbs = quoted.split(['/', '\\']).any(|part| part == "..");
            if quoted.is_empty() || quoted.starts_with(['/', '\\', '~']) || quoted.contains(':') || climbs {
                return Err(format!("line {}: {directive} \"{quoted}\" leaves the project", n + 1));
            }
        }
    }
    Ok(())
}

// The trace records actual map updates and kernel use by VBlank interval.
// Keep this fixture independent of the starter so older scaffolds can run it.
fn verify_mode7_schedule(project: &Path, scratch: &Path, core: &Path) -> Result<String, String> {
    let source = scratch.join("mode7.s");
    fs::write(&source, include_bytes!("../../../test/notice/mode7.s")).map_err(|e| e.to_string())?;
    let source = source.plain_canonicalize().map_err(|e| e.to_string())?;
    let rom = rombuild::diagnostic(
        project,
        source.to_str().ok_or("source encoding")?,
        &[],
        b"TOKENS4SNES-M7-SCHEDULE",
    )?;
    let replay = |held_b: bool| -> Result<([u8; 2], i16), String> {
        let run = crate::emu::drive_pad(core, &rom, None, 8, |_| u16::from(held_b))?;
        let wram = run.wram_prefix(0x1405)?;
        if wram[0x1404] != 0x5a {
            return Err("Mode 7 schedule fixture did not finish".into());
        }
        let frames = [wram[0x1400], wram[0x1401]];
        let product = i16::from_le_bytes([wram[0x1402], wram[0x1403]]);
        Ok((frames, product))
    };
    let verify_owners = |frames: &[u8]| match frames.iter().position(|owners| owners & 3 == 3) {
        Some(index) => Err(index + 1),
        None => Ok(()),
    };
    let (clean, product) = replay(false)?;
    if verify_owners(&clean).is_err() || clean != [1, 2] || product != -63 {
        return Err(format!("Mode 7 schedule: expected separate map and kernel intervals and -63, observed {clean:?} and {product}"));
    }
    let (overlap, spoiled) = replay(true)?;
    if verify_owners(&overlap) != Err(2) || overlap != [1, 3] || spoiled != 0 {
        return Err(format!("Mode 7 overlap plant: expected conflict in interval 2 and zero, observed {overlap:?} and {spoiled}"));
    }
    Ok(format!("Mode 7 schedule fixture {}: map then kernel in separate intervals produced {product}; B planted a map update in kernel interval 2 and changed its product to {spoiled}.", sfc::sha256_hex(&rom)))
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    if args.get(1).is_some_and(|s| s == "lineage") {
        let out = flag_path(args, "--out").ok_or("expected --out <new plan file or directory>")?;
        return match (flag_path(args,"--source"),flag_path(args,"--library")) {
            (Some(source),None) => crate::lineage::write(&source,&out),
            (None,Some(library)) => crate::lineage::library(&library,&out),
            _ => Err("choose exactly one of --source <game> or --library <examples>".into()),
        };
    }
    if args.get(1).is_some_and(|s| s == "self-test") {
        let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
        let snapshot = crate::emu::CoreSnapshot::new(&core)?;
        return check(&crate::repo_flag(args)?, &snapshot.path);
    }
    if args.get(1).is_some_and(|s| s == "play") {
        let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
        let file = flag_path(args, "--rom").ok_or("expected --rom <Notice Board cartridge>")?;
        let goal = crate::flag_value(args, "--goal").unwrap_or_else(|| "return-kettle".to_owned());
        let goal = notice_player::goal(&goal)?;
        let rom = sfc::read_capped(&file, 512 * 1024)?;
        sfc::preflight(&rom)?;
        let snapshot = crate::emu::CoreSnapshot::new(&core)?;
        let replay = notice_player::play(&snapshot.path, &rom, goal)?;
        return Ok(format!(
            "Screen player, ROM SHA256 {}, core SHA256 {}\n{replay}",
            sfc::sha256_hex(&rom), snapshot.sha256
        ));
    }
    let project = flag_path(args, "--project").ok_or("expected --project <directory>")?;
    match args.get(1).map(String::as_str) {
        Some("scaffold") => {
            let genre = crate::flag_value(args, "--genre").unwrap_or_else(|| "notice-board".to_owned());
            scaffold(&project, args.iter().any(|arg| arg == "--with-pin"), &genre)
        }
        Some("new") => {
            if let Some(code) = crate::flag_value(args, "--from-idea") {
                crate::idea_machine::scaffold_from_idea(&code, &project)
            } else if let Some(srm) = flag_path(args, "--from-save") {
                crate::bindery::scaffold_from_save(&srm, &project)
            } else {
                Err("game-maker new requires --from-idea <IP1-...> or --from-save <novel.srm>".into())
            }
        }
        Some("verify") => {
            let out = flag_path(args, "--out").ok_or("expected --out <new receipt directory>")?;
            let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
            let stock = args.iter().any(|a| a == "--model-on");
            let fixture = args.iter().any(|a| a == "--fixture-model");
            if stock && fixture {
                return Err("choose a stock or fixture model for the maker replay".into());
            }
            admit_project(&project)?;
            let snapshot = crate::emu::CoreSnapshot::new(&core)?;
            if project.join("examples/signal_watch/watch.s").is_file() {
                let baro_fact = extract_signal_watch_fact(&project)?;
                let (rom, summary) =
                    crate::signal_watch::verify_project(&project, &snapshot.path, &baro_fact)?;
                let receipt = format!("{summary}\nCore SHA256 {}\n", snapshot.sha256);
                publish_receipt(&out, |staged| {
                    fs::write(staged.join("signal-watch.sfc"), &rom).map_err(|e| e.to_string())?;
                    fs::write(staged.join("receipt.txt"), receipt.as_bytes())
                        .map_err(|e| e.to_string())
                })?;
                return Ok(receipt);
            }
            let rom = notice::image(&project, false)?;
            let scratch = crate::scratch::Scratch::new("maker-frame")?;
            let scenes = [
                (7, "arrival.png"),
                (48, "notice.ppm"),
                (80, "returned.png"),
                (100, "folded.png"),
            ];
            let paths = scenes.map(|(frame, name)| (frame, scratch.path().join(name)));
            let captures = paths.each_ref().map(|(frame, path)| (*frame, path.as_path()));
            let result = notice::verify_image(&project, &snapshot.path, &captures, &rom)?;
            let player = notice_player::play(&snapshot.path, &rom, notice_player::Goal::Return)?;
            let schedule = verify_mode7_schedule(&project, scratch.path(), &snapshot.path)?;
            let core_hash = &snapshot.sha256;
            let mut receipt = format!(
                "{result}\n{schedule}\nScreen player\n{player}Core SHA256 {core_hash}\nPad A 10-14, Right 25-29, A 40-44, Right 55-59, A 70-74, B 85-89. All other frames released.\nAuthoritative clue bits 0,1,3. Ending filed at frame 80. Folded at frame 100. Foreign posting denied.\n",
            );
            let labels = notice::pin::load(&project)?;
            if let Some(labels) = labels.as_ref() {
                receipt.push_str(&notice::pin::authored(&project, &snapshot.path, &rom, labels)?);
                receipt.push('\n');
                for goal in [notice_player::Goal::KeepPin, notice_player::Goal::FoldPin] {
                    receipt.push_str(&notice_player::play(&snapshot.path, &rom, goal)?);
                }
            }
            let live = if stock || fixture {
                let runtime = crate::repo_flag(args)?;
                let frame = scratch.path().join("rumor.png");
                let mut replay_args = vec!["--capture".to_owned(), frame.to_str().ok_or("capture path encoding")?.to_owned()];
                replay_args.extend_from_slice(args);
                let (rom, result) = crate::projection::notice_live::check_project(
                    &runtime, &project, &replay_args, &snapshot.path, Some(scratch.path()),
                )?;
                let picture = sfc::read_capped(&frame, 1024 * 1024)?;
                let source = if fixture { "synthetic" } else { "pinned stock" };
                receipt.push_str(&format!("Live model: {source}. {result}\n"));
                for goal in [notice_player::Goal::KettleRumor, notice_player::Goal::LampRumor, notice_player::Goal::Fold] {
                    receipt.push_str("Live screen player\n");
                    receipt.push_str(&notice_player::play(&snapshot.path, &rom, goal)?);
                }
                if labels.is_some() {
                    for goal in [notice_player::Goal::KeepPin, notice_player::Goal::FoldPin] {
                        receipt.push_str(&notice_player::play(&snapshot.path, &rom, goal)?);
                    }
                }
                receipt.push_str(&format!("Live kettle rumor.png SHA256 {}\n", sfc::sha256_hex(&picture)));
                Some((rom, picture))
            } else { None };
            let mut images = Vec::new();
            for ((frame, name), (_, path)) in scenes.iter().zip(&paths) {
                let bytes = sfc::read_capped(path, 1024 * 1024)?;
                receipt.push_str(&format!("Frame {frame} {name} SHA256 {}\n", sfc::sha256_hex(&bytes)));
                images.push((*name, bytes));
            }
            if live.is_some() {
                let mut names = vec!["rumor-busy.png", "rumor-folded.png"];
                if labels.is_some() {
                    names.extend(["pin-offer.png", "pin-kept.png", "pin-cancelled.png"]);
                }
                for name in names {
                    let bytes = sfc::read_capped(&scratch.path().join(name), 1024 * 1024)?;
                    receipt.push_str(&format!("{name} SHA256 {}\n", sfc::sha256_hex(&bytes)));
                    images.push((name, bytes));
                }
            }
            publish_receipt(&out, |staged| {
                fs::write(staged.join("notice.sfc"), &rom).map_err(|e| e.to_string())?;
                if let Some((live, picture)) = live {
                    fs::write(staged.join("notice-live.sfc"), live).map_err(|e| e.to_string())?;
                    fs::write(staged.join("rumor.png"), picture).map_err(|e| e.to_string())?;
                }
                for (name, bytes) in images {
                    fs::write(staged.join(name), bytes).map_err(|e| e.to_string())?;
                }
                fs::write(staged.join("receipt.txt"), receipt.as_bytes()).map_err(|e| e.to_string())
            })?;
            Ok(receipt)
        }
        _ => Err("expected game-maker scaffold, new, verify, play, self-test or lineage".into()),
    }
}

pub(crate) fn check(repo: &Path, core: &Path) -> Result<String, String> {
    let temp = crate::scratch::Scratch::new("maker-replay")?;
    let project = temp.path().join("fresh village");
    scaffold(&project, false, "notice-board")?;
    if scaffold(&project, false, "notice-board").is_ok() || notice::image(&project, false)? != notice::image(repo, false)?
    {
        return Err("starter ownership or reproducibility mismatch".into());
    }
    let source = project.join("examples/notice_board/notice.s");
    let expected = project.join("test/notice/captions.txt");
    let change_fact = |p: &Path| -> Result<(), String> {
        let source = fs::read_to_string(p).map_err(|e| e.to_string())?;
        let changed = source.replace(
            "A COPPER HANDLE BY THE LAMP",
            "KETTLE FOUND BY THE WINDOW.",
        );
        if changed == source {
            return Err("starter lost the expected authored fact".into());
        }
        rombuild::publish_file(p, changed.as_bytes(), true)
    };
    change_fact(&source)?;
    match notice::verify(&project, core, None) {
        Err(e) if e.contains("caption") && e.contains("differs") => (),
        _ => return Err("stale caption was not detected on screen".into()),
    }
    change_fact(&expected)?;
    let mut receipts = Vec::new();
    for name in ["first receipt", "second receipt"] {
        let out = project.join(name);
        let args = [
            "game-maker",
            "verify",
            "--project",
            project.to_str().ok_or("project encoding")?,
            "--core",
            core.to_str().ok_or("core encoding")?,
            "--out",
            out.to_str().ok_or("output encoding")?,
        ]
        .map(str::to_owned);
        receipts.push(run(&args)?);
        let published = fs::read(out.join("receipt.txt")).map_err(|e| e.to_string())?;
        if Some(published.as_slice()) != receipts.last().map(|s| s.as_bytes()) {
            return Err("published receipt differs from replay".into());
        }
    }
    if receipts[0] != receipts[1] {
        return Err("edited replay was not reproducible".into());
    }
    let original = fs::read_to_string(&source).map_err(|e| e.to_string())?;
    // An edited, held-out opening starts on Mira, so the screen player
    // must actually navigate rather than replay the normal button trace.
    let moved = original.replacen("    stz z:BOARD", "    lda #2\n    sta z:BOARD", 1);
    if moved == original {
        return Err("could not move the opening posting".into());
    }
    rombuild::publish_file(&source, moved.as_bytes(), true)?;
    let held_out = notice::image(&project, false)?;
    for goal in [notice_player::Goal::Return, notice_player::Goal::Lamp] {
        let played = notice_player::play(core, &held_out, goal)?;
        let first = played.lines().next().unwrap_or_default();
        let direction = if goal == notice_player::Goal::Return { "pad Right" } else { "pad Left" };
        if !first.starts_with("field 8 posting 3") || !first.ends_with(direction)
            || !played.contains("observed passage 2: KETTLE FOUND BY THE WINDOW.")
            || played.contains("observed passage 1:") != (goal == notice_player::Goal::Return) {
            return Err(format!("screen player failed on the held-out opening: {played}"));
        }
    }
    match notice_player::play(core, &notice::image(&project, true)?, notice_player::Goal::Lamp) {
        Err(reason) if reason.contains("refused the lookup") => {}
        other => return Err(format!("screen player accepted a refused posting: {other:?}")),
    }
    // A single-button walkthrough still passes if A takes precedence over B.
    // Plant that regression in this disposable scaffold and require the mixed route to catch it.
    let changed = original.replace("    bit #$8000\n    bne @back", "    bit #$0080\n    bne @read\n    bit #$8000\n    bne @back");
    if original == changed {
        return Err("could not plant the notice pad priority regression".into());
    }
    rombuild::publish_file(&source, changed.as_bytes(), true)?;
    let planted = notice::image(&project, false)?;
    match notice::verify_image(&project, core, &[], &planted) {
        Err(e) if e.contains("mask 101") && e.contains("differs") => (),
        other => return Err(format!("mixed pad replay missed the A+B priority plant: {other:?}")),
    }
    let changed = original.replace("lda z:SEEN\n    cmp #3\n    bne @paint", "lda z:SEEN\n    and #2\n    beq @paint");
    if original == changed {
        return Err("could not plant the one-clue return regression".into());
    }
    rombuild::publish_file(&source, changed.as_bytes(), true)?;
    let planted = notice::image(&project, false)?;
    match notice::verify_image(&project, core, &[], &planted) {
        Err(e) if e.contains("notice graph: evidence 2, posting 2") && e.contains("wrong clue bits or ending") => (),
        other => return Err(format!("notice graph missed the one-clue return: {other:?}")),
    }
    Ok(format!(
        "Fresh scaffold, stale caption, pad priority, one-clue return rejection, two edited replays, and screen-only goals from a relocated opening with a refused lookup passed. {}",
        receipts[0]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_admits_a_fresh_scaffold_and_refuses_escapes() {
        let temp = crate::scratch::Scratch::new("maker-admit-test").unwrap();
        let project = temp.path().join("village");
        scaffold(&project, false, "notice-board").unwrap();
        admit_project(&project).unwrap();

        let cfg = project.join("cfg/lorom32.cfg");
        let original = fs::read(&cfg).unwrap();
        let mut hostile = original.clone();
        hostile.extend_from_slice(b"# file = \"/tmp/elsewhere\"\n");
        fs::write(&cfg, &hostile).unwrap();
        assert!(admit_project(&project).unwrap_err().contains("link config"));
        fs::write(&cfg, &original).unwrap();

        let scene = project.join("examples/notice_board/notice.s");
        let source = fs::read_to_string(&scene).unwrap();
        for line in [".incbin \"/etc/hostname\"", "  .include \"../../../secret.inc\"", ".INCBIN \"~/key\""] {
            fs::write(&scene, format!("{source}\n{line}\n")).unwrap();
            assert!(admit_project(&project).unwrap_err().contains("leaves the project"), "{line}");
        }
        fs::write(&scene, format!("{source}\n; .incbin \"/etc/hostname\" stays a comment\n")).unwrap();
        admit_project(&project).unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", project.join("test/escape")).unwrap();
            assert!(admit_project(&project).unwrap_err().contains("symlink"));
        }
    }

    #[test]
    fn concurrent_receipt_publishers_return_one_complete_winner() {
        let temp = crate::scratch::Scratch::new("maker-race-test").unwrap();
        let out = temp.path().join("receipt");
        let ready = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let start = |id: u8| {
                let ready = &ready;
                let out = &out;
                scope.spawn(move || publish_receipt(out, |stage| {
                    fs::write(stage.join("notice.sfc"), [id]).map_err(|e| e.to_string())?;
                    fs::write(stage.join("receipt.txt"), [id]).map_err(|e| e.to_string())?;
                    ready.wait();
                    Ok(())
                }))
            };
            let first = start(1);
            let second = start(2);
            let results = [first.join().unwrap(), second.join().unwrap()];
            assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
            let expected = if results[0].is_ok() { 1 } else { 2 };
            for name in ["notice.sfc", "receipt.txt"] {
                assert_eq!(fs::read(out.join(name)).unwrap(), [expected]);
            }
        });
    }

    #[test]
    fn receipt_publication_is_retryable_and_preserves_existing_destinations() {
        let temp = crate::scratch::Scratch::new("maker-publish-test").unwrap();
        let out = temp.path().join("receipt");
        assert!(publish_receipt(&out, |stage| {
            fs::write(stage.join("notice.sfc"), b"partial").unwrap();
            Err("disk full".into())
        }).is_err());
        assert!(!out.exists());
        let publish = || publish_receipt(&out, |stage| {
            fs::write(stage.join("receipt.txt"), b"complete").map_err(|e| e.to_string())
        });
        publish().unwrap();
        assert!(publish().is_err());
        assert_eq!(fs::read(out.join("receipt.txt")).unwrap(), b"complete");
        let empty = temp.path().join("existing");
        fs::create_dir(&empty).unwrap();
        assert!(publish_receipt(&empty, |_| Ok(())).is_err());
        let unrelated = empty.join("notes");
        fs::write(&unrelated, b"keep").unwrap();
        assert!(publish_receipt(&empty, |_| Ok(())).is_err());
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
    }
}
