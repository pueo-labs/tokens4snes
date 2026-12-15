//! Assemble the blank SlowROM LoROM and patch its checksum.

#[allow(unused_imports)]
use crate::sfc::PlainCanonical;
use std::fs;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::process::Command;

use crate::audit::find_tool;
use crate::sfc::{self, SfcReport};

pub fn build_blank(
    repo: &Path,
    out: &Path,
    force: bool,
    dry_run: bool,
) -> Result<SfcReport, String> {
    if out.extension().and_then(|e| e.to_str()) != Some("sfc") {
        return Err("blank ROM output must end in .sfc".to_string());
    }
    if out.exists() && !force && !dry_run {
        return Err(format!(
            "{} exists; pass --force to replace it",
            out.display()
        ));
    }
    let ca65 = find_tool("ca65")?;
    let ld65 = find_tool("ld65")?;
    let src = repo.join("src/rom_blank.s");
    let cfg = repo.join("cfg/lorom32.cfg");
    if dry_run {
        println!(
            "dry-run: {} --cpu 65816 -I {} -o rom_blank.o {}",
            ca65.display(),
            repo.join("src").display(),
            src.display()
        );
        println!(
            "dry-run: {} -C {} -o {}",
            ld65.display(),
            cfg.display(),
            out.display()
        );
        return Ok(SfcReport {
            title: "TOKENS4SNES".to_string(),
            map: sfc::RomMap::LoRom,
            map_mode: 0x20,
            chipset: 0,
            rom_size_byte: 5,
            ram_size_byte: 0,
            country: 1,
            version: 0,
            checksum: 0,
            reset: 0,
            fastrom: false,
            bytes: 0,
        });
    }
    let temp = crate::scratch::Scratch::new("rombuild")?;
    let scratch = temp.path();
    let obj = scratch.join("rom_blank.o");
    let linked = scratch.join("blank.sfc");
    run(
        &ca65,
        &[
            "--cpu",
            "65816",
            "-I",
            repo.join("src").to_str().ok_or("src path is not UTF-8")?,
            "-o",
            obj.to_str().ok_or("object path is not UTF-8")?,
            src.to_str().ok_or("source path is not UTF-8")?,
        ],
    )?;
    run(
        &ld65,
        &[
            "-C",
            cfg.to_str().ok_or("cfg path is not UTF-8")?,
            "-o",
            linked.to_str().ok_or("link path is not UTF-8")?,
            obj.to_str().ok_or("object path is not UTF-8")?,
        ],
    )?;
    let mut rom = fs::read(&linked).map_err(|e| format!("read linked ROM: {e}"))?;
    let marker: &[u8] = b"TOKENS4SNES-BLANK";
    if !rom.windows(marker.len()).any(|w| w == marker) {
        return Err("linked ROM is missing the TOKENS4SNES-BLANK marker".to_string());
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    let report = sfc::inspect(&rom)?;
    sfc::preflight(&rom)?;
    if report.title != "TOKENS4SNES" || report.fastrom || report.country != 1 {
        return Err(format!(
            "blank header drifted: title {} fastrom {} country {}",
            report.title, report.fastrom, report.country
        ));
    }
    publish_file(out, &rom, force)?;
    Ok(report)
}

/// Publish only a complete file. Concurrent no-clobber builds cannot both win.
pub(crate) fn publish_file(out: &Path, bytes: &[u8], force: bool) -> Result<(), String> {
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    let staging = crate::scratch::Scratch::in_dir(parent, "publish")?;
    let staged = staging.path().join("complete");
    fs::write(&staged, bytes).map_err(|e| format!("stage {}: {e}", out.display()))?;
    if force {
        fs::rename(&staged, out)
    } else {
        fs::hard_link(&staged, out)
    }
    .map_err(|e| format!("publish {}: {e}", out.display()))
}

pub(crate) fn diagnostic(
    repo: &Path,
    source: &str,
    defines: &[&str],
    marker: &[u8],
) -> Result<Vec<u8>, String> {
    diagnostic_with_include(repo, source, defines, marker, None)
}

pub(crate) fn diagnostic_with_include(
    repo: &Path,
    source: &str,
    defines: &[&str],
    marker: &[u8],
    generated: Option<(&str, &str)>,
) -> Result<Vec<u8>, String> {
    diagnostic_layout(repo, source, defines, marker, generated, "cfg/lorom32.cfg")
}

pub(crate) fn diagnostic_layout(
    repo: &Path,
    source: &str,
    defines: &[&str],
    marker: &[u8],
    generated: Option<(&str, &str)>,
    config: &str,
) -> Result<Vec<u8>, String> {
    let ca65 = crate::audit::find_tool("ca65")?;
    let ld65 = crate::audit::find_tool("ld65")?;
    let temp = crate::scratch::Scratch::new("diagnostic")?;
    let scratch = temp.path();
    let src = if source.starts_with("examples/") { repo.join(source) } else { repo.join("src").join(source) };
    let obj = scratch.join("bench.o");
    let linked = scratch.join("bench.sfc");
    let src_s = src.to_str().ok_or("source path is not UTF-8")?;
    let obj_s = obj.to_str().ok_or("object path is not UTF-8")?;
    let cfg_s = repo
        .join(config)
        .to_str()
        .ok_or("cfg path is not UTF-8")?
        .to_string();
    let inc = repo.join("src");
    let inc_s = inc.to_str().ok_or("src path is not UTF-8")?;
    let mut args = vec!["--cpu", "65816", "-I", inc_s, "-o", obj_s];
    if let Some((name, contents)) = generated {
        fs::write(scratch.join(name), contents).map_err(|e| format!("write assembly include: {e}"))?;
        args.extend(["-I", scratch.to_str().ok_or("scratch path is not UTF-8")?]);
    }
    for name in defines {
        args.extend(["-D", name]);
    }
    args.push(src_s);
    crate::macbench::run_tool(&ca65, &args)?;
    let link_s = linked.to_str().ok_or("link path is not UTF-8")?;
    crate::macbench::run_tool(&ld65, &["-C", &cfg_s, "-o", link_s, obj_s])?;
    let mut rom = fs::read(&linked).map_err(|err| format!("read linked bench: {err}"))?;
    if !rom.windows(marker.len()).any(|window| window == marker) {
        return Err(format!("{source} image is missing its diagnostic marker"));
    }
    crate::sfc::fix_lorom_checksum(&mut rom)?;
    Ok(rom)
}

pub fn tool_version(name: &str) -> Result<String, String> {
    let bin = find_tool(name)?;
    let out = Command::new(&bin)
        .arg("--version")
        .output()
        .map_err(|e| format!("spawn {name}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{name} --version failed"));
    }
    for stream in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(stream);
        if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
            return Ok(line.to_owned());
        }
    }
    Err(format!("{} --version returned no version text", bin.display()))
}

