//! Find assemblers and libretro cores without assuming a Linux install layout.
use std::path::PathBuf;

const CORE_STEMS: &[(&str, &str)] = &[
    ("mesen-s", "mesen-s"),
    ("bsnes", "bsnes"),
    ("snes9x", "snes9x"),
];

pub(crate) fn libretro_library_name(stem: &str) -> String {
    let ext = if cfg!(windows) {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    format!("{stem}_libretro.{ext}")
}

/// Directories checked for a libretro library, most specific first.
///
/// `TOKENS4SNES_LIBRETRO` is a path list. The historical Linux locations come
/// next so an installed `/usr/lib/libretro` core still wins over a `PATH` hit.
pub(crate) fn libretro_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(explicit) = std::env::var_os("TOKENS4SNES_LIBRETRO") {
        dirs.extend(std::env::split_paths(&explicit).filter(|dir| !dir.as_os_str().is_empty()));
    }
    #[cfg(unix)]
    {
        dirs.push(PathBuf::from("/usr/lib/libretro"));
        dirs.push(PathBuf::from("/usr/local/lib/libretro"));
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("libretro"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs
}

pub(crate) fn find_in_dirs(stem: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = libretro_library_name(stem);
    for dir in dirs {
        let candidate = dir.join(&name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub(crate) fn find_libretro_core(stem: &str) -> Option<PathBuf> {
    find_in_dirs(stem, &libretro_search_dirs())
}

/// True when `path` is the libretro library for `stem` on any host.
///
/// `snes9x_libretro.so`, `.dll`, and `.dylib` share one file stem. Capture
/// routes key off that stem so a Windows or macOS library still matches.
pub(crate) fn is_named_core(path: &std::path::Path, stem: &str) -> bool {
    let mut expected = std::ffi::OsString::from(stem);
    expected.push("_libretro");
    path.file_stem() == Some(expected.as_os_str())
}

pub(crate) fn installed_libretro_cores() -> Vec<(&'static str, PathBuf)> {
    CORE_STEMS
        .iter()
        .filter_map(|(label, stem)| find_libretro_core(stem).map(|path| (*label, path)))
        .collect()
}

pub(crate) fn core_report() -> String {
    let mut lines = String::from("\nlibretro:");
    for (label, stem) in CORE_STEMS {
        match find_libretro_core(stem) {
            Some(path) => lines.push_str(&format!("\n  {label}: {}", path.display())),
            None => lines.push_str(&format!("\n  {label}: not found")),
        }
    }
    lines
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn library_name_uses_the_host_suffix() {
        let name = libretro_library_name("snes9x");
        if cfg!(windows) {
            assert_eq!(name, "snes9x_libretro.dll");
        } else if cfg!(target_os = "macos") {
            assert_eq!(name, "snes9x_libretro.dylib");
        } else {
            assert_eq!(name, "snes9x_libretro.so");
        }
    }

    #[test]
    fn find_in_dirs_returns_only_a_regular_library_file() {
        let scratch = crate::scratch::Scratch::new("core-search").unwrap();
        let name = libretro_library_name("snes9x");
        fs::write(scratch.path().join(&name), b"core").unwrap();
        let dirs = [scratch.path().to_path_buf()];
        let found = find_in_dirs("snes9x", &dirs).unwrap();
        assert_eq!(found.file_name(), Some(std::ffi::OsStr::new(name.as_str())));
        assert!(find_in_dirs("mesen-s", &dirs).is_none());
    }

    #[test]
    fn named_core_matches_every_host_suffix() {
        assert!(is_named_core(Path::new("snes9x_libretro.so"), "snes9x"));
        assert!(is_named_core(Path::new("snes9x_libretro.dll"), "snes9x"));
        assert!(is_named_core(
            &Path::new("cores").join("mesen-s_libretro.dylib"),
            "mesen-s"
        ));
        assert!(!is_named_core(Path::new("snes9x_libretro.so"), "mesen-s"));
        assert!(!is_named_core(Path::new("snes9x.so"), "snes9x"));
        assert!(!is_named_core(Path::new("snes9x_libretro.so.bak"), "snes9x"));
    }
}