fn run(bin: &Path, args: &[&str]) -> Result<(), String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    Err(format!("{} failed:\n{stdout}{err}", bin.display()))
}

#[cfg(test)]
pub fn repo_root_from_manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .plain_canonicalize()
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfc;

    #[test]
    fn blank_rom_builds_and_passes_rom_check() {
        let repo = repo_root_from_manifest();
        let temp = crate::scratch::Scratch::new("blank-test").unwrap();
        let out = temp.path().join("blank.sfc");
        let report = build_blank(&repo, &out, true, false).unwrap();
        let bytes = fs::read(&out).unwrap();
        let again = sfc::inspect(&bytes).unwrap();
        assert_eq!(again, report);
        let notes = sfc::preflight(&bytes).unwrap();
        assert_eq!(notes.len(), 3);
        assert!(notes.iter().all(|n| n.contains("not checked")));
        assert_eq!(bytes.len(), 32 * 1024);
        assert!(
            bytes
                .windows(b"TOKENS4SNES-BLANK".len())
                .any(|w| w == b"TOKENS4SNES-BLANK")
        );
        assert!(publish_file(&out, b"other", false).is_err());
        assert_eq!(fs::read(&out).unwrap(), bytes);
        let snapshot = out.with_extension("snapshot");
        fs::hard_link(&out, &snapshot).unwrap();
        publish_file(&out, b"replacement", true).unwrap();
        assert_eq!(fs::read(snapshot).unwrap(), bytes);
        assert_eq!(fs::read(out).unwrap(), b"replacement");
    }
}
