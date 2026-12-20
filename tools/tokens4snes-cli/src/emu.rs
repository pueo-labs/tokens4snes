//! Run a linked ROM on installed libretro cores and compare it to the host.
//!
//! Mesen-S and bsnes are the two lineages named for issue #22. Snes9x is a
//! third pass when that core is installed. This is not part of `all`: the
//! GitHub runner does not have the cores. A missing core is an error only
//! when this verb is the one being run. Clock bytes are the PPU H/V latch.
//! They are not a console measurement and not a seconds-per-token figure.
//! The matrix ROM stores a latch after each row. A span is one number only
//! when the cores agree, and none of those numbers is a per-MAC figure.
//! A second image forces bank $80 at reset. Work RAM is not written before
//! the first frame. That image is one start phase.
//! A span that contains all of scanline 240 keeps its 1364-line number.
//! The field is not in the latch, so the number is not corrected.
//! Two further images count down before the first latch on the slow path.
//! Each countdown is one start phase.
//! One more image reads `$213F` after the four counter bytes and stores that
//! byte beside the latch. That read clears the counter latch, so its spans
//! are a different harness and are not corrected.
//! Scalar kernel ROMs are compared on the host result window only.

#[allow(unused_imports)]
use crate::sfc::PlainCanonical;
use std::ffi::{CStr, CString, c_char, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Mutex;

use crate::cpu::{Cpu, RunOptions};
use crate::macbench;
use crate::rombuild;

const SYSTEM_RAM: u32 = 2;
const VIDEO_RAM: u32 = 3;

/// Power-on memory for every emulator run in this process.
///
/// A console powers on with WRAM, VRAM, CGRAM, OAM and ARAM holding
/// whatever the chips settled to. `Zero` is the harness default. `Random`
/// and `Ones` exist to prove that a cartridge's results do not depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PowerOn {
    Zero,
    Random(u64),
    Ones,
}

static POWER_ON: Mutex<PowerOn> = Mutex::new(PowerOn::Zero);

pub(crate) fn set_power_on(mode: PowerOn) {
    if let Ok(mut held) = POWER_ON.lock() {
        *held = mode;
    }
}

pub(crate) fn power_on() -> PowerOn {
    POWER_ON.lock().map_or(PowerOn::Zero, |held| *held)
}

/// `zero`, `ones`, or `random:SEED` with a decimal seed.
pub(crate) fn parse_power_on(text: &str) -> Result<PowerOn, String> {
    match text {
        "zero" => Ok(PowerOn::Zero),
        "ones" => Ok(PowerOn::Ones),
        _ => text
            .strip_prefix("random:")
            .and_then(|seed| seed.parse().ok())
            .map(PowerOn::Random)
            .ok_or_else(|| format!("--power-on expects zero, ones or random:SEED, not {text:?}")),
    }
}

/// SplitMix64 bytes for one memory, so each memory gets its own stream.
fn power_on_bytes(seed: u64, memory: u64, out: &mut [u8]) {
    let mut state = seed ^ memory.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for chunk in out.chunks_mut(8) {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        chunk.copy_from_slice(&z.to_le_bytes()[..chunk.len()]);
    }
}
const DEVICE_JOYPAD: u32 = 1;

const ENV_GET_CAN_DUPE: u32 = 3;
const ENV_SET_PIXEL_FORMAT: u32 = 10;
const ENV_GET_SYSTEM_DIRECTORY: u32 = 9;
const ENV_GET_VARIABLE: u32 = 15;
const ENV_SET_VARIABLES: u32 = 16;
const ENV_GET_VARIABLE_UPDATE: u32 = 17;
const ENV_GET_LOG_INTERFACE: u32 = 27;
const ENV_GET_SAVE_DIRECTORY: u32 = 31;
const ENV_SET_SYSTEM_AV_INFO: u32 = 32;
const ENV_SET_SUBSYSTEM_INFO: u32 = 34;
const ENV_SET_CONTROLLER_INFO: u32 = 35;
const ENV_SET_MEMORY_MAPS: u32 = 36;
const ENV_SET_GEOMETRY: u32 = 37;
const ENV_GET_LANGUAGE: u32 = 39;
const ENV_GET_INPUT_BITMASKS: u32 = 51;
const ENV_GET_CORE_OPTIONS_VERSION: u32 = 52;
const ENV_SET_CORE_OPTIONS: u32 = 53;
const ENV_SET_CORE_OPTIONS_INTL: u32 = 54;
const ENV_SET_CORE_OPTIONS_V2: u32 = 67;
const ENV_SET_CORE_OPTIONS_V2_INTL: u32 = 68;

pub(crate) fn installed_cores() -> Vec<(&'static str, std::path::PathBuf)> {
    crate::hostpath::installed_libretro_cores()
}

/// Offsets of the ten 4-byte result records inside the $0400 table.
/// The window runs through the last 8-byte slot. The bench does not write
/// the bytes between records. Those bytes are part of the compare.
const MAC_RESULTS_END: usize = 0x0450;
const RECORD_AT: [usize; 10] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 72];

struct HostState {
    cold_title: bool,
    // A core may keep these pointers past retro_deinit, and cores are loaded
    // with RTLD_NODELETE. One small leaked string per session keeps them valid.
    system_dir: &'static std::ffi::CStr,
    save_dir: &'static std::ffi::CStr,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    format: u32,
    log: Vec<String>,
    buttons: u16,
}

static HOST: Mutex<Option<HostState>> = Mutex::new(None);

#[repr(C)]
struct RetroSystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

// libretro.h retro_system_av_info embeds geometry, followed by timing.
#[repr(C)]
#[derive(Default)]
struct RetroAvInfo {
    base_width: u32,
    base_height: u32,
    max_width: u32,
    max_height: u32,
    aspect_ratio: f32,
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
struct RetroGameInfo {
    path: *const c_char,
    data: *const u8,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
struct RetroVariable {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct RetroLogCallback {
    log: Option<unsafe extern "C" fn(u32, *const c_char)>,
}

/// The host's dynamic loader. Unix uses dlopen with RTLD_NODELETE. Windows
/// uses LoadLibraryW and never unloads a core, which keeps the same contract:
/// a worker thread may still be returning after retro_deinit.
#[cfg(unix)]
mod loader {
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::path::Path;

    const RTLD_NOW: i32 = 2;
    // glibc: a libretro worker may still be returning after retro_deinit.
    const RTLD_NODELETE: i32 = 0x1000;

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> i32;
        fn dlerror() -> *mut c_char;
    }

    pub(super) fn open(path: &Path) -> Result<*mut c_void, String> {
        let c_path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| "core path")?;
        let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_NODELETE) };
        if handle.is_null() {
            return Err(format!("dlopen {}: {}", path.display(), last_error()));
        }
        Ok(handle)
    }

    pub(super) fn symbol(handle: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        let ptr = unsafe { dlsym(handle, name.as_ptr()) };
        if ptr.is_null() {
            return Err(last_error());
        }
        Ok(ptr)
    }

    pub(super) fn close(handle: *mut c_void) {
        unsafe { dlclose(handle) };
    }

    fn last_error() -> String {
        let msg = unsafe { dlerror() };
        if msg.is_null() {
            return "unknown dlerror".to_string();
        }
        unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned()
    }
}

#[cfg(windows)]
mod loader {
    use std::ffi::{CStr, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    pub(super) fn open(path: &Path) -> Result<*mut c_void, String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        if wide[..wide.len() - 1].contains(&0) {
            return Err("core path".to_string());
        }
        let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
        if handle.is_null() {
            return Err(format!("LoadLibraryW {}: error {}", path.display(), unsafe { GetLastError() }));
        }
        Ok(handle)
    }

    pub(super) fn symbol(handle: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        let ptr = unsafe { GetProcAddress(handle, name.as_ptr()) };
        if ptr.is_null() {
            return Err(format!("error {}", unsafe { GetLastError() }));
        }
        Ok(ptr)
    }

    /// Never unload: the Windows counterpart of RTLD_NODELETE.
    pub(super) fn close(_handle: *mut c_void) {}
}

type RetroInit = unsafe extern "C" fn();
type RetroDeinit = unsafe extern "C" fn();
type RetroApiVersion = unsafe extern "C" fn() -> u32;
type RetroGetSystemInfo = unsafe extern "C" fn(*mut RetroSystemInfo);
type RetroSetEnvironment = unsafe extern "C" fn(Option<unsafe extern "C" fn(u32, *mut c_void) -> bool>);
type RetroSetVideo = unsafe extern "C" fn(Option<unsafe extern "C" fn(*const c_void, u32, u32, usize)>);
type RetroSetAudio = unsafe extern "C" fn(Option<unsafe extern "C" fn(i16, i16)>);
type RetroSetAudioBatch = unsafe extern "C" fn(Option<unsafe extern "C" fn(*const i16, usize) -> usize>);
type RetroSetInputPoll = unsafe extern "C" fn(Option<unsafe extern "C" fn()>);
type RetroSetInputState = unsafe extern "C" fn(Option<unsafe extern "C" fn(u32, u32, u32, u32) -> i16>);
type RetroLoadGame = unsafe extern "C" fn(*const RetroGameInfo) -> bool;
type RetroUnload = unsafe extern "C" fn();
type RetroRun = unsafe extern "C" fn();
type RetroSetPort = unsafe extern "C" fn(u32, u32);
type RetroGetMemoryData = unsafe extern "C" fn(u32) -> *mut c_void;
type RetroGetMemorySize = unsafe extern "C" fn(u32) -> usize;
type RetroSerializeSize = unsafe extern "C" fn() -> usize;
type RetroSerialize = unsafe extern "C" fn(*mut c_void, usize) -> bool;
type RetroUnserialize = unsafe extern "C" fn(*const c_void, usize) -> bool;

struct CoreFns {
    init: RetroInit,
    deinit: RetroDeinit,
    get_system_info: RetroGetSystemInfo,
    get_av_info: unsafe extern "C" fn(*mut RetroAvInfo),
    set_environment: RetroSetEnvironment,
    set_video: RetroSetVideo,
    set_audio: RetroSetAudio,
    set_audio_batch: RetroSetAudioBatch,
    set_input_poll: RetroSetInputPoll,
    set_input_state: RetroSetInputState,
    load_game: RetroLoadGame,
    unload: RetroUnload,
    run: RetroRun,
    set_port: RetroSetPort,
    memory_data: RetroGetMemoryData,
    memory_size: RetroGetMemorySize,
    serialize_size: RetroSerializeSize,
    serialize: RetroSerialize,
    unserialize: RetroUnserialize,
}

pub struct EmuFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<[u8; 3]>,
}

pub struct EmuRun {
    pub frames: u32,
    pub wram: Vec<u8>,
    pub frame: Option<EmuFrame>,
}

impl EmuRun {
    pub(crate) fn wram_prefix(&self, bytes: usize) -> Result<&[u8], String> {
        self.wram.get(..bytes).ok_or_else(|| format!(
            "emulator frame {} exposed {} WRAM bytes; this replay needs {bytes}",
            self.frames, self.wram.len()
        ))
    }
}

/// H and V from one PPU latch. Bit 8 of each counter is the low bit of the high
/// byte. A counter outside 0..=339 by 0..=261 is not a latch.
pub(crate) fn hv_counters(bytes: &[u8]) -> Option<(u16, u16)> {
    if bytes.len() < 4 {
        return None;
    }
    let h = u16::from(bytes[0]) | (u16::from(bytes[1] & 1) << 8);
    let v = u16::from(bytes[2]) | (u16::from(bytes[3] & 1) << 8);
    if h > 339 || v > 261 {
        return None;
    }
    Some((h, v))
}

/// Master clocks from one PPU latch, using 1364 clocks per scanline and 4 per dot.
/// `bytes` is H low, H high, V low, V high.
pub fn hv_clocks(bytes: &[u8]) -> Option<u64> {
    let (h, v) = hv_counters(bytes)?;
    Some(u64::from(v) * 1364 + u64::from(h) * 4)
}

/// True when the span contains every master clock of NTSC scanline 240.
/// SNESdev Timing says that line is 1360 master clocks on field 1 with interlace
/// off, and 1364 on a normal line. The four latch bytes do not store STAT78, so
/// the field is unknown and this does not change `hv_span`. A latch that only
/// starts or ends on scanline 240 does not contain the whole line.
pub fn hv_counts_short_scanline(start: &[u8], end: &[u8]) -> Option<bool> {
    let (hs, vs) = hv_counters(start)?;
    let (he, ve) = hv_counters(end)?;
    let a = u64::from(vs) * 1364 + u64::from(hs) * 4;
    let b = u64::from(ve) * 1364 + u64::from(he) * 4;
    Some(vs < 240 && (ve > 240 || b < a))
}

/// Clocks from the start latch to the end latch.
/// When the end counter is earlier in the frame, one frame of 262 scanlines is added.
/// A second wrap is not visible in the two latches, so this is only the in-frame delta.
pub fn hv_span(start: &[u8], end: &[u8]) -> Option<u64> {
    let a = hv_clocks(start)?;
    let b = hv_clocks(end)?;
    let frame = 262 * 1364;
    Some(if b >= a { b - a } else { frame - a + b })
}

/// Span of two latches when the bytes are a counter this core actually returned.
/// Eight zero bytes are the host core's unread registers. A zero span is not a duration.
pub fn hv_measure(start: &[u8], end: &[u8]) -> Option<u64> {
    if start.len() < 4 || end.len() < 4 {
        return None;
    }
    if start[..4].iter().chain(end[..4].iter()).all(|byte| *byte == 0) {
        return None;
    }
    let span = hv_span(start, end)?;
    (span != 0).then_some(span)
}

struct MacSpan {
    name: &'static str,
    from: usize,
    to: usize,
}

/// Row latches in `src/bench_mac.s`, in the order the bench writes them.
/// The opening pair has no row between the two reads. The closing latch has
/// no row after the last result. The whole bench is those two ends.
const MAC_SPANS: &[MacSpan] = &[
    MacSpan {
        name: "opening latch pair",
        from: 0x0020,
        to: 0x0024,
    },
    MacSpan {
        name: "latch-chain width 64 pattern 0",
        from: 0x0024,
        to: 0x0028,
    },
    MacSpan {
        name: "latch-chain width 172 pattern 0",
        from: 0x0028,
        to: 0x002C,
    },
    MacSpan {
        name: "latch-chain width 64 pattern 1",
        from: 0x002C,
        to: 0x0030,
    },
    MacSpan {
        name: "latch-chain width 64 pattern 2",
        from: 0x0030,
        to: 0x0034,
    },
    MacSpan {
        name: "latch-chain width 64 pattern 3",
        from: 0x0034,
        to: 0x0038,
    },
    MacSpan {
        name: "latch-chain width 172 pattern 4",
        from: 0x0038,
        to: 0x003C,
    },
    MacSpan {
        name: "textbook width 64 pattern 0",
        from: 0x003C,
        to: 0x0040,
    },
    MacSpan {
        name: "textbook width 172 pattern 0",
        from: 0x0040,
        to: 0x0044,
    },
    MacSpan {
        name: "zero-latch width 64 pattern 0",
        from: 0x0044,
        to: 0x0048,
    },
    MacSpan {
        name: "zero-latch width 172 pattern 0",
        from: 0x0048,
        to: 0x004C,
    },
    MacSpan {
        name: "closing latch",
        from: 0x004C,
        to: 0x0050,
    },
    MacSpan {
        name: "whole bench",
        from: 0x0020,
        to: 0x0050,
    },
];

/// Cream ink and a gold cursor on the blue field. The cursor glyph is the gold.
pub fn picture_pad(frame: &EmuFrame) -> Result<(), String> {
    picture_field(frame)?;
    // After removing black overscan, the scripted M is tile (14, 10).
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) {
        return Err(format!("pad active area {}x{}", active.width, active.height));
    }
    // The gold cursor mark sits in tile (13, 10), immediately left of M.
    let glyphs = crate::padbench::golden_glyphs();
    for (i, &px) in active.rgb.iter().enumerate() {
        let x = i % 256;
        let y = i / 256;
        let tile = match (y / 8, x / 8) {
            (10, 13) => Some(27),
            (10, 14) => Some(13),
            _ => None,
        };
        let on_m = tile.is_some_and(|t| glyphs[t][2 * (y % 8)] & (0x80 >> (x % 8)) != 0);
        if is_gold(px) != on_m {
            return Err(format!("pad cursor differs at ({x},{y})"));
        }
    }
    Ok(())
}

/// Cream ink and the shadow under it, on the blue field.
pub fn picture_title(frame: &EmuFrame) -> Result<(), String> {
    picture_field(frame)?;
    let shadow = frame.rgb.iter().filter(|px| is_shadow(**px)).count();
    if shadow < 4 {
        return Err(format!("shadow pixels are {shadow}, expected at least 4"));
    }
    Ok(())
}

/// The editor's note under the draft after B interrupts a turn.
pub(crate) const TERMINAL_STOPPED: &str = "STOPPED  DRAFT KEPT";
/// Row 15 of the editor while the terminal model writes.
pub(crate) const TERMINAL_WRITING_FOOTER: &str = "B STOPS AND KEEPS THE DRAFT";

/// Check a complete text row, including erased cells, after a pad transition.
pub(crate) fn terminal_text_row(frame: &EmuFrame, row: usize, text: &str) -> Result<(), String> {
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) || row >= 28 || text.len() > 31 {
        return Err(format!("invalid terminal row {row} for {text:?} on {}x{} display", active.width, active.height));
    }
    let glyphs = crate::padbench::golden_glyphs();
    for y in 0..8 {
        for x in 0_usize..256 {
            let ch = (x / 8).checked_sub(1).and_then(|col| text.as_bytes().get(col));
            let ink = ch.filter(|c| c.is_ascii_uppercase()).is_some_and(|c| {
                glyphs[usize::from(c - b'A' + 1)][2*y] & (0x80 >> (x % 8)) != 0
            });
            let pixel = active.rgb[(8*row + y)*256+x];
            if (ink && !is_cream(pixel)) || (!ink && !is_field(pixel)) {
                return Err(format!("terminal row {row} differs at x={x}, y={y} for {text:?}"));
            }
        }
    }
    Ok(())
}

/// Exercise held Y, B back to the result, and a second B back to the draft.
pub(crate) fn inspected_turn(
    core: &Path, rom: &[u8], used: u16, draft: &str, input: fn(u32) -> u16,
) -> Result<EmuRun, String> {
    let mut samples = Vec::new();
    let editor = drive_with_budget(core, rom, Some((0x10, 1)),
        Budget::Terminal(used, &mut samples), false, Some(input))?;
    let [finished, inspected, result]: [EmuRun; 3] = samples.try_into()
        .map_err(|_| "missing inspector checkpoints")?;
    let at = finished.frames;
    let picture = inspected.frame.as_ref().ok_or("missing inspector")?;
    terminal_text_row(picture, 2, "CACHE INSPECTOR").map_err(|e| {
        format!(
            "{e}, inspector page {}, ready {}, completed {}, frame {at}",
            inspected.wram[0x542], inspected.wram[0x544], inspected.wram[0x10]
        )
    })?;
    terminal_text_row(picture, 5, "CACHED POSITIONS PER LAYER")?;
    terminal_text_row(picture, 26, "B  RETURN")?;
    let image = crop_black(picture);
    let letters = crate::padbench::golden_glyphs();
    let digits = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 2, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let count = format!("{used:>3}");
    for (layer, label) in ["ONE", "TWO", "THREE", "FOUR", "FIVE"].iter().enumerate() {
        let pos = 0x3210 + 2 * layer;
        if inspected.wram[pos..pos + 2] != used.to_le_bytes() {
            return Err(format!("layer {} has the wrong KV fill", layer + 1));
        }
        for y in 0..8 {
            for x in 0..256 {
                let ink = if (72..200).contains(&x) {
                    let col = x - 72;
                    match y {
                        1 | 4 => matches!(col % 8, 0 | 7),
                        2 => col * 2 < usize::from(used),
                        3 => col * 2 + 1 < usize::from(used),
                        _ => false,
                    }
                } else if (27 * 8..30 * 8).contains(&x) {
                    let c = count.as_bytes()[x / 8 - 27];
                    c.is_ascii_digit()
                        && y < 5
                        && x % 8 < 3
                        && digits[usize::from(c - b'0')][y] & (4 >> (x % 8)) != 0
                } else {
                    (x / 8)
                        .checked_sub(1)
                        .and_then(|col| label.as_bytes().get(col))
                        .is_some_and(|ch| {
                            letters[usize::from(ch - b'A' + 1)][2 * y] & (128 >> (x % 8)) != 0
                        })
                };
                let pixel = image.rgb[((8 + 3 * layer) * 8 + y) * 256 + x];
                if !(if ink {
                    is_cream(pixel)
                } else {
                    is_field(pixel)
                }) {
                    return Err(format!("inspector layer {} differs at {x},{y}", layer + 1));
                }
            }
        }
    }
    let after = result.frame.as_ref().ok_or("missing restored result")?;
    terminal_text_row(after, 1, "B EDIT  Y INSPECT")?;
    let original = crop_black(finished.frame.as_ref().ok_or("missing original result")?);
    if crop_black(after).rgb[16 * 256..] != original.rgb[16 * 256..]
        || result.wram[0x2800..0x3000] != finished.wram[0x2800..0x3000]
        || result.wram[0x4000..] != finished.wram[0x4000..]
    {
        return Err("inspector changed the transcript or cache".into());
    }
    let frame = editor.frame.as_ref().ok_or("missing retained draft")?;
    terminal_text_row(frame, 1, "A TYPE  B ERASE  START RUN")?;
    terminal_text_row(frame, 3, draft)?;
    // B after a finished turn is not an interruption.
    terminal_text_row(frame, 4, "")?;
    if let Some(dir) = std::env::var_os("TOKENS4SNES_SHOT_DIR")
        && crate::hostpath::is_named_core(core, "mesen-s")
    {
        let digest = crate::sfc::sha256_hex(rom);
        let name = format!("terminal-inspector-{}-{draft}.png", &digest[..12]);
        crate::scene_tiles::publish_capture(&image, &Path::new(&dir).join(name))?;
    }
    Ok(finished)
}

pub(crate) use crate::chat_desk::chat_picture;

/// Independently compose the prompt and decoded result in the period font.
#[cfg(test)]
pub(crate) fn legacy_chat_picture(
    frame: &EmuFrame,
    prompt: &str,
    continuation: &str,
    used: usize,
    capacity: usize,
) -> Result<(),String>{
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) {
        return Err("missing terminal framebuffer".into());
    }
    let mut ink = vec![false; 256 * 224];
    let full_label = if used == capacity { "FULL" } else { "" };
    let title = "T4S CHAT V1";
    for (base, start, text) in [(1, 1, "B EDIT"), (2,1,title), (3, 1, prompt), (6, 1, continuation), (24, 1, "CONTEXT"), (24, 26, full_label)] {
        let skipped_rows = text.chars().count().div_ceil(30).saturating_sub(16);
        for (i, c) in text.chars().skip(skipped_rows * 30).enumerate() {
            let col = start + i % 30;
            let row = base + i / 30;
            for y in 0..8 {
                // This capture predates the mixed-case font, so it shows capitals.
                let tile = crate::chat_font::tile(c.to_ascii_uppercase());
                let bits = crate::chat_font::rows(tile).ok_or("missing chat glyph")?[y];
                for x in 0..8 {
                    ink[(8 * row + y) * 256 + 8 * col + x] = bits & (0x80 >> x) != 0;
                }
            }
        }
    }
    for column in 0..128 {
        let x = 9 * 8 + column;
        for row in [1, 4] {
            ink[(24 * 8 + row) * 256 + x] = matches!(column % 8, 0 | 7);
        }
        ink[(24 * 8 + 2) * 256 + x] = column * 2 < used;
        ink[(24 * 8 + 3) * 256 + x] = column * 2 + 1 < used;
    }
    for (i, (&pixel, expected)) in active.rgb.iter().zip(ink).enumerate() {
        if !(if expected {
            is_cream(pixel)
        } else {
            is_field(pixel)
        }) {
            return Err(format!(
                "terminal pixel differs at ({}, {})",
                i % 256,
                i / 256
            ));
        }
    }
    Ok(())
}

pub(crate) fn terminal_picture(
    frame: &EmuFrame,
    prompt: &str,
    continuation: &str,
    used: usize,
    capacity: usize,
) -> Result<(), String> {
    reading_page(frame, prompt, "", Some(continuation), used, capacity)
}

pub(crate) fn reading_page(
    frame: &EmuFrame,
    prompt: &str,
    opening: &str,
    answer: Option<&str>,
    used: usize,
    capacity: usize,
) -> Result<(), String> {
    let continuation = answer.unwrap_or("");
    if prompt.len() > 8 || opening.len() > 28 {
        return Err("terminal heading exceeds row".into());
    }
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) {
        return Err("missing terminal framebuffer".into());
    }
    use crate::reading_room::{ACCENT, INK, backdrop, glyph};
    let mut colors = (0..256 * 224)
        .map(|i| backdrop(i % 256, i / 256))
        .collect::<Vec<_>>();
    let letters = crate::padbench::golden_glyphs();
    let full_label = if used == capacity { "FULL" } else { "" };
    let header = if answer.is_some() {
        "B EDIT"
    } else {
        "B STOP AND KEEP DRAFT"
    };
    for (base, start, text) in [(1, 1, header), (24, 1, "CONTEXT"), (24, 26, full_label)] {
        if answer.is_none() && base == 24 {
            continue;
        }
        for (i, c) in text.bytes().enumerate() {
            if c == b' ' {
                continue;
            }
            for y in 0..8 {
                for x in 0..8 {
                    if letters[usize::from(c - b'A' + 1)][y * 2] & (128 >> x) != 0 {
                        colors[(base * 8 + y) * 256 + 8 * (start + i) + x] = 0x433d;
                    }
                }
            }
        }
    }
    let mut lines = vec![String::new()];
    for c in continuation.chars() {
        let line = lines.last_mut().unwrap();
        if line.chars().count() == 30 {
            let tail = if c == ' ' {
                String::new()
            } else if let Some(at) = line.rfind(' ') {
                line.split_off(at + 1)
            } else {
                String::new()
            };
            lines.push(tail);
        }
        lines.last_mut().unwrap().push(c);
    }
    let mut draw = |row: usize, col: usize, text: &str, color: u16| {
        for (i, c) in text.chars().enumerate() {
            for (y, v) in glyph(c).into_iter().enumerate() {
                for x in 0..8 {
                    if v & (128 >> x) != 0 {
                        colors[(8 * row + y) * 256 + (col + i) * 8 + x] = color;
                    }
                }
            }
        }
    };
    draw(3, 6, prompt, 0x235f);
    draw(
        3,
        19,
        if opening.is_empty() {
            "Free"
        } else if opening.starts_with("The ") {
            "Dialogue"
        } else {
            "Night"
        },
        0x235f,
    );
    draw(5, 1, opening, ACCENT);
    if answer.is_none() {
        draw(14, 1, "Reading your prompt...", INK);
    }
    for (n, line) in lines[lines.len().saturating_sub(16)..].iter().enumerate() {
        let spread = lines.len() < 8 || (lines.len() == 8 && lines[7].chars().count() < 30);
        draw(if spread { 7 + 2 * n } else { 6 + n }, 1, line, INK);
    }
    for column in 0..128 {
        if answer.is_none() {
            break;
        }
        let x = 9 * 8 + column;
        for (y, lit) in [
            (1, matches!(column % 8, 0 | 7)),
            (2, column * 2 < used),
            (3, column * 2 + 1 < used),
            (4, matches!(column % 8, 0 | 7)),
        ] {
            if lit {
                colors[(24 * 8 + y) * 256 + x] = 0x433d;
            }
        }
    }
    for (i, pixel) in active.rgb.iter().enumerate() {
        let (x, y) = (i % 256, i / 256);
        let expected = if (232..248).contains(&x) && (16..48).contains(&y) {
            crate::rune::color(1, x - 24, y + 24).unwrap_or(colors[i])
        } else {
            colors[i]
        };
        for (n, &channel) in pixel.iter().enumerate() {
            if ((((expected >> (n * 5)) & 31) * 255 / 31) as u8).abs_diff(channel) > 8 {
                return Err(format!(
                    "terminal pixel differs at ({x},{y}): expected {expected:04x}, got {pixel:?}"
                ));
            }
        }
    }
    Ok(())
}

/// The field is BGR555 $38C2 and the ink is $433D, however a core expands 5-bit color.
fn picture_field(frame: &EmuFrame) -> Result<(), String> {
    if frame.width < 256 || frame.height < 224 {
        return Err(format!(
            "frame is {}x{}, expected at least 256x224",
            frame.width, frame.height
        ));
    }
    if frame.rgb.len() != (frame.width as usize) * (frame.height as usize) {
        return Err("frame buffer length does not match its size".to_string());
    }
    let mut field = 0_usize;
    let mut ink = 0_usize;
    for px in &frame.rgb {
        if is_field(*px) {
            field += 1;
        }
        if is_cream(*px) {
            ink += 1;
        }
    }
    let n = frame.rgb.len();
    if ink < 20 {
        return Err(format!("cream pixels are {ink}, expected at least 20"));
    }
    if field * 2 < n {
        return Err(format!("field pixels are {field} of {n}"));
    }
    Ok(())
}

pub(crate) fn projection_backdrop(frame: &EmuFrame) -> Result<(), String> {
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) || !active.rgb.iter().all(|&px| is_field(px)) {
        return Err("projection display did not retain the blue 256x224 backdrop".into());
    }
    Ok(())
}

fn is_field(px: [u8; 3]) -> bool {
    let (r, g, b) = (px[0], px[1], px[2]);
    b > 80 && b > r.saturating_add(40) && b > g.saturating_add(20) && r < 40 && g < 80
}

fn is_cream(px: [u8; 3]) -> bool {
    let (r, g, b) = (px[0], px[1], px[2]);
    r > 180 && g > 150 && b > 90 && b < 180 && r > b && g > b
}

fn is_gold(px: [u8; 3]) -> bool {
    let (r, g, b) = (px[0], px[1], px[2]);
    r > 200 && (120..210).contains(&g) && b < 60 && r > g
}

fn is_shadow(px: [u8; 3]) -> bool {
    let (r, g, b) = (px[0], px[1], px[2]);
    (30..80).contains(&b) && r < 16 && g < 30 && b > g
}

pub(crate) struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<[u8; 3]>,
}

/// Drop rows and columns that are entirely black. Overscan is black.
/// The field is not, so the picture stays.
pub(crate) fn crop_black(frame: &EmuFrame) -> RgbImage {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if w == 0 || h == 0 || frame.rgb.len() != w * h {
        return RgbImage {
            width: frame.width,
            height: frame.height,
            rgb: frame.rgb.clone(),
        };
    }
    let row_black = |y: usize| frame.rgb[y * w..(y + 1) * w].iter().all(|px| *px == [0, 0, 0]);
    let mut top = 0;
    while top < h && row_black(top) {
        top += 1;
    }
    let mut bottom = h;
    while bottom > top && row_black(bottom - 1) {
        bottom -= 1;
    }
    if top == bottom {
        return RgbImage {
            width: frame.width,
            height: frame.height,
            rgb: frame.rgb.clone(),
        };
    }
    let col_black = |x: usize| (top..bottom).all(|y| frame.rgb[y * w + x] == [0, 0, 0]);
    let mut left = 0;
    while left < w && col_black(left) {
        left += 1;
    }
    let mut right = w;
    while right > left && col_black(right - 1) {
        right -= 1;
    }
    let mut rgb = Vec::with_capacity((right - left) * (bottom - top));
    for y in top..bottom {
        rgb.extend_from_slice(&frame.rgb[y * w + left..y * w + right]);
    }
    RgbImage {
        width: (right - left) as u32,
        height: (bottom - top) as u32,
        rgb,
    }
}

pub(crate) fn scale_nearest(image: &RgbImage, factor: u32) -> RgbImage {
    let factor = factor.max(1);
    let width = image.width.saturating_mul(factor);
    let height = image.height.saturating_mul(factor);
    let mut rgb = vec![[0, 0, 0]; (width as usize).saturating_mul(height as usize)];
    let src_w = image.width as usize;
    let dst_w = width as usize;
    let step = factor as usize;
    for y in 0..image.height as usize {
        for x in 0..src_w {
            let px = image.rgb[y * src_w + x];
            for dy in 0..step {
                let row = (y * step + dy) * dst_w;
                for dx in 0..step {
                    rgb[row + x * step + dx] = px;
                }
            }
        }
    }
    RgbImage { width, height, rgb }
}

fn bbox(frame: &EmuFrame, keep: impl Fn([u8; 3]) -> bool, margin: i32) -> Result<RgbImage, String> {
    let w = frame.width as i32;
    let h = frame.height as i32;
    if w <= 0 || h <= 0 || frame.rgb.len() != (w as usize) * (h as usize) {
        return Err("frame buffer length does not match its size".to_string());
    }
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = -1;
    let mut max_y = -1;
    for (i, px) in frame.rgb.iter().copied().enumerate() {
        if !keep(px) {
            continue;
        }
        let x = (i % (w as usize)) as i32;
        let y = (i / (w as usize)) as i32;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    if max_x < 0 {
        return Err("the frame has no pixels of that color".to_string());
    }
    let x0 = (min_x - margin).max(0) as usize;
    let y0 = (min_y - margin).max(0) as usize;
    let x1 = (max_x + margin + 1).min(w) as usize;
    let y1 = (max_y + margin + 1).min(h) as usize;
    let width = (x1 - x0) as u32;
    let mut rgb = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        let row = y * (w as usize);
        rgb.extend_from_slice(&frame.rgb[row + x0..row + x1]);
    }
    Ok(RgbImage {
        width,
        height: (y1 - y0) as u32,
        rgb,
    })
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1_u32;
    let mut b = 0_u32;
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(u32::try_from(data.len()).unwrap_or(u32::MAX)).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let sum = crc32(&out[4..]);
    out.extend_from_slice(&sum.to_be_bytes());
    out
}

pub(crate) fn rgb_rows(image: &RgbImage) -> Result<Vec<u8>, String> {
    let width = image.width as usize;
    let height = image.height as usize;
    if width == 0 || height == 0 || image.rgb.len() != width * height {
        return Err("png size does not match its pixels".to_string());
    }
    let mut raw = Vec::with_capacity(height * (1 + width * 3));
    for y in 0..height {
        raw.push(0);
        for px in &image.rgb[y * width..(y + 1) * width] {
            raw.extend_from_slice(px);
        }
    }
    Ok(raw)
}

/// Native captures keep their original stored deflate blocks.
pub(crate) fn encode_png(image: &RgbImage) -> Result<Vec<u8>, String> {
    let raw = rgb_rows(image)?;
    let mut zlib = vec![0x78, 0x01];
    let mut at = 0;
    while at < raw.len() {
        let n = (raw.len() - at).min(65535);
        let last = at + n == raw.len();
        zlib.push(u8::from(last));
        let len = u16::try_from(n).unwrap_or(65535);
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[at..at + n]);
        at += n;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    Ok(rgb_png(image.width, image.height, &zlib))
}

pub(crate) fn rgb_png(width: u32, height: u32, zlib: &[u8]) -> Vec<u8> {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend(png_chunk(b"IHDR", &ihdr));
    png.extend(png_chunk(b"IDAT", zlib));
    png.extend(png_chunk(b"IEND", &[]));
    png
}

fn write_png(path: &Path, image: &RgbImage) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!("{} is a symlink", path.display()));
    }
    let bytes = encode_png(image)?;
    crate::rombuild::publish_file(path, &bytes, true)
}

/// Capture the same two Mesen-S frames as the multi-core emu check.
/// The directory must be a real directory. The names are fixed.
pub(crate) fn diagnostic_shots(repo: &Path, core: &Path, out: &Path) -> Result<(), String> {
    let scratch = crate::scratch::Scratch::new("gallery-boot")?;
    let path = scratch.path().join("blank.sfc");
    rombuild::build_blank(repo, &path, false, false)?;
    let blank = fs::read(path).map_err(|e| e.to_string())?;
    let title = run_frames(core, &blank, 180, false)?.frame.ok_or("missing boot image")?;
    let pad = run_frames(core, &crate::padbench::linked_rom(repo)?, 8, false)?
        .frame.ok_or("missing pad image")?;
    picture_title(&title)?;
    picture_pad(&pad)?;
    write_readme_shots(out, &title, &pad)
}

fn write_readme_shots(dir: &Path, blank: &EmuFrame, pad: &EmuFrame) -> Result<(), String> {
    let meta = fs::symlink_metadata(dir).map_err(|err| format!("shot dir: {err}"))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{} is not a real directory", dir.display()));
    }
    let boot = scale_nearest(&crop_black(blank), 2);
    let pad_full = scale_nearest(&crop_black(pad), 2);
    let title = scale_nearest(&bbox(blank, |px| is_cream(px) || is_shadow(px), 2)?, 8);
    let cursor = scale_nearest(&bbox(pad, is_gold, 2)?, 8);
    write_png(&dir.join("boot.png"), &boot)?;
    write_png(&dir.join("pad.png"), &pad_full)?;
    write_png(&dir.join("title.png"), &title)?;
    write_png(&dir.join("cursor.png"), &cursor)?;
    Ok(())
}

struct KernelJob {
    name: &'static str,
    base: usize,
    /// Bytes after the result words that the bench must leave at zero.
    tail_zeros: usize,
    /// `$0011` is clear and `$0018` equals the result byte count.
    cursor: bool,
    link: fn(&Path) -> Result<Vec<u8>, String>,
    prove: fn(&[u8], &[u8]) -> Result<usize, String>,
}

fn kernel_jobs() -> [KernelJob; 8] {
    [
        KernelJob {
            name: "t0",
            base: 0x0400,
            tail_zeros: 2,
            cursor: false,
            link: crate::t0::linked_rom,
            prove: crate::t0::prove,
        },
        KernelJob {
            name: "math",
            base: 0x0400,
            tail_zeros: 2,
            cursor: false,
            link: crate::mathbench::linked_rom,
            prove: crate::mathbench::prove,
        },
        KernelJob {
            name: "tok",
            base: 0x0400,
            tail_zeros: 0,
            cursor: true,
            link: crate::tokbench::linked_rom,
            prove: crate::tokbench::prove,
        },
        KernelJob {
            name: "scan",
            base: 0x0400,
            tail_zeros: 0,
            cursor: true,
            link: crate::scanbench::linked_rom,
            prove: crate::scanbench::prove,
        },
        KernelJob {
            name: "rescale",
            base: 0x0400,
            tail_zeros: 0,
            cursor: true,
            link: crate::rescalebench::linked_rom,
            prove: crate::rescalebench::prove,
        },
        KernelJob {
            name: "attn",
            base: 0x1200,
            tail_zeros: 0,
            cursor: true,
            link: crate::attnbench::linked_rom,
            prove: crate::attnbench::prove,
        },
        KernelJob {
            name: "av-mix",
            base: 0x1200,
            tail_zeros: 0,
            cursor: true,
            link: crate::attnbench::linked_mix,
            prove: crate::attnbench::prove_mix,
        },
        KernelJob {
            name: "ternary",
            base: 0x0400,
            tail_zeros: 0,
            cursor: true,
            link: crate::ternarybench::linked_rom,
            prove: crate::ternarybench::prove,
        },
    ]
}

/// Compare one core's result bytes to the host window the integer proof already accepted.
fn window_agrees(host: &[u8], core: &[u8], job: &KernelJob, words: usize) -> Result<(), String> {
    let bytes = words
        .checked_mul(2)
        .ok_or_else(|| format!("{} result length overflow", job.name))?;
    let start = job.base;
    let end = start
        .checked_add(bytes)
        .ok_or_else(|| format!("{} result end overflow", job.name))?;
    let tail = end
        .checked_add(job.tail_zeros)
        .ok_or_else(|| format!("{} tail end overflow", job.name))?;
    let host_words = host
        .get(start..end)
        .ok_or_else(|| format!("{} host window is outside WRAM", job.name))?;
    let core_words = core
        .get(start..end)
        .ok_or_else(|| format!("{} core window is outside WRAM", job.name))?;
    if host_words != core_words {
        return Err(window_diff(host_words, core_words, start));
    }
    let core_tail = core
        .get(end..tail)
        .ok_or_else(|| format!("{} core tail is outside WRAM", job.name))?;
    if core_tail.iter().any(|byte| *byte != 0) {
        return Err(format!(
            "{} wrote past the directory at ${end:04X}",
            job.name
        ));
    }
    if job.cursor {
        if core.get(0x0011).copied() != Some(0) {
            return Err(format!("{} set the fault flag", job.name));
        }
        let cursor = usize::from(*core.get(0x0018).ok_or("cursor is outside WRAM")?);
        if cursor != bytes {
            return Err(format!(
                "{} cursor {cursor} does not match {bytes} result bytes",
                job.name
            ));
        }
    }
    Ok(())
}

fn window_diff(host: &[u8], core: &[u8], base: usize) -> String {
    let mut shown = Vec::new();
    let mut n = 0_usize;
    for (i, (want, got)) in host.iter().zip(core.iter()).enumerate() {
        if want != got {
            n += 1;
            if shown.len() < 4 {
                shown.push(format!("${:04X} host {want:02X} core {got:02X}", base + i));
            }
        }
    }
    format!("{n} bytes differ ({})", shown.join(", "))
}

fn cross_kernels(
    repo: &Path,
    present: &[(&str, PathBuf)],
    required: usize,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for job in kernel_jobs() {
        let rom = (job.link)(repo)?;
        let host = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )?;
        if host.wram[0x0010] != 1 {
            return Err(format!("{} host run did not set the done flag", job.name));
        }
        let words = (job.prove)(&rom, &host.wram)?;
        if words == 0 {
            return Err(format!("{} host proof returned no words", job.name));
        }
        let mut saw = 0_usize;
        for (name, path) in present {
            let clear = *name == "snes9x";
            let run = run_core(Path::new(path), &rom, 0x0010, 1, 600, clear)?;
            if run.wram.len() < 0x0444 {
                lines.push(format!("{name} {} does not publish system RAM.", job.name));
                continue;
            }
            window_agrees(&host.wram, &run.wram, &job, words).map_err(|err| {
                format!(
                    "{name} {} result differs from the host core after {} frames. {err}",
                    job.name, run.frames
                )
            })?;
            saw += 1;
            lines.push(format!(
                "{name} {} matched {words} host words at ${:04X} after {} frames. ROM {}. Result {}.",
                job.name, job.base, run.frames, crate::sfc::sha256_hex(&rom),
                hex_bytes(&run.wram[job.base..job.base + words * 2])
            ));
        }
        if saw < required {
            return Err(format!(
                "need {required} cores that publish the {} result window\n{}",
                job.name,
                lines.join("\n")
            ));
        }
    }
    lines.extend(crate::ternarybench::native::verify(repo, present)?);
    Ok(lines)
}

/// Check the eleven title glyphs on tile row 13, starting at pixel 84 after
/// the 4-pixel BG1 scroll, including the one-row shadow.
fn exact_title(frame: &EmuFrame) -> Result<(), String> {
    picture_title(frame)?;
    let active = crop_black(frame);
    if (active.width, active.height) != (256, 224) {
        return Err(format!(
            "unexpected title dimensions {}x{}",
            active.width, active.height
        ));
    }
    const T: [u8; 8] = [0x7c, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0];
    const O: [u8; 8] = [0x38, 0x44, 0x44, 0x44, 0x44, 0x44, 0x38, 0];
    const K: [u8; 8] = [0x44, 0x48, 0x50, 0x60, 0x50, 0x48, 0x44, 0];
    const E: [u8; 8] = [0x7c, 0x40, 0x40, 0x78, 0x40, 0x40, 0x7c, 0];
    const N: [u8; 8] = [0x44, 0x64, 0x54, 0x4c, 0x44, 0x44, 0x44, 0];
    const S: [u8; 8] = [0x3c, 0x40, 0x40, 0x38, 0x04, 0x04, 0x78, 0];
    const FOUR: [u8; 8] = [0x44, 0x44, 0x44, 0x7c, 0x04, 0x04, 0x04, 0];
    let title = [T, O, K, E, N, S, FOUR, S, N, E, S];
    const LEFT: usize = 84;
    for (i, &px) in active.rgb.iter().enumerate() {
        let (x, y) = (i % 256, i / 256);
        let matches = if (LEFT..LEFT + 8 * title.len()).contains(&x) && (104..112).contains(&y) {
            let glyph = title[(x - LEFT) / 8];
            let mask = 0x80 >> ((x - LEFT) % 8);
            let row = y - 104;
            if glyph[row] & mask != 0 {
                is_cream(px)
            } else if row > 0 && glyph[row - 1] & mask != 0 {
                is_shadow(px)
            } else {
                is_field(px)
            }
        } else {
            is_field(px)
        };
        if !matches {
            return Err(format!("title pixel differs at ({x},{y}): {px:?}"));
        }
    }
    Ok(())
}

/// Compare the same seven model-free ROMs and live controller replay on
/// each independent core. Title boots retain ordinary power-on memory.
fn platform_check(repo: &Path, snapshot: &CoreSnapshot, name: &'static str) -> Result<Vec<String>, String> {
    let temp = crate::scratch::Scratch::new("cold-title")?;
    let path = temp.path().join("title.sfc");
    rombuild::build_blank(repo, &path, false, false)?;
    let rom = fs::read(path).map_err(|e| e.to_string())?;
    let core = snapshot.path.as_path();
    let cold = |image: &[u8]| {
        let run = drive_with_budget(
            core, image, None, Budget::ColdTitle(name), false, None::<fn(u32) -> u16>,
        )?;
        exact_title(&run.frame.ok_or("cold boot missing frame")?)
    };
    cold(&rom)?;
    // Swap two title glyphs without changing the histogram or the reset path.
    let marker = b"TOKENS4SNES-BLANK";
    let at = rom
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or("missing title marker")?;
    let mut wrong = rom.clone();
    let start = at.checked_sub(11).ok_or("missing title directory")?;
    if wrong[start..at] != [1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 6] {
        return Err("unexpected title directory".into());
    }
    wrong.swap(start, start + 1);
    crate::sfc::fix_lorom_checksum(&mut wrong)?;
    crate::sfc::inspect(&wrong)?;
    match cold(&wrong) {
        Err(reason) if reason.starts_with("title pixel differs") => {}
        other => return Err(format!("wrong-title control: {other:?}")),
    }
    let clear = name == "snes9x";
    let ram = if clear { "host-cleared WRAM" } else { "mesen-s_ramstate=All 0s" };
    let mut lines = vec![format!(
        "{name} core {}, cold boot, ordinary WRAM, frame 8, title TOKENS4SNES matched. ROM {}, swapped title {} rejected. Kernel cases use {ram}.",
        snapshot.sha256,
        crate::sfc::sha256_hex(&rom),
        crate::sfc::sha256_hex(&wrong)
    )];
    lines.extend(cross_kernels(
        repo,
        &[(name, core.to_path_buf())],
        1,
    )?);
    let planted = |flag| rombuild::diagnostic(repo, "bench_t0.s", &[flag], b"TOKENS4SNES-T0KERNEL\0");
    let wrong_crc = planted("T0_WRONG_CRC")?;
    let corrupt = run_core(core, &wrong_crc, 0x10, 1, 8, clear)?;
    match crate::t0::prove(&wrong_crc, &corrupt.wram) {
        Err(reason) if reason == "t0 result 0: core $FF00, reference $FFFF" => {}
        other => return Err(format!("wrong CRC control: {other:?}")),
    }
    let missing = planted("T0_MISSING_DONE")?;
    match run_core(core, &missing, 0x10, 1, 8, clear) {
        Err(reason) if reason.starts_with("done flag was not set after 8 frames") => {}
        Err(reason) => return Err(format!("missing completion control: {reason}")),
        Ok(_) => return Err("accepted T0 image without completion".into()),
    }
    lines.push(format!(
        "Rejected planted CRC FF00 at $0400 in ROM {} and missing completion in ROM {}.",
        crate::sfc::sha256_hex(&wrong_crc), crate::sfc::sha256_hex(&missing),
    ));
    lines.push(controller_check(repo, core, clear)?);
    lines.push(crate::macbench::vblank_interrupt(repo, core)?);
    lines.push(crate::int_replies::intent::synthetic(repo, core)?);
    Ok(lines)
}

pub fn mesen_s_check(repo: &Path, core: &Path) -> Result<String, String> {
    let snapshot = CoreSnapshot::new(core)?;
    let mut lines = platform_check(repo, &snapshot, "mesen-s")?;
    lines.push(crate::projection::synthetic_phrase_editor(repo, &snapshot.path)?);
    Ok(lines.join("\n"))
}

pub fn snes9x_check(repo: &Path, core: &Path) -> Result<String, String> {
    let snapshot = CoreSnapshot::new(core)?;
    let core = snapshot.path.as_path();
    let mut lines = platform_check(repo, &snapshot, "snes9x")?;
    lines.push(crate::projection::synthetic_terminal(repo, core)?);
    lines.push(crate::projection::synthetic_prefix(repo, core)?);
    lines.push(crate::sound::check(repo, core)?);
    lines.push(crate::notice::verify(repo, core, None)?);
    lines.push(crate::maker::check(repo, core)?);
    lines.push(crate::lifecycle::check(repo, Some(core))?);
    lines.push(crate::phrase::check(repo, Some(core))?);
    for language in [crate::midnight::Language::English, crate::midnight::Language::Japanese] {
        lines.push(crate::midnight::verify(repo, core, language, None)?);
    }
    Ok(lines.join("\n"))
}

pub fn check(repo: &Path) -> Result<String, String> {
    let present = installed_cores();
    if present.len() < 2 {
        return Err(
            "need two libretro cores among snes9x, mesen-s, and bsnes. Set TOKENS4SNES_LIBRETRO, or install the libraries on PATH or in /usr/lib/libretro. This verb is local."
                .to_string(),
        );
    }
    let mac = macbench::linked_rom(repo)?;
    let host = Cpu::run(
        &mac,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if host.wram[0x0010] != 1 {
        return Err("host matrix bench did not set the done flag".to_string());
    }
    let expect = host.wram[0x0400..MAC_RESULTS_END].to_vec();
    let mut lines = Vec::new();
    let mut matched = 0_usize;
    let mut mac_parts: Vec<Vec<u64>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut mac_short: Vec<Vec<bool>> = vec![Vec::new(); MAC_SPANS.len()];
    for (name, path) in &present {
        // Snes9x fills work RAM with $55 unless the harness clears it. Mesen-S
        // loses the system-RAM pointer if it is touched before the first frame,
        // so only Snes9x is cleared here. The "All 0s" option covers Mesen-S.
        let clear = *name == "snes9x";
        let run = run_core(path, &mac, 0x0010, 1, 600, clear)?;
        if run.wram.len() < MAC_RESULTS_END {
            lines.push(format!(
                "{name} does not publish system RAM. The result table was not read."
            ));
            continue;
        }
        let got = &run.wram[0x0400..MAC_RESULTS_END];
        if !records_match(&expect, got) {
            return Err(format!(
                "{name} matrix result differs from the host core after {} frames. {}",
                run.frames,
                mismatch(&expect, got, &run.wram)
            ));
        }
        let mut detail = Vec::new();
        for (i, span) in MAC_SPANS[..MAC_SPANS.len() - 1].iter().enumerate() {
            let start = &run.wram[span.from..span.from + 4];
            let end = &run.wram[span.to..span.to + 4];
            match hv_measure(start, end) {
                Some(n) => {
                    mac_parts[i].push(n);
                    if let Some(flag) = hv_counts_short_scanline(start, end) {
                        mac_short[i].push(flag);
                    }
                    detail.push(format!(
                        "{}={n} ({} to {})",
                        span.name,
                        hex_bytes(start),
                        hex_bytes(end)
                    ));
                }
                None => detail.push(format!(
                    "{} unread {} to {}",
                    span.name,
                    hex_bytes(start),
                    hex_bytes(end)
                )),
            }
        }
        let clocks = outer_latches(&run.wram);
        let bank = if run.wram[0x000E] == 0 {
            "slow path"
        } else {
            "fast path"
        };
        matched += 1;
        lines.push(format!(
            "{name} matched the host result records in {} frames on the {bank} ({clocks}). {}",
            run.frames,
            detail.join("; ")
        ));
    }
    if matched < 2 {
        return Err(format!(
            "need two cores that publish system RAM\n{}",
            lines.join("\n")
        ));
    }
    let mac_pairs: Vec<(&str, &[u64])> = MAC_SPANS
        .iter()
        .zip(mac_parts.iter())
        .map(|(span, part)| (span.name, part.as_slice()))
        .collect();
    lines.push(mac_sentence(&mac_pairs));
    let mac_marks = span_marks(MAC_SPANS, &mac_parts, &mac_short);
    let mac_short_note = short_line_note(&mac_marks);
    if !mac_short_note.is_empty() {
        lines.push(mac_short_note);
    }
    // The fast image sets MEMSEL and jumps to bank $80. Mesen-S loses its
    // system-RAM pointer if work RAM is touched before the first frame, so
    // this image does not use the $000E mailbox.
    let fast_rom = macbench::linked_fast_rom(repo)?;
    let fast_host = Cpu::run(
        &fast_rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if fast_host.wram[0x0014] != 0x80 || fast_host.wram[0x0010] != 1 {
        return Err(format!(
            "fast-path image bank {:02X} done {:02X}",
            fast_host.wram[0x0014], fast_host.wram[0x0010]
        ));
    }
    let fast_expect = fast_host.wram[0x0400..MAC_RESULTS_END].to_vec();
    let mut fast_matched = 0_usize;
    let mut fast_parts: Vec<Vec<u64>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut fast_short: Vec<Vec<bool>> = vec![Vec::new(); MAC_SPANS.len()];
    for (name, path) in &present {
        let clear = *name == "snes9x";
        let run = run_core(Path::new(path), &fast_rom, 0x0010, 1, 600, clear)?;
        if run.wram.len() < MAC_RESULTS_END {
            lines.push(format!(
                "{name} fast-path image does not publish system RAM. The result table was not read."
            ));
            continue;
        }
        if run.wram[0x0014] != 0x80 {
            return Err(format!(
                "{name} fast-path image stored bank {:02X}, expected 80",
                run.wram[0x0014]
            ));
        }
        let got = &run.wram[0x0400..MAC_RESULTS_END];
        if !records_match(&fast_expect, got) {
            return Err(format!(
                "{name} fast-path result differs from the host core after {} frames. {}",
                run.frames,
                mismatch(&fast_expect, got, &run.wram)
            ));
        }
        let mut detail = Vec::new();
        for (i, span) in MAC_SPANS[..MAC_SPANS.len() - 1].iter().enumerate() {
            let start = &run.wram[span.from..span.from + 4];
            let end = &run.wram[span.to..span.to + 4];
            match hv_measure(start, end) {
                Some(n) => {
                    fast_parts[i].push(n);
                    if let Some(flag) = hv_counts_short_scanline(start, end) {
                        fast_short[i].push(flag);
                    }
                    detail.push(format!(
                        "{}={n} ({} to {})",
                        span.name,
                        hex_bytes(start),
                        hex_bytes(end)
                    ));
                }
                None => detail.push(format!(
                    "{} unread {} to {}",
                    span.name,
                    hex_bytes(start),
                    hex_bytes(end)
                )),
            }
        }
        let clocks = outer_latches(&run.wram);
        fast_matched += 1;
        lines.push(format!(
            "{name} matched the fast-path image in {} frames (bank {:02X}, {clocks}). {}",
            run.frames,
            run.wram[0x0014],
            detail.join("; ")
        ));
    }
    if fast_matched < 2 {
        return Err(format!(
            "need two cores that publish the fast-path image\n{}",
            lines.join("\n")
        ));
    }
    let fast_pairs: Vec<(&str, &[u64])> = MAC_SPANS
        .iter()
        .zip(fast_parts.iter())
        .map(|(span, part)| (span.name, part.as_slice()))
        .collect();
    lines.push(format!(
        "Fast-path image, bank $80, one reset phase. {}",
        mac_sentence(&fast_pairs)
    ));
    let fast_marks = span_marks(MAC_SPANS, &fast_parts, &fast_short);
    let fast_short_note = short_line_note(&fast_marks);
    if !fast_short_note.is_empty() {
        lines.push(fast_short_note);
    }
    let default_rows = host.wram[0x0400..MAC_RESULTS_END].to_vec();
    for &spin in &macbench::SPIN_COUNTS {
        let rom = macbench::linked_spin_rom(repo, spin)?;
        let spun = Cpu::run(
            &rom,
            &RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )?;
        if spun.wram[0x0010] != 1 || spun.wram[0x0014] != 0 {
            return Err(format!(
                "spin {spin} bank {:02X} done {:02X}",
                spun.wram[0x0014], spun.wram[0x0010]
            ));
        }
        if spun.wram[0x0400..MAC_RESULTS_END] != default_rows {
            return Err(format!(
                "spin {spin} dot product differs from the default image"
            ));
        }
        if spun.clocks <= host.clocks {
            return Err(format!(
                "spin {spin} host clocks {} are not above the default image {}",
                spun.clocks, host.clocks
            ));
        }
        record_spin(&mut lines, &present, &rom, &default_rows, spin)?;
    }
    let field_rom = macbench::linked_field_rom(repo)?;
    let field_host = Cpu::run(
        &field_rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if field_host.wram[0x0010] != 1 || field_host.wram[0x0014] != 0 || field_host.wram[0x000E] != 0
    {
        return Err(format!(
            "field image bank {:02X} flag {:02X} done {:02X}",
            field_host.wram[0x0014], field_host.wram[0x000E], field_host.wram[0x0010]
        ));
    }
    if field_host.wram[0x0400..MAC_RESULTS_END] != default_rows {
        return Err("field image dot product differs from the default image".to_string());
    }
    if field_host.clocks <= host.clocks {
        return Err(format!(
            "field image host clocks {} are not above the default image {}",
            field_host.clocks, host.clocks
        ));
    }
    for latch in macbench::FIELD_LATCHES {
        let at = macbench::field_addr(latch);
        if field_host.wram[at] != 0 {
            return Err(format!(
                "host field byte at {at:04X} is {:02X}, expected 0",
                field_host.wram[at]
            ));
        }
    }
    record_field(&mut lines, &present, &field_rom, &default_rows)?;
    let blank = rombuild::build_blank(repo, &repo.join("build/blank.sfc"), true, false)?;
    let image = fs::read(repo.join("build/blank.sfc")).map_err(|e| format!("read blank rom: {e}"))?;
    let _ = blank;
    let mut blank_mesen = None;
    for (name, path) in &present {
        let run = run_frames(Path::new(path), &image, 180, false)?;
        let frame = run.frame.ok_or_else(|| format!("{name} drew no frame"))?;
        picture_title(&frame).map_err(|e| format!("{name} blank ROM: {e}"))?;
        lines.push(format!(
            "{name} blank ROM is cream on a blue field at {}x{}",
            frame.width, frame.height
        ));
        if *name == "mesen-s" {
            blank_mesen = Some(frame);
        }
    }
    let pad = crate::padbench::linked_rom(repo)?;
    let pad_host = Cpu::run(
        &pad,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    let mut pad_ram = 0_usize;
    let mut pad_spans = Vec::new();
    let mut pad_short = Vec::new();
    let mut pad_mesen = None;
    for (name, path) in &present {
        let clear = *name == "snes9x";
        let run = run_frames(Path::new(path), &pad, 8, clear)?;
        let frame = run.frame.ok_or_else(|| format!("{name} pad screen drew no frame"))?;
        if run.wram.len() >= 0x1000 {
            if run.wram[0x0800..0x1000] != pad_host.wram[0x0800..0x1000] {
                return Err(format!(
                    "{name} pad nametable differs from the host core after {} frames",
                    run.frames
                ));
            }
            picture_pad(&frame).map_err(|err| format!("{name} pad screen: {err}"))?;
            let start = &run.wram[0x0600..0x0604];
            let end = &run.wram[0x0604..0x0608];
            let clocks = hv_measure(start, end).ok_or_else(|| {
                format!(
                    "{name} pad H/V latch is not a counter (start {} end {}). A zero read is not a latch and not a console time.",
                    hex_bytes(start),
                    hex_bytes(end)
                )
            })?;
            let short = hv_counts_short_scanline(start, end).ok_or_else(|| {
                format!(
                    "{name} pad H/V latch is not a counter (start {} end {}). A zero read is not a latch and not a console time.",
                    hex_bytes(start),
                    hex_bytes(end)
                )
            })?;
            pad_ram += 1;
            pad_spans.push(clocks);
            pad_short.push(short);
            lines.push(format!(
                "{name} pad screen matches the host nametable and shows cream and gold at {}x{}. The VRAM upload is {clocks} master clocks from the H/V latch (start {} end {}). That is a latch, not a console time and not a seconds-per-token figure.",
                frame.width,
                frame.height,
                hex_bytes(start),
                hex_bytes(end)
            ));
        } else {
            picture_pad(&frame).map_err(|err| format!("{name} pad screen: {err}"))?;
            lines.push(format!(
                "{name} pad screen shows cream and gold at {}x{}. It does not publish system RAM.",
                frame.width, frame.height
            ));
        }
        if *name == "mesen-s" {
            pad_mesen = Some(frame);
        }
    }
    if pad_ram < 2 {
        return Err(format!(
            "need two cores that publish the pad nametable\n{}",
            lines.join("\n")
        ));
    }
    let mut upload = if pad_spans.windows(2).all(|pair| pair[0] == pair[1]) {
        format!(
            "The pad VRAM upload is {} master clocks from the H/V latch on every core that published it.",
            pad_spans[0]
        )
    } else {
        "The pad VRAM upload spans differ by core, so this run does not publish one number.".to_string()
    };
    let pad_note = short_line_note(&[("the pad VRAM upload", pad_spans.as_slice(), pad_short.as_slice())]);
    if !pad_note.is_empty() {
        upload.push(' ');
        upload.push_str(&pad_note);
    }
    let agent = crate::agentbench::linked_rom(repo)?;
    let agent_host = Cpu::run(
        &agent,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if agent_host.wram[0x0010] != 1 {
        return Err("host agent loop did not set the done flag".to_string());
    }
    let mut tails = Vec::new();
    let mut fills = Vec::new();
    let mut inits = Vec::new();
    let mut clears = Vec::new();
    let mut loads = Vec::new();
    let mut choices = Vec::new();
    let mut pres = Vec::new();
    let mut apps = Vec::new();
    let mut asms = Vec::new();
    let mut notes = Vec::new();
    let mut step0s = Vec::new();
    let mut step1s = Vec::new();
    let mut rests = Vec::new();
    let mut bodies = Vec::new();
    let mut outers = Vec::new();
    for (name, path) in &present {
        let clear = *name == "snes9x";
        let run = run_core(Path::new(path), &agent, 0x0010, 1, 600, clear)?;
        if run.wram.len() < 0x07F8 {
            lines.push(format!("{name} agent loop does not publish system RAM."));
            continue;
        }
        if run.wram[0x0400..0x0700] != agent_host.wram[0x0400..0x0700] {
            return Err(format!(
                "{name} agent loop records differ from the host core after {} frames",
                run.frames
            ));
        }
        if run.wram[0x0700] != 0 || run.wram[0x0701] != 0 {
            return Err(format!("{name} agent loop wrote past the records"));
        }
        let tail_b = &run.wram[0x07B8..0x07BC];
        let fill_b = &run.wram[0x07BC..0x07C0];
        let zero_b = &run.wram[0x07C0..0x07C4];
        let load_b = &run.wram[0x07C4..0x07C8];
        let pre_b = &run.wram[0x07D0..0x07D4];
        let app_b = &run.wram[0x07D4..0x07D8];
        let asm_b = &run.wram[0x07D8..0x07DC];
        let open = &run.wram[0x07E8..0x07EC];
        let mark0 = &run.wram[0x07E0..0x07E4];
        let mark1 = &run.wram[0x07E4..0x07E8];
        let close = &run.wram[0x07EC..0x07F0];
        let outer_open = &run.wram[0x07F0..0x07F4];
        let outer_close = &run.wram[0x07F4..0x07F8];
        let tail = require_span(name, "opening latch", open, tail_b)?;
        let fill = require_span(name, "word clear", tail_b, fill_b)?;
        let init = require_span(name, "init", fill_b, zero_b)?;
        let clear = require_span(name, "clear", open, zero_b)?;
        let load = require_span(name, "load", zero_b, load_b)?;
        let choice = require_span(name, "choice", load_b, pre_b)?;
        let preamble = require_span(name, "preamble", open, pre_b)?;
        let append = require_span(name, "append", pre_b, app_b)?;
        let assemble = require_span(name, "assemble", app_b, asm_b)?;
        let note = require_span(name, "note", asm_b, mark0)?;
        let step0 = require_span(name, "first step", open, mark0)?;
        let step1 = require_span(name, "second step", mark0, mark1)?;
        let rest = require_span(name, "rest of the procedure", mark1, close)?;
        let body = require_span(name, "round procedure", open, close)?;
        let outer = require_span(name, "outer pair", outer_open, outer_close)?;
        expect_sum(name, "clear", &[tail, fill, init], clear)?;
        expect_sum(name, "preamble", &[clear, load, choice], preamble)?;
        expect_sum(name, "first step", &[preamble, append, assemble, note], step0)?;
        expect_sum(name, "round procedure", &[step0, step1, rest], body)?;
        tails.push(tail);
        fills.push(fill);
        inits.push(init);
        clears.push(clear);
        loads.push(load);
        choices.push(choice);
        pres.push(preamble);
        apps.push(append);
        asms.push(assemble);
        notes.push(note);
        step0s.push(step0);
        step1s.push(step1);
        rests.push(rest);
        bodies.push(body);
        outers.push(outer);
        lines.push(format!(
            "{name} agent loop records match the host after {} frames. The opening latch is {tail} master clocks (start {} end {}). The 48-word zero is {fill} (start {} end {}). The init is {init} (start {} end {}). The clear is {clear} (start {} end {}). The load is {load} (start {} end {}). The choice is {choice} (start {} end {}). The preamble is {preamble} (start {} end {}). The append is {append} (start {} end {}). The assemble is {assemble} (start {} end {}). The note is {note} (start {} end {}). Step 1 is {step0} (start {} end {}). Step 2 is {step1} (start {} end {}). The rest of the procedure is {rest} (start {} end {}). The round procedure is {body} (start {} end {}). The outer pair is {outer} (start {} end {}). That is a latch of the script, not a model trace, not a console time, and not a seconds-per-token figure.",
            run.frames,
            hex_bytes(open),
            hex_bytes(tail_b),
            hex_bytes(tail_b),
            hex_bytes(fill_b),
            hex_bytes(fill_b),
            hex_bytes(zero_b),
            hex_bytes(open),
            hex_bytes(zero_b),
            hex_bytes(zero_b),
            hex_bytes(load_b),
            hex_bytes(load_b),
            hex_bytes(pre_b),
            hex_bytes(open),
            hex_bytes(pre_b),
            hex_bytes(pre_b),
            hex_bytes(app_b),
            hex_bytes(app_b),
            hex_bytes(asm_b),
            hex_bytes(asm_b),
            hex_bytes(mark0),
            hex_bytes(open),
            hex_bytes(mark0),
            hex_bytes(mark0),
            hex_bytes(mark1),
            hex_bytes(mark1),
            hex_bytes(close),
            hex_bytes(open),
            hex_bytes(close),
            hex_bytes(outer_open),
            hex_bytes(outer_close)
        ));
    }
    if outers.len() < 2 {
        return Err(format!(
            "need two cores that publish the agent loop latch\n{}",
            lines.join("\n")
        ));
    }
    lines.extend(cross_kernels(repo, &present, 2)?);
    let round = round_sentence(&[
        ("the opening latch", &tails),
        ("the 48-word zero", &fills),
        ("the init", &inits),
        ("the clear", &clears),
        ("the load", &loads),
        ("the choice", &choices),
        ("the preamble", &pres),
        ("the append", &apps),
        ("the assemble", &asms),
        ("the note", &notes),
        ("the first step", &step0s),
        ("the second step", &step1s),
        ("the rest of the procedure", &rests),
        ("the round procedure", &bodies),
        ("the outer pair", &outers),
    ]);
    let mut shots = String::new();
    if let Ok(dir) = std::env::var("TOKENS4SNES_SHOT_DIR") {
        let blank_frame = blank_mesen.ok_or("mesen-s drew no blank frame")?;
        let pad_frame = pad_mesen.ok_or("mesen-s drew no pad frame")?;
        write_readme_shots(Path::new(&dir), &blank_frame, &pad_frame)?;
        shots = " Wrote four mesen-s frames. They are not a game and not a model run.".to_string();
    }
    Ok(format!(
        "emu: {} cores, {matched} published the result table and matched the host integer rows. A core that returns no system RAM is not a result. The blank ROM shows cream ink and a shadow on a blue field. The pad screen shows that field and ink, and a gold cursor. That picture is an emulator framebuffer, not a console photo. H/V clocks are the latch, not a console time and not a seconds-per-token figure. {upload} It is not the matrix bench. {round} It is not the five-station model round. The kernel windows for t0, math, tok, scan, rescale, attn, av-mix, and ternary matched the host integer reference on every core that published system RAM. Each matrix row has its own H/V latch. A span is one number only when the cores agree. A second image forces bank $80 at reset. That image is one start phase. A span that includes all of scanline 240 is named and not corrected. Two counted spins delay the first latch on the slow path. Each spin is one start phase. A separate image stores the field byte beside each latch. Those spans are a different harness and are not corrected. Issue #22 stays open.{shots}\n{}",
        present.len(),
        lines.join("\n")
    ))
}

fn expect_sum(name: &str, which: &str, parts: &[u64], total: u64) -> Result<(), String> {
    let sum: u64 = parts.iter().copied().sum();
    if sum != total {
        return Err(format!(
            "{name} agent loop {which} spans {parts:?} sum to {sum}, not {total}"
        ));
    }
    Ok(())
}

fn require_span(name: &str, which: &str, start: &[u8], end: &[u8]) -> Result<u64, String> {
    hv_measure(start, end).ok_or_else(|| {
        format!(
            "{name} agent loop {which} H/V latch is not a counter (start {} end {}). A zero read is not a latch and not a console time.",
            hex_bytes(start),
            hex_bytes(end)
        )
    })
}

// The outer endpoints can repeat after a whole frame. Even equal values
// on two cores cannot establish an elapsed time for this pair.
fn outer_latches(wram: &[u8]) -> String {
    format!("outer H/V {} to {}, elapsed frames unrecorded",
        hex_bytes(&wram[0x20..0x24]), hex_bytes(&wram[0x50..0x54]))
}

fn span_marks<'a>(
    spans: &'a [MacSpan],
    clocks: &'a [Vec<u64>],
    short: &'a [Vec<bool>],
) -> Vec<(&'a str, &'a [u64], &'a [bool])> {
    spans
        .iter()
        .zip(clocks.iter())
        .zip(short.iter())
        .map(|((span, clocks), short)| (span.name, clocks.as_slice(), short.as_slice()))
        .collect()
}

/// Names agreed spans that contain all of scanline 240. The clock number stays.
/// A span whose cores disagree about that line is named and not corrected.
fn short_line_note(parts: &[(&str, &[u64], &[bool])]) -> String {
    short_line_text(parts, false)
}

fn short_line_text(parts: &[(&str, &[u64], &[bool])], field_stored: bool) -> String {
    let mut crossed = Vec::new();
    let mut split = Vec::new();
    for (name, clocks, flags) in parts {
        if clocks.len() < 2 || flags.len() != clocks.len() {
            continue;
        }
        if !clocks[1..].iter().all(|span| *span == clocks[0]) {
            continue;
        }
        if flags.iter().all(|flag| *flag) {
            crossed.push(*name);
        } else if flags.iter().any(|flag| *flag) {
            split.push(*name);
        }
    }
    let mut out = String::new();
    if !crossed.is_empty() {
        if field_stored {
            out.push_str(
                "These agreed spans include all of scanline 240. The field byte is stored beside the latch. SNESdev Timing says that line is 1360 master clocks on an odd NTSC field with interlace off. This run does not correct the number: ",
            );
        } else {
            out.push_str(
                "These agreed spans include all of scanline 240. SNESdev Timing says that line is 1360 master clocks on an odd NTSC field with interlace off. This latch does not store the field, so the number is not corrected: ",
            );
        }
        out.push_str(&crossed.join(", "));
        out.push('.');
    }
    if !split.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(
            "The cores do not agree that these spans include all of scanline 240, so this run does not correct them: ",
        );
        out.push_str(&split.join(", "));
        out.push('.');
    }
    out
}

fn record_spin(
    lines: &mut Vec<String>,
    present: &[(&str, PathBuf)],
    rom: &[u8],
    expect: &[u8],
    spin: u16,
) -> Result<(), String> {
    let mut parts: Vec<Vec<u64>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut short: Vec<Vec<bool>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut matched = 0_usize;
    for (name, path) in present {
        let clear = *name == "snes9x";
        let run = run_core(Path::new(path), rom, 0x0010, 1, 600, clear)?;
        if run.wram.len() < MAC_RESULTS_END {
            lines.push(format!(
                "{name} spin image does not publish system RAM. The result table was not read."
            ));
            continue;
        }
        if run.wram[0x0014] != 0 {
            return Err(format!(
                "{name} spin image stored bank {:02X}",
                run.wram[0x0014]
            ));
        }
        let got = &run.wram[0x0400..MAC_RESULTS_END];
        if !records_match(expect, got) {
            return Err(format!(
                "{name} spin-{spin} result differs from the host core after {} frames. {}",
                run.frames,
                mismatch(expect, got, &run.wram)
            ));
        }
        let mut detail = Vec::new();
        for (i, span) in MAC_SPANS[..MAC_SPANS.len() - 1].iter().enumerate() {
            let start = &run.wram[span.from..span.from + 4];
            let end = &run.wram[span.to..span.to + 4];
            match hv_measure(start, end) {
                Some(n) => {
                    parts[i].push(n);
                    if let Some(flag) = hv_counts_short_scanline(start, end) {
                        short[i].push(flag);
                    }
                    detail.push(format!(
                        "{}={n} ({} to {})",
                        span.name,
                        hex_bytes(start),
                        hex_bytes(end)
                    ));
                }
                None => detail.push(format!(
                    "{} unread {} to {}",
                    span.name,
                    hex_bytes(start),
                    hex_bytes(end)
                )),
            }
        }
        let clocks = outer_latches(&run.wram);
        matched += 1;
        lines.push(format!(
            "{name} matched the spin-{spin} image in {} frames (bank 00, {clocks}). {}",
            run.frames,
            detail.join("; ")
        ));
    }
    if matched < 2 {
        return Err(format!(
            "need two cores that publish the spin-{spin} image\n{}",
            lines.join("\n")
        ));
    }
    let pairs: Vec<(&str, &[u64])> = MAC_SPANS
        .iter()
        .zip(parts.iter())
        .map(|(span, part)| (span.name, part.as_slice()))
        .collect();
    lines.push(format!(
        "Spin image, {spin} counts before the first latch, slow path, one start phase. {}",
        mac_sentence(&pairs)
    ));
    let marks = span_marks(MAC_SPANS, &parts, &short);
    let note = short_line_note(&marks);
    if !note.is_empty() {
        lines.push(note);
    }
    Ok(())
}

fn record_field(
    lines: &mut Vec<String>,
    present: &[(&str, PathBuf)],
    rom: &[u8],
    expect: &[u8],
) -> Result<(), String> {
    let mut parts: Vec<Vec<u64>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut short: Vec<Vec<bool>> = vec![Vec::new(); MAC_SPANS.len()];
    let mut field_rows: Vec<Vec<u8>> = Vec::new();
    let mut matched = 0_usize;
    for (name, path) in present {
        let clear = *name == "snes9x";
        let run = run_core(Path::new(path), rom, 0x0010, 1, 600, clear)?;
        if run.wram.len() < MAC_RESULTS_END {
            lines.push(format!(
                "{name} field image does not publish system RAM. The result table was not read."
            ));
            continue;
        }
        if run.wram[0x0014] != 0 || run.wram[0x000E] != 0 {
            return Err(format!(
                "{name} field image stored bank {:02X} flag {:02X}",
                run.wram[0x0014], run.wram[0x000E]
            ));
        }
        let got = &run.wram[0x0400..MAC_RESULTS_END];
        if !records_match(expect, got) {
            return Err(format!(
                "{name} field result differs from the host core after {} frames. {}",
                run.frames,
                mismatch(expect, got, &run.wram)
            ));
        }
        let mut detail = Vec::new();
        for (i, span) in MAC_SPANS[..MAC_SPANS.len() - 1].iter().enumerate() {
            let start = &run.wram[span.from..span.from + 4];
            let end = &run.wram[span.to..span.to + 4];
            match hv_measure(start, end) {
                Some(n) => {
                    parts[i].push(n);
                    if let Some(flag) = hv_counts_short_scanline(start, end) {
                        short[i].push(flag);
                    }
                    let place = match (hv_counters(start), hv_counters(end)) {
                        (Some((hs, vs)), Some((he, ve))) => {
                            format!(", H {hs} V {vs} to H {he} V {ve}")
                        }
                        _ => String::new(),
                    };
                    detail.push(format!(
                        "{}={n} ({} to {}{place})",
                        span.name,
                        hex_bytes(start),
                        hex_bytes(end)
                    ));
                }
                None => detail.push(format!(
                    "{} unread {} to {}",
                    span.name,
                    hex_bytes(start),
                    hex_bytes(end)
                )),
            }
        }
        let mut stored = Vec::with_capacity(macbench::FIELD_LATCHES.len());
        let mut field_text = Vec::new();
        for latch in macbench::FIELD_LATCHES {
            let at = macbench::field_addr(latch);
            let byte = run.wram[at];
            stored.push(byte);
            field_text.push(format!("${at:04X}={byte:02X}"));
        }
        field_rows.push(stored);
        let clocks = outer_latches(&run.wram);
        matched += 1;
        lines.push(format!(
            "{name} matched the field image in {} frames (bank 00, {clocks}). {} Field bytes {}.",
            run.frames,
            detail.join("; "),
            field_text.join(" ")
        ));
    }
    if matched < 2 {
        return Err(format!(
            "need two cores that publish the field image\n{}",
            lines.join("\n")
        ));
    }
    let pairs: Vec<(&str, &[u64])> = MAC_SPANS
        .iter()
        .zip(parts.iter())
        .map(|(span, part)| (span.name, part.as_slice()))
        .collect();
    lines.push(format!(
        "Field image, slow path, one reset phase. {}",
        mac_sentence(&pairs)
    ));
    let marks = span_marks(MAC_SPANS, &parts, &short);
    let note = short_line_text(&marks, true);
    if !note.is_empty() {
        lines.push(note);
    }
    lines.push(field_report(&field_rows));
    Ok(())
}

fn field_report(rows: &[Vec<u8>]) -> String {
    if rows.len() < 2 || rows.iter().any(|row| row.len() != macbench::FIELD_LATCHES.len()) {
        return "The field bytes were not read on two cores.".to_string();
    }
    let mut agreed = Vec::new();
    let mut split = Vec::new();
    let mut outside = false;
    for (i, latch) in macbench::FIELD_LATCHES.iter().enumerate() {
        let bit = rows[0][i] >> 7;
        if rows[1..].iter().any(|row| row[i] != rows[0][i]) {
            outside = true;
        }
        if rows[1..].iter().all(|row| row[i] >> 7 == bit) {
            agreed.push(format!("${latch:04X}={bit}"));
        } else {
            split.push(format!("${latch:04X}"));
        }
    }
    let mut changed = Vec::new();
    for span in MAC_SPANS {
        let Some(from) = macbench::FIELD_LATCHES.iter().position(|latch| *latch == span.from) else {
            continue;
        };
        let Some(to) = macbench::FIELD_LATCHES.iter().position(|latch| *latch == span.to) else {
            continue;
        };
        let start = rows[0][from] >> 7;
        let end = rows[0][to] >> 7;
        let ends_agree = rows[1..]
            .iter()
            .all(|row| row[from] >> 7 == start && row[to] >> 7 == end);
        if ends_agree && start != end {
            changed.push(format!(
                "{} (${:04X}={start} to ${:04X}={end})",
                span.name, span.from, span.to
            ));
        }
    }
    let mut out = String::from(
        "Field bytes are $213F beside each latch, at $0040 plus the latch address. SNESdev PPU registers calls bit 7 the interlace field and says the read clears the counter latch and the counter byte selectors. These spans are a different harness. ",
    );
    if !agreed.is_empty() {
        out.push_str("Bit 7 agrees beside these latches: ");
        out.push_str(&agreed.join(", "));
        out.push('.');
    }
    if !split.is_empty() {
        if !agreed.is_empty() {
            out.push(' ');
        }
        out.push_str("The cores do not agree on bit 7 beside these latches: ");
        out.push_str(&split.join(", "));
        out.push('.');
    }
    if changed.is_empty() && split.is_empty() {
        out.push_str(" Bit 7 does not change between those latches.");
    } else if !changed.is_empty() {
        out.push_str(" Bit 7 changes across: ");
        out.push_str(&changed.join(", "));
        out.push('.');
    }
    if outside {
        out.push_str(" The stored bytes differ outside bit 7. This run uses only bit 7.");
    } else {
        out.push_str(" The stored bytes match on both cores.");
    }
    out.push_str(
        " This run does not treat bit 7 as the short-scanline field, and it does not correct a span.",
    );
    out
}

fn mac_sentence(parts: &[(&str, &[u64])]) -> String {
    let mut published = Vec::new();
    let mut open = Vec::new();
    for (name, spans) in parts {
        if *name == "whole bench" { continue; }
        if spans.len() >= 2 && spans[1..].iter().all(|span| *span == spans[0]) {
            published.push(format!("{name} is {} master clocks", spans[0]));
        } else {
            open.push(*name);
        }
    }
    let mut out = String::new();
    if published.is_empty() {
        out.push_str(
            "No H/V span of the matrix bench agrees across cores, so this run does not publish one number.",
        );
    } else {
        out.push_str("Agreed H/V spans of the matrix bench: ");
        out.push_str(&published.join(", "));
        out.push('.');
    }
    if !open.is_empty() {
        if !published.is_empty() {
            out.push(' ');
        }
        out.push_str(
            "These matrix spans differ by core, so this run does not publish one number for them: ",
        );
        out.push_str(&open.join(", "));
        out.push('.');
    }
    out.push_str(" A published span is not a per-MAC figure and not a console time.");
    out
}

fn round_sentence(parts: &[(&str, &[u64])]) -> String {
    let mut published = Vec::new();
    let mut open = Vec::new();
    for (name, spans) in parts {
        if spans.len() >= 2 && spans[1..].iter().all(|span| *span == spans[0]) {
            published.push(format!("{name} is {} master clocks", spans[0]));
        } else {
            open.push(*name);
        }
    }
    let mut out = String::new();
    if published.is_empty() {
        out.push_str(
            "No H/V span of the scripted round agrees across cores, so this run does not publish one number.",
        );
    } else {
        out.push_str("Agreed H/V spans of the script: ");
        out.push_str(&published.join(", "));
        out.push('.');
    }
    if !open.is_empty() {
        if !published.is_empty() {
            out.push(' ');
        }
        out.push_str(
            "These spans differ by core, so this run does not publish one number for them: ",
        );
        out.push_str(&open.join(", "));
        out.push('.');
    }
    out
}

fn records_match(expect: &[u8], got: &[u8]) -> bool {
    expect == got && RECORD_AT.iter().all(|&at| at + 4 <= expect.len())
}

fn mismatch(expect: &[u8], got: &[u8], wram: &[u8]) -> String {
    let mut at = Vec::new();
    for (i, (a, b)) in expect.iter().zip(got.iter()).enumerate() {
        if a != b && at.len() < 6 {
            at.push(format!(
                "${:04X} host {a:02X} core {b:02X}",
                0x0400 + i
            ));
        }
    }
    let mail = wram.get(0x0E..0x28).unwrap_or(&[]);
    let mut hex = String::new();
    for byte in mail {
        hex.push_str(&format!("{byte:02X}"));
    }
    format!("{} mailbox {hex}", at.join(", "))
}

pub(crate) fn run_core(
    core: &Path,
    rom: &[u8],
    done: usize,
    value: u8,
    max_frames: u32,
    clear_wram: bool,
) -> Result<EmuRun, String> {
    drive(
        core,
        rom,
        Some((done, value)),
        max_frames,
        clear_wram,
        None,
    )
}

fn run_frames(core: &Path, rom: &[u8], frames: u32, clear_wram: bool) -> Result<EmuRun, String> {
    drive(core, rom, None, frames, clear_wram, None)
}

pub(crate) fn drive(
    core_path: &Path,
    rom: &[u8],
    done: Option<(usize, u8)>,
    max_frames: u32,
    clear_wram: bool,
    pad_replay: Option<fn(u32) -> u16>,
) -> Result<EmuRun, String> {
    drive_with_budget(core_path, rom, done, Budget::Frames(max_frames), clear_wram, pad_replay)
}

pub(crate) fn drive_pad(core: &Path, rom: &[u8], done: Option<(usize, u8)>, frames: u32, buttons: impl Fn(u32) -> u16) -> Result<EmuRun, String> {
    drive_with_budget(core, rom, done, Budget::Frames(frames), false, Some(buttons))
}

pub(crate) fn drive_battery(core: &Path, rom: &[u8], frames: u32, buttons: impl Fn(u32) -> u16, save: &mut [u8]) -> Result<EmuRun, String> {
    drive_with_budget(core, rom, None, Budget::Battery(frames, save), false, Some(buttons))
}

pub(crate) fn drive_battery_until(core: &Path, rom: &[u8], done: (usize, u8), frames: u32, buttons: impl Fn(u32) -> u16, save: &mut [u8]) -> Result<EmuRun, String> {
    drive_with_budget(core, rom, Some(done), Budget::Battery(frames, save), false, Some(buttons))
}

// libretro exposes one callback set per loaded core; serialize the host and PCM state.
static EMU_SESSION: Mutex<()> = Mutex::new(());

/// Run from reset to `fork_at`, capture a full core save state via
/// `retro_serialize`, and replay each `(end_frame, buttons)` fork from that
/// exact snapshot. Cuts multi-frame commit-bracket replays by ~10x while
/// keeping identical from-reset CPU/PPU/WRAM/VRAM/SRAM state at `fork_at`.
pub(crate) fn drive_forks(
    core_path: &Path,
    rom: &[u8],
    battery: Option<&[u8]>,
    fork_at: u32,
    prefix_pad: impl Fn(u32) -> u16,
    forks: &[(u32, &dyn Fn(u32) -> u16)],
) -> Result<Vec<(EmuRun, Vec<u8>)>, String> {
    if forks.iter().any(|&(end, _)| end <= fork_at) {
        return Err("fork end frame must be greater than fork_at".into());
    }
    let _session = EMU_SESSION.lock().map_err(|_| "emulator session lock")?;
    let temp = crate::scratch::Scratch::new("emu-fork")?;
    let scratch = temp.path();
    let rom_path = scratch.join("rom.sfc");
    fs::write(&rom_path, rom).map_err(|e| format!("write rom: {e}"))?;
    let system = CString::new(scratch.to_str().ok_or("scratch path")?).map_err(|_| "dir")?;
    let save = system.clone();
    {
        let mut host = HOST.lock().map_err(|_| "emu lock")?;
        *host = Some(HostState {
            cold_title: false,
            system_dir: Box::leak(system.into_boxed_c_str()),
            save_dir: Box::leak(save.into_boxed_c_str()),
            pixels: Vec::new(),
            width: 0,
            height: 0,
            format: 0,
            log: Vec::new(),
            buttons: 0,
        });
    }
    let loaded = load_core(core_path)?;
    let outcome = unsafe { execute_forks(&loaded, &rom_path, rom, battery, fork_at, &prefix_pad, forks) };
    unsafe { (loaded.fns.deinit)() };
    loader::close(loaded.handle);
    outcome
}

/// Interactive screen-only libretro session with save-state branching (#70 Route Finder).
/// Intentionally exposes ZERO WRAM/SRAM memory accessors so route exploration depends
/// strictly on public framebuffer pixels and ordinary controller inputs.
pub(crate) struct SearchCore {
    _session: std::sync::MutexGuard<'static, ()>,
    _temp: crate::scratch::Scratch,
    loaded: Loaded,
    state_size: usize,
}

impl SearchCore {
    pub(crate) fn open(core_path: &Path, rom: &[u8]) -> Result<Self, String> {
        let session = EMU_SESSION.lock().map_err(|_| "emulator session lock")?;
        let temp = crate::scratch::Scratch::new("emu-search")?;
        let scratch = temp.path();
        let rom_path = scratch.join("rom.sfc");
        fs::write(&rom_path, rom).map_err(|e| format!("write rom: {e}"))?;
        let system = CString::new(scratch.to_str().ok_or("scratch path")?).map_err(|_| "dir")?;
        let save = system.clone();
        {
            let mut host = HOST.lock().map_err(|_| "emu lock")?;
            *host = Some(HostState {
                cold_title: false,
                system_dir: Box::leak(system.into_boxed_c_str()),
                save_dir: Box::leak(save.into_boxed_c_str()),
                pixels: Vec::new(),
                width: 0,
                height: 0,
                format: 0,
                log: Vec::new(),
                buttons: 0,
            });
        }
        let loaded = load_core(core_path)?;
        unsafe {
            (loaded.fns.set_environment)(Some(environment));
            (loaded.fns.init)();
            (loaded.fns.set_video)(Some(video));
            (loaded.fns.set_audio)(Some(audio));
            (loaded.fns.set_audio_batch)(Some(audio_batch));
            (loaded.fns.set_input_poll)(Some(poll_input));
            (loaded.fns.set_input_state)(Some(input_state));
        }
        let mut info = RetroSystemInfo {
            library_name: ptr::null(),
            library_version: ptr::null(),
            valid_extensions: ptr::null(),
            need_fullpath: false,
            block_extract: false,
        };
        unsafe { (loaded.fns.get_system_info)(&mut info) };
        let path = CString::new(rom_path.to_str().ok_or("rom path")?).map_err(|_| "rom path")?;
        let game = RetroGameInfo {
            path: path.as_ptr(),
            data: if info.need_fullpath { ptr::null() } else { rom.as_ptr() },
            size: if info.need_fullpath { 0 } else { rom.len() },
            meta: ptr::null(),
        };
        if !unsafe { (loaded.fns.load_game)(&game) } {
            unsafe { (loaded.fns.deinit)() };
            loader::close(loaded.handle);
            return Err(format!("core rejected the ROM ({})", tail_log()));
        }
        let snes9x = !info.library_name.is_null()
            && unsafe { CStr::from_ptr(info.library_name) }
                .to_bytes()
                .eq_ignore_ascii_case(b"snes9x");
        unsafe { (loaded.fns.set_port)(0, DEVICE_JOYPAD) };
        match power_on() {
            PowerOn::Zero => {}
            mode if snes9x => {
                if let Err(e) = fill_power_on(&loaded, mode) {
                    unsafe {
                        (loaded.fns.unload)();
                        (loaded.fns.deinit)();
                    }
                    loader::close(loaded.handle);
                    return Err(e);
                }
            }
            _ => {}
        }
        let state_size = unsafe { (loaded.fns.serialize_size)() };
        if state_size == 0 {
            unsafe {
                (loaded.fns.unload)();
                (loaded.fns.deinit)();
            }
            loader::close(loaded.handle);
            return Err("core does not expose save-state serialization".into());
        }
        Ok(Self {
            _session: session,
            _temp: temp,
            loaded,
            state_size,
        })
    }

    pub(crate) fn step(&mut self, buttons: u16) -> Result<(), String> {
        if let Some(host) = HOST.lock().map_err(|_| "emu lock")?.as_mut() {
            host.buttons = buttons;
        }
        unsafe { (self.loaded.fns.run)() };
        Ok(())
    }

    pub(crate) fn frame(&self) -> Result<EmuFrame, String> {
        let guard = HOST.lock().map_err(|_| "emu lock")?;
        let host = guard.as_ref().ok_or("missing emulator host state")?;
        if host.width == 0 || host.pixels.is_empty() {
            return Err("core has not rendered a video frame yet".into());
        }
        Ok(EmuFrame {
            width: host.width,
            height: host.height,
            rgb: decode_pixels(host.format, host.width, host.height, &host.pixels),
        })
    }

    pub(crate) fn save_state(&self) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; self.state_size];
        if !unsafe { (self.loaded.fns.serialize)(buf.as_mut_ptr().cast(), self.state_size) } {
            return Err("core refused save-state snapshot".into());
        }
        Ok(buf)
    }

    pub(crate) fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        if state.len() != self.state_size {
            return Err(format!(
                "save-state size mismatch: got {}, expected {}",
                state.len(),
                self.state_size
            ));
        }
        if !unsafe { (self.loaded.fns.unserialize)(state.as_ptr().cast(), self.state_size) } {
            return Err("core rejected save-state restore".into());
        }
        Ok(())
    }
}

impl Drop for SearchCore {
    fn drop(&mut self) {
        unsafe {
            (self.loaded.fns.unload)();
            (self.loaded.fns.deinit)();
        }
        loader::close(self.loaded.handle);
    }
}

unsafe fn execute_forks(
    loaded: &Loaded,
    rom_path: &Path,
    rom: &[u8],
    battery: Option<&[u8]>,
    fork_at: u32,
    prefix_pad: &dyn Fn(u32) -> u16,
    forks: &[(u32, &dyn Fn(u32) -> u16)],
) -> Result<Vec<(EmuRun, Vec<u8>)>, String> {
    unsafe {
        (loaded.fns.set_environment)(Some(environment));
        (loaded.fns.init)();
        (loaded.fns.set_video)(Some(video));
        (loaded.fns.set_audio)(Some(audio));
        (loaded.fns.set_audio_batch)(Some(audio_batch));
        (loaded.fns.set_input_poll)(Some(poll_input));
        (loaded.fns.set_input_state)(Some(input_state));
    }
    let mut info = RetroSystemInfo {
        library_name: ptr::null(),
        library_version: ptr::null(),
        valid_extensions: ptr::null(),
        need_fullpath: false,
        block_extract: false,
    };
    unsafe { (loaded.fns.get_system_info)(&mut info) };
    let path = CString::new(rom_path.to_str().ok_or("rom path")?).map_err(|_| "rom path")?;
    let game = RetroGameInfo {
        path: path.as_ptr(),
        data: if info.need_fullpath { ptr::null() } else { rom.as_ptr() },
        size: if info.need_fullpath { 0 } else { rom.len() },
        meta: ptr::null(),
    };
    if !unsafe { (loaded.fns.load_game)(&game) } {
        return Err(format!("core rejected the ROM ({})", tail_log()));
    }
    let snes9x = !info.library_name.is_null()
        && unsafe { CStr::from_ptr(info.library_name) }.to_bytes().eq_ignore_ascii_case(b"snes9x");
    let result = run_forks_loaded(loaded, battery, fork_at, prefix_pad, forks, snes9x);
    unsafe { (loaded.fns.unload)() };
    result
}

fn run_forks_loaded(
    loaded: &Loaded,
    battery: Option<&[u8]>,
    fork_at: u32,
    prefix_pad: &dyn Fn(u32) -> u16,
    forks: &[(u32, &dyn Fn(u32) -> u16)],
    snes9x: bool,
) -> Result<Vec<(EmuRun, Vec<u8>)>, String> {
    unsafe { (loaded.fns.set_port)(0, DEVICE_JOYPAD) };
    match power_on() {
        PowerOn::Zero => {}
        mode if snes9x => fill_power_on(loaded, mode)?,
        _ => {}
    }
    if let Some(save) = battery {
        let ptr = battery_ptr(loaded, save.len())?;
        unsafe { ptr::copy_nonoverlapping(save.as_ptr(), ptr, save.len()) };
    }
    for f in 0..fork_at {
        if let Some(host) = HOST.lock().map_err(|_| "emu lock")?.as_mut() {
            host.buttons = prefix_pad(f);
        }
        unsafe { (loaded.fns.run)() };
    }
    let size = unsafe { (loaded.fns.serialize_size)() };
    let mut state = vec![0u8; size];
    if size == 0 || !unsafe { (loaded.fns.serialize)(state.as_mut_ptr().cast(), size) } {
        return Err("core refused save-state snapshot at fork point".into());
    }
    let mut fork_sram = vec![0u8; battery.map_or(0, <[u8]>::len)];
    if !fork_sram.is_empty() {
        read_battery(loaded, &mut fork_sram)?;
    }
    let mut out = Vec::with_capacity(forks.len());
    for &(end_frame, buttons) in forks {
        if !unsafe { (loaded.fns.unserialize)(state.as_ptr().cast(), size) } {
            return Err("core rejected save-state restore at fork point".into());
        }
        if !fork_sram.is_empty() {
            let ptr = battery_ptr(loaded, fork_sram.len())?;
            unsafe { ptr::copy_nonoverlapping(fork_sram.as_ptr(), ptr, fork_sram.len()) };
        }
        for f in fork_at..end_frame {
            if let Some(host) = HOST.lock().map_err(|_| "emu lock")?.as_mut() {
                host.buttons = buttons(f);
            }
            unsafe { (loaded.fns.run)() };
        }
        let wram = with_wram(loaded, |bytes| bytes.to_vec())?;
        let mut sram_out = vec![0u8; fork_sram.len()];
        if !sram_out.is_empty() {
            read_battery(loaded, &mut sram_out)?;
        }
        out.push((finish(end_frame, wram), sram_out));
    }
    Ok(out)
}

/// Run from reset and record the first 1-based field showing any non-black pixel.
/// When `done` is `None`, stops immediately on that first visible field.
pub(crate) fn probe_cold_boot(
    core: &Path,
    rom: &[u8],
    done: Option<(usize, u8)>,
    max_fields: u32,
    buttons: impl Fn(u32) -> u16,
) -> Result<(Option<u32>, EmuRun), String> {
    let mut first_visible = None;
    let stop_on_visible = done.is_none();
    let run = drive_with_budget(
        core,
        rom,
        done,
        Budget::ColdBoot { max_fields, first_visible: &mut first_visible, stop_on_visible },
        false,
        Some(buttons),
    )?;
    Ok((first_visible, run))
}

#[derive(Default)]
pub(crate) struct AudioTrace {
    pub sample_rate: f64,
    pub samples: Vec<[i16; 2]>,
    pub ends: Vec<usize>,
    pub views: Vec<(u32, EmuFrame)>,
}
static RECORD_AUDIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PCM: Mutex<Vec<[i16; 2]>> = Mutex::new(Vec::new());
/// Stereo frames one run may record. A whole song raises it for its run.
static PCM_CAP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(SHORT_PCM_CAP);
const SHORT_PCM_CAP: usize = 1_000_000;
/// Six minutes at the highest rate a pinned core reports.
const SONG_PCM_CAP: usize = 6 * 60 * 96_000;

pub(crate) fn drive_audio(
    core: &Path,
    rom: &[u8],
    frames: u32,
    buttons: fn(u32) -> u16,
) -> Result<(EmuRun, AudioTrace), String> {
    drive_audio_views(core, rom, frames, buttons, &[])
}

pub(crate) fn drive_audio_views(
    core: &Path,
    rom: &[u8],
    frames: u32,
    buttons: impl Fn(u32) -> u16,
    checkpoints: &[u32],
) -> Result<(EmuRun, AudioTrace), String> {
    drive_audio_window(core, rom, 0, frames, buttons, checkpoints)
}

/// Run an uninterrupted prefix, then retain at most 600 fields of PCM.
/// Checkpoint numbers are absolute fields; trace ends index the captured window.
pub(crate) fn drive_audio_window(
    core: &Path, rom: &[u8], prefix: u32, count: u32,
    buttons: impl Fn(u32) -> u16, checkpoints: &[u32],
) -> Result<(EmuRun, AudioTrace), String> {
    if prefix > 12_000 || count > 600 {
        return Err("audio window exceeds lead-in or PCM budget".into());
    }
    let frames = prefix + count;
    if checkpoints.len() > 32 || checkpoints.iter().any(|&frame| frame <= prefix || frame > frames) {
        return Err("invalid audio/video capture checkpoints".into());
    }
    let mut trace = AudioTrace::default();
    let run = drive_with_budget(
        core,
        rom,
        None,
        Budget::Audio(frames, prefix, &mut trace, checkpoints),
        false,
        Some(buttons),
    );
    Ok((run?, trace))
}

/// Record a whole song from power-on: at most 24000 fields (400 s) and 64
/// checkpoints. The PCM cap returns to the short default afterwards.
pub(crate) fn drive_audio_song(
    core: &Path, rom: &[u8], frames: u32,
    buttons: impl Fn(u32) -> u16, checkpoints: &[u32],
) -> Result<(EmuRun, AudioTrace), String> {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            PCM_CAP.store(SHORT_PCM_CAP, std::sync::atomic::Ordering::Release);
        }
    }
    if frames > 24_000 || checkpoints.len() > 64 || checkpoints.iter().any(|&f| f == 0 || f > frames) {
        return Err("invalid song recording request".into());
    }
    let _restore = Restore;
    PCM_CAP.store(SONG_PCM_CAP, std::sync::atomic::Ordering::Release);
    let mut trace = AudioTrace::default();
    let run = drive_with_budget(
        core,
        rom,
        None,
        Budget::Audio(frames, 0, &mut trace, checkpoints),
        false,
        Some(buttons),
    );
    Ok((run?, trace))
}

type FrameObserver<'a> = &'a mut dyn FnMut(u32, &[u8]) -> Result<(), String>;

pub(crate) fn drive_observed(
    core: &Path,
    rom: &[u8],
    buttons: impl Fn(u32) -> u16,
    observe: FrameObserver<'_>,
) -> Result<EmuRun, String> {
    drive_observed_until(core, rom, (0x10, 1), 12000, buttons, observe)
}

pub(crate) fn drive_observed_until(
    core: &Path,
    rom: &[u8],
    done: (usize, u8),
    max_fields: u32,
    buttons: impl Fn(u32) -> u16,
    observe: FrameObserver<'_>,
) -> Result<EmuRun, String> {
    drive_with_budget(core, rom, Some(done), Budget::Observed(max_fields, observe), false, Some(buttons))
}

/// Observe completed fields in order during one uninterrupted controller replay.
/// Only the requested WRAM prefix and the current framebuffer are copied.
pub(crate) fn drive_pad_checkpoints(
    core: &Path, rom: &[u8], buttons: impl Fn(u32) -> u16, fields: &[u32],
    wram_prefix: usize, mut observe: impl FnMut(&EmuRun) -> Result<(), String>,
) -> Result<(), String> {
    let &last = fields.last().ok_or("empty pad checkpoint list")?;
    if fields[0] == 0 || fields.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err("pad checkpoint fields must increase from a positive field".into());
    }
    let budget = Budget::PadCheckpoints { last, remaining: fields, wram_prefix, observe: &mut observe };
    drive_with_budget(core, rom, None, budget, false, Some(buttons)).map(|_| ())
}

/// A feedback player sees the completed field and can send an ordinary
/// controller mask on subsequent fields. No RAM, ROM or emulator handle
/// is passed to its observation callback. None ends the replay.
type ScreenObserver<'a> = &'a mut dyn FnMut(u32, &EmuFrame) -> Result<Option<u32>, String>;

pub(crate) fn drive_screen_player(
    core: &Path, rom: &[u8], max_fields: u32, buttons: impl Fn(u32) -> u16,
    observe: ScreenObserver<'_>,
) -> Result<(), String> {
    drive_with_budget(core, rom, None, Budget::ScreenPlayer(max_fields, observe), false, Some(buttons)).map(|_| ())
}

type WatchObserver<'a> = &'a mut dyn FnMut(u32, &[u8], &[[i16; 2]]) -> Result<(), String>;

/// One cold boot with the pad released. Borrow WRAM and drain the audio
/// after each field so that even a multi-day run has a fixed storage bound.
pub(crate) fn drive_unattended(
    core: &Path, rom: &[u8], fields: u32, observe: WatchObserver<'_>,
) -> Result<(f64, f64), String> {
    let mut info = RetroAvInfo::default();
    drive_with_budget(
        core, rom, None, Budget::Watch(fields, observe, &mut info), false, Some(|_| 0),
    )?;
    if !(45.0..=65.0).contains(&info.fps) || !(8000.0..=192000.0).contains(&info.sample_rate) {
        return Err(format!("invalid core timing {} Hz, {} Hz PCM", info.fps, info.sample_rate));
    }
    Ok((info.fps, info.sample_rate))
}

#[derive(Default)]
pub(crate) struct RegionInfo {
    pub name: String,
    pub region: u32,
    pub fps: f64,
}

/// Query a running game, after the core has had a chance to auto-detect the region.
pub(crate) fn region_boot(core: &Path, rom: &[u8]) -> Result<(EmuRun, RegionInfo), String> {
    let mut info = RegionInfo::default();
    let run = drive_with_budget(core, rom, None, Budget::Region(&mut info), false, Some(|_| 1 << 8))?;
    Ok((run, info))
}

enum Budget<'a> {
    Region(&'a mut RegionInfo),
    Watch(u32, WatchObserver<'a>, &'a mut RetroAvInfo),
    ScreenPlayer(u32, ScreenObserver<'a>),
    ColdBoot {
        max_fields: u32,
        first_visible: &'a mut Option<u32>,
        stop_on_visible: bool,
    },
    PadCheckpoints {
        last: u32,
        remaining: &'a [u32],
        wram_prefix: usize,
        observe: &'a mut dyn FnMut(&EmuRun) -> Result<(), String>,
    },
    Observed(u32, FrameObserver<'a>),
    ColdTitle(&'static str),
    Terminal(u16, &'a mut Vec<EmuRun>),
    Audio(u32, u32, &'a mut AudioTrace, &'a [u32]),
    Battery(u32, &'a mut [u8]),
    Frames(u32),
    Sequence(u16),
}

pub(crate) fn drive_sequence(
    core: &Path,
    rom: &[u8],
    positions: u16,
    clear_wram: bool,
    buttons: Option<fn(u32) -> u16>,
) -> Result<EmuRun, String> {
    drive_with_budget(core, rom, Some((0x10, 1)), Budget::Sequence(positions), clear_wram, buttons)
}

fn drive_with_budget(
    core_path: &Path,
    rom: &[u8],
    done: Option<(usize, u8)>,
    budget: Budget<'_>,
    clear_wram: bool,
    pad_replay: Option<impl Fn(u32) -> u16>,
) -> Result<EmuRun, String> {
    let _session = EMU_SESSION.lock().map_err(|_| "emulator session lock")?;
    let temp = crate::scratch::Scratch::new("emu")?;
    let scratch = temp.path();
    let rom_path = scratch.join("rom.sfc");
    fs::write(&rom_path, rom).map_err(|e| format!("write rom: {e}"))?;
    let system = CString::new(scratch.to_str().ok_or("scratch path")?).map_err(|_| "dir")?;
    let save = system.clone();
    {
        let mut host = HOST.lock().map_err(|_| "emu lock")?;
        *host = Some(HostState {
            cold_title: matches!(budget, Budget::ColdTitle(_)),
            system_dir: Box::leak(system.into_boxed_c_str()),
            save_dir: Box::leak(save.into_boxed_c_str()),
            pixels: Vec::new(),
            width: 0,
            height: 0,
            format: 0,
            log: Vec::new(),
            buttons: 0,
        });
    }
    let loaded = load_core(core_path)?;
    let pad = pad_replay.as_ref().map(|f| f as &dyn Fn(u32) -> u16);
    let outcome = unsafe { execute(&loaded, &rom_path, rom, done, budget, clear_wram, pad) };
    unsafe { (loaded.fns.deinit)() };
    loader::close(loaded.handle);
    outcome
}

struct Loaded {
    handle: *mut c_void,
    fns: CoreFns,
}

/// Keep the exact core bytes used by a digest-bearing replay until all runs finish.
pub(crate) struct CoreSnapshot {
    _directory: crate::scratch::Scratch,
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
}

impl CoreSnapshot {
    pub(crate) fn new(selected: &Path) -> Result<Self, String> {
        let name = selected.file_name().ok_or("expected a local core filename")?;
        let bytes = crate::sfc::read_capped(selected, 128 * 1024 * 1024)?;
        let directory = crate::scratch::Scratch::new("core")?;
        let copy = directory.path().join(name);
        fs::write(&copy, &bytes).map_err(|e| format!("snapshot {}: {e}", selected.display()))?;
        let path = copy.plain_canonicalize().map_err(|e| format!("resolve core snapshot: {e}"))?;
        Ok(Self { _directory: directory, path, sha256: crate::sfc::sha256_hex(&bytes) })
    }
}

fn load_core(path: &Path) -> Result<Loaded, String> {
    // dlopen treats a bare filename as a library search. Every CLI core
    // argument names a local file, including a name relative to the cwd.
    let path = path.plain_canonicalize().map_err(|e| format!("resolve core {}: {e}", path.display()))?;
    // The core stays mapped until execute returns. Symbols are used only inside that window.
    let handle = loader::open(&path)?;
    let fns = unsafe {
        CoreFns {
            init: sym(handle, "retro_init")?,
            deinit: sym(handle, "retro_deinit")?,
            get_system_info: sym(handle, "retro_get_system_info")?,
            get_av_info: sym(handle, "retro_get_system_av_info")?,
            set_environment: sym(handle, "retro_set_environment")?,
            set_video: sym(handle, "retro_set_video_refresh")?,
            set_audio: sym(handle, "retro_set_audio_sample")?,
            set_audio_batch: sym(handle, "retro_set_audio_sample_batch")?,
            set_input_poll: sym(handle, "retro_set_input_poll")?,
            set_input_state: sym(handle, "retro_set_input_state")?,
            load_game: sym(handle, "retro_load_game")?,
            unload: sym(handle, "retro_unload_game")?,
            run: sym(handle, "retro_run")?,
            set_port: sym(handle, "retro_set_controller_port_device")?,
            memory_data: sym(handle, "retro_get_memory_data")?,
            memory_size: sym(handle, "retro_get_memory_size")?,
            serialize_size: sym(handle, "retro_serialize_size")?,
            serialize: sym(handle, "retro_serialize")?,
            unserialize: sym(handle, "retro_unserialize")?,
        }
    };
    let version: RetroApiVersion = unsafe { sym(handle, "retro_api_version")? };
    let api = unsafe { version() };
    if api != 1 {
        loader::close(handle);
        return Err(format!("libretro api {api} from {}", path.display()));
    }
    Ok(Loaded { handle, fns })
}

unsafe fn sym<T>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let c_name = CString::new(name).map_err(|_| "symbol")?;
    let ptr = loader::symbol(handle, &c_name).map_err(|e| format!("missing {name}: {e}"))?;
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

unsafe fn execute(
    loaded: &Loaded,
    rom_path: &Path,
    rom: &[u8],
    done: Option<(usize, u8)>,
    budget: Budget<'_>,
    clear_wram: bool,
    pad: Option<&dyn Fn(u32) -> u16>,
) -> Result<EmuRun, String> {
    unsafe {
        // Mesen-S stores the refresh callback on an object created in retro_init.
        // The environment callback is set first so init can ask for directories.
        (loaded.fns.set_environment)(Some(environment));
        (loaded.fns.init)();
        if matches!(budget, Budget::Watch(..)) {
            // Still let the core render. Watch only consumes game state and PCM.
            unsafe extern "C" fn discard(_: *const c_void, _: u32, _: u32, _: usize) {}
            (loaded.fns.set_video)(Some(discard));
        } else {
            (loaded.fns.set_video)(Some(video));
        }
        (loaded.fns.set_audio)(Some(audio));
        (loaded.fns.set_audio_batch)(Some(audio_batch));
        (loaded.fns.set_input_poll)(Some(poll_input));
        (loaded.fns.set_input_state)(Some(input_state));
    }
    let mut info = RetroSystemInfo {
        library_name: ptr::null(),
        library_version: ptr::null(),
        valid_extensions: ptr::null(),
        need_fullpath: false,
        block_extract: false,
    };
    unsafe { (loaded.fns.get_system_info)(&mut info) };
    if let Budget::ColdTitle(expected) = budget {
        if info.library_name.is_null() {
            return Err("core omitted its library name".into());
        }
        let actual = unsafe { CStr::from_ptr(info.library_name) };
        if !actual.to_bytes().eq_ignore_ascii_case(expected.as_bytes()) {
            return Err(format!("expected {expected} for cold title, loaded {actual:?}"));
        }
    }
    let path = CString::new(rom_path.to_str().ok_or("rom path")?).map_err(|_| "rom path")?;
    let game = RetroGameInfo {
        path: path.as_ptr(),
        data: if info.need_fullpath { ptr::null() } else { rom.as_ptr() },
        size: if info.need_fullpath { 0 } else { rom.len() },
        meta: ptr::null(),
    };
    let loaded_ok = unsafe { (loaded.fns.load_game)(&game) };
    if !loaded_ok {
        return Err(format!("core rejected the ROM ({})", tail_log()));
    }
    // Snes9x exposes live WRAM and VRAM before the first frame. Mesen-S does
    // not, and takes its power-on contents from a core option instead.
    let snes9x = !info.library_name.is_null()
        && unsafe { CStr::from_ptr(info.library_name) }.to_bytes().eq_ignore_ascii_case(b"snes9x");
    let outcome = run_loaded(loaded, done, budget, clear_wram, pad, snes9x);
    unsafe { (loaded.fns.unload)() };
    outcome
}

fn run_loaded(
    loaded: &Loaded,
    done: Option<(usize, u8)>,
    mut budget: Budget<'_>,
    clear_wram: bool,
    pad: Option<&dyn Fn(u32) -> u16>,
    snes9x: bool,
) -> Result<EmuRun, String> {
    struct StopCapture;
    impl Drop for StopCapture {
        fn drop(&mut self) {
            RECORD_AUDIO.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    let capture = match &budget {
        Budget::Audio(_, prefix, ..) => Some(*prefix == 0),
        Budget::Watch(..) => Some(true),
        _ => None,
    };
    let _capture = if let Some(enabled) = capture {
        PCM.lock().map_err(|_| "audio lock")?.clear();
        RECORD_AUDIO.store(enabled, std::sync::atomic::Ordering::Release);
        Some(StopCapture)
    } else {
        None
    };
    unsafe { (loaded.fns.set_port)(0, DEVICE_JOYPAD) };
    // Do not ask Mesen-S for system RAM before the first frame. That call makes
    // later queries stay at size 0. Snes9x fills work RAM with $55 at load, and
    // the pointer is already live, so the clear below runs only for that core.
    match power_on() {
        PowerOn::Zero if clear_wram => wipe_wram(loaded),
        PowerOn::Zero => {}
        mode if snes9x => fill_power_on(loaded, mode)?,
        // Mesen-S fills all five memories from its ramstate option.
        _ => {}
    }
    // Long attention visits all earlier keys at each position. Bound each
    // individual layer/classifier transition and the whole run separately.
    const STAGE_FRAMES: u32 = 1500;
    if let Budget::Battery(_, save) = &budget {
        let ptr = battery_ptr(loaded, save.len())?;
        unsafe { ptr::copy_nonoverlapping(save.as_ptr(), ptr, save.len()) };
    }
    let max_frames = match budget {
        Budget::Battery(frames, _) | Budget::Audio(frames, ..) | Budget::Observed(frames, _) => frames,
        Budget::ColdBoot { max_fields, .. } => max_fields,
        Budget::PadCheckpoints { last, .. } | Budget::ScreenPlayer(last, _) => last,
        Budget::ColdTitle(_) | Budget::Region(_) => 8,
        Budget::Frames(n) | Budget::Watch(n, ..) => n,
        Budget::Sequence(n) => u32::from(n) * 6 * STAGE_FRAMES,
        Budget::Terminal(n, _) => u32::from(n) * 6 * STAGE_FRAMES + 56,
    };
    let mut next_screen = 8u32;
    let mut inspector_start: Option<u32> = None;
    let mut previous_stage = 0;
    let mut stage_frame = 0;
    let mut frames = 0_u32;
    while frames < max_frames {
        if let Some(buttons) = pad
            && let Some(host) = HOST.lock().map_err(|_| "emu lock")?.as_mut()
        {
            host.buttons = match inspector_start.map(|start| frames - start) {
                Some(8..=18) => 1 << 1,
                Some(26..=30 | 40..=45) => 1,
                Some(_) => 0,
                None => buttons(frames),
            };
        }
        unsafe { (loaded.fns.run)() };
        frames += 1;
        if let Budget::Watch(_, observe, _) = &mut budget {
            let mut pcm = PCM.lock().map_err(|_| "audio lock")?;
            if pcm.len() >= PCM_CAP.load(std::sync::atomic::Ordering::Acquire) {
                return Err(format!("emulator audio reached sample cap at field {frames}"));
            }
            with_wram(loaded, |ram| observe(frames, ram, &pcm))??;
            pcm.clear();
        }
        if let Budget::ScreenPlayer(_, observer) = &mut budget && frames == next_screen {
            let view = finish(frames, Vec::new());
            match observer(frames, view.frame.as_ref().ok_or("missing player framebuffer")?)? {
                None => return Ok(view),
                Some(0) => return Err("screen observation interval must be positive".into()),
                Some(delay) => next_screen = frames.checked_add(delay).ok_or("screen observation overflow")?,
            }
        }
        if let Budget::PadCheckpoints { remaining, wram_prefix, observe, .. } = &mut budget
            && remaining.first() == Some(&frames)
        {
            // Match drive_pad's final view when the core exposes no WRAM.
            // Callers retain the checkpoint field and report the missing bytes.
            let wram = with_wram(loaded, |bytes| bytes[..bytes.len().min(*wram_prefix)].to_vec())?;
            let view = finish(frames, wram);
            observe(&view)?;
            *remaining = &remaining[1..];
            if remaining.is_empty() { return Ok(view); }
        }
        if let Budget::ColdBoot { first_visible, stop_on_visible, .. } = &mut budget
            && first_visible.is_none()
        {
            let view = finish(frames, Vec::new());
            if view.frame.as_ref().is_some_and(|f| f.rgb.iter().any(|&px| px != [0, 0, 0])) {
                **first_visible = Some(frames);
                if *stop_on_visible {
                    let wram = with_wram(loaded, |bytes| bytes.to_vec())?;
                    return Ok(finish(frames, wram));
                }
            }
        }
        if let Budget::Observed(_, observe) = &mut budget {
            with_wram(loaded, |ram| observe(frames, ram))??;
        }
        if let Some(start) = inspector_start {
            if matches!(frames - start, 20 | 34 | 56) {
                let view = finish(frames, with_wram(loaded, |ram| ram.to_vec())?);
                if frames - start == 56 { return Ok(view); }
                if let Budget::Terminal(_, samples) = &mut budget { samples.push(view); }
            }
            continue;
        }
        if let Budget::Audio(_, prefix, trace, checkpoints) = &mut budget {
            if frames == *prefix {
                RECORD_AUDIO.store(true, std::sync::atomic::Ordering::Release);
            }
            if frames <= *prefix { continue; }
            if checkpoints.contains(&frames) {
                let frame = finish(frames, Vec::new()).frame.ok_or("missing audio/video frame")?;
                trace.views.push((frames, frame));
            }
            trace.ends.push(PCM.lock().map_err(|_| "audio lock")?.len());
        }
        if matches!(budget, Budget::Sequence(_) | Budget::Terminal(..)) && frames.is_multiple_of(32) {
            let (stage, pos) = with_wram(loaded, |ram| {
                ram.get(0x1f46..0x1f48).map(|pos| {
                    (u16::from_le_bytes([ram[4], ram[5]]), u16::from_le_bytes([pos[0], pos[1]]))
                })
            })?.ok_or("sequence progress is outside emulated WRAM")?;
            if stage != previous_stage {
                previous_stage = stage;
                stage_frame = frames;
            } else if frames - stage_frame > STAGE_FRAMES {
                return Err(format!("sequence stalled at position {pos}, stage {stage}, frame {frames}"));
            }
        }
        if let Some((addr, value)) = done {
            match with_wram(loaded, |bytes| {
                (bytes.get(addr).copied() == Some(value)).then(|| bytes.to_vec())
            }) {
                Ok(Some(wram)) => {
                    if let Budget::Battery(_, save) = &mut budget {
                        read_battery(loaded, save)?;
                    }
                    let completed = finish(frames, wram);
                    if let Budget::Terminal(_, samples) = &mut budget {
                        samples.push(completed);
                        inspector_start = Some(frames);
                    } else {
                        return Ok(completed);
                    }
                }
                Ok(None) => {}
                Err(err) => return Err(err),
            }
        }
    }
    if matches!(budget, Budget::ScreenPlayer(..)) {
        return Err(format!("screen player exhausted its {max_frames}-field budget"));
    }
    if done.is_some() {
        return Err(format!(
            "done flag was not set after {max_frames} frames ({})",
            tail_log()
        ));
    }
    if let Budget::Region(out) = &mut budget {
        let mut info = RetroSystemInfo {
            library_name: ptr::null(), library_version: ptr::null(), valid_extensions: ptr::null(),
            need_fullpath: false, block_extract: false,
        };
        let mut av = RetroAvInfo::default();
        // Libretro owns both strings. Copy them before the game is unloaded.
        unsafe {
            let get_region: unsafe extern "C" fn() -> u32 = sym(loaded.handle, "retro_get_region")?;
            out.region = get_region();
            (loaded.fns.get_av_info)(&mut av);
            out.fps = av.fps;
            (loaded.fns.get_system_info)(&mut info);
            if info.library_name.is_null() || info.library_version.is_null() {
                return Err("missing libretro name or version".into());
            }
            out.name = format!("{} {}", CStr::from_ptr(info.library_name).to_string_lossy(),
                CStr::from_ptr(info.library_version).to_string_lossy());
        }
    }
    if let Budget::Watch(_, _, info) = &mut budget {
        unsafe { (loaded.fns.get_av_info)(*info) };
    }
    if let Budget::Audio(_, _, trace, _) = &mut budget {
        let mut info = RetroAvInfo::default();
        unsafe { (loaded.fns.get_av_info)(&mut info) };
        if !(8000.0..=192000.0).contains(&info.sample_rate) {
            return Err(format!("invalid emulator sample rate {}", info.sample_rate));
        }
        trace.sample_rate = info.sample_rate;
        trace.samples = std::mem::take(&mut *PCM.lock().map_err(|_| "audio lock")?);
        if trace.samples.len() >= PCM_CAP.load(std::sync::atomic::Ordering::Acquire) {
            return Err("emulator audio exceeded sample cap".into());
        }
    }
    if let Budget::Battery(_, save) = &mut budget {
        read_battery(loaded, save)?;
    }
    let wram = with_wram(loaded, |bytes| bytes.to_vec())?;
    Ok(finish(frames, wram))
}

fn finish(frames: u32, wram: Vec<u8>) -> EmuRun {
    EmuRun { frames, wram, frame: observed_frame() }
}

/// Snapshot the just-completed field from inside a replay observer.
pub(crate) fn observed_frame() -> Option<EmuFrame> {
    HOST.lock().ok().and_then(|guard| {
        let host = guard.as_ref()?;
        if host.width == 0 || host.pixels.is_empty() {
            return None;
        }
        Some(EmuFrame {
            width: host.width,
            height: host.height,
            rgb: decode_pixels(host.format, host.width, host.height, &host.pixels),
        })
    })
}

/// Power-on WRAM is not defined. Mesen-S defaults to random bytes, which
/// selects the FastROM mailbox and leaves the unwritten result gaps dirty.
/// These are the core-option values that ask for zeros. The strings are the
/// ones each core compares in `GET_VARIABLE`.
fn variable(data: *mut c_void) -> bool {
    if data.is_null() {
        return false;
    }
    let var = unsafe { &mut *data.cast::<RetroVariable>() };
    if var.key.is_null() {
        return false;
    }
    let key = unsafe { CStr::from_ptr(var.key) };
    let value: &'static [u8] = match key.to_bytes() {
        b"mesen-s_ramstate" => {
            if HOST.lock().ok().is_some_and(|host| host.as_ref().is_some_and(|h| h.cold_title)) {
                b"Random Values (Default)\0"
            } else {
                match power_on() {
                    PowerOn::Zero => b"All 0s\0",
                    PowerOn::Ones => b"All 1s\0",
                    PowerOn::Random(_) => b"Random Values (Default)\0",
                }
            }
        }
        b"bsnes_entropy" => b"None\0",
        b"snes9x_randomize_memory" => b"disabled\0",
        _ => return false,
    };
    var.value = value.as_ptr().cast();
    true
}

fn read_battery(loaded: &Loaded, save: &mut [u8]) -> Result<(), String> {
    let ptr = battery_ptr(loaded, save.len())?;
    unsafe { ptr::copy_nonoverlapping(ptr, save.as_mut_ptr(), save.len()) };
    Ok(())
}

fn battery_ptr(loaded: &Loaded, expected: usize) -> Result<*mut u8, String> {
    // Libretro memory ID zero is the battery save region. The pointer belongs
    // to the loaded game and is queried afresh after advancing the core.
    let size = unsafe { (loaded.fns.memory_size)(0) };
    let data = unsafe { (loaded.fns.memory_data)(0) };
    if size != expected || data.is_null() || expected == 0 {
        return Err(format!("expected {expected} battery bytes, core exposed {size}"));
    }
    Ok(data.cast())
}

/// Snes9x: write WRAM and VRAM through the live libretro pointers, and ARAM
/// through the first 64 KiB of the `SND` block of a save state taken before
/// the first frame. Snes9x exposes no CGRAM or OAM, so those keep the core's
/// reset contents in this mode.
fn fill_power_on(loaded: &Loaded, mode: PowerOn) -> Result<(), String> {
    let fill = |memory: u64, out: &mut [u8]| match mode {
        PowerOn::Random(seed) => power_on_bytes(seed, memory, out),
        _ => out.fill(0xff),
    };
    for (id, want) in [(SYSTEM_RAM, 128 * 1024), (VIDEO_RAM, 64 * 1024)] {
        let data = unsafe { (loaded.fns.memory_data)(id) };
        let size = unsafe { (loaded.fns.memory_size)(id) };
        if data.is_null() || size != want {
            return Err(format!("power-on fill: core memory {id} is {size} bytes, expected {want}"));
        }
        let bytes = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), size) };
        fill(u64::from(id), bytes);
    }
    let size = unsafe { (loaded.fns.serialize_size)() };
    let mut state = vec![0u8; size];
    if size == 0 || !unsafe { (loaded.fns.serialize)(state.as_mut_ptr().cast(), size) } {
        return Err("power-on fill: core refused a save state before the first frame".into());
    }
    const SND: &[u8] = b"SND:066560:";
    let at = state
        .windows(SND.len())
        .position(|w| w == SND)
        .ok_or("power-on fill: save state has no Snes9x SND block")?
        + SND.len();
    let aram = state.get_mut(at..at + 0x10000).ok_or("power-on fill: truncated SND block")?;
    fill(4, aram);
    if !unsafe { (loaded.fns.unserialize)(state.as_ptr().cast(), size) } {
        return Err("power-on fill: core rejected the filled save state".into());
    }
    // Read the state back so a core that ignores the block cannot pass.
    let mut check = vec![0u8; size];
    if !unsafe { (loaded.fns.serialize)(check.as_mut_ptr().cast(), size) } || check[at..at + 0x10000] != state[at..at + 0x10000] {
        return Err("power-on fill: ARAM did not take the filled bytes".into());
    }
    let wram = with_wram(loaded, |bytes| bytes.to_vec())?;
    let mut want = vec![0u8; wram.len()];
    fill(u64::from(SYSTEM_RAM), &mut want);
    if wram != want {
        return Err("power-on fill: WRAM did not take the filled bytes".into());
    }
    Ok(())
}

fn wipe_wram(loaded: &Loaded) {
    let data = unsafe { (loaded.fns.memory_data)(SYSTEM_RAM) };
    let size = unsafe { (loaded.fns.memory_size)(SYSTEM_RAM) };
    if data.is_null() || size < 128 * 1024 {
        return;
    }
    unsafe { ptr::write_bytes(data.cast::<u8>(), 0, 128 * 1024) };
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn with_wram<T>(loaded: &Loaded, read: impl FnOnce(&[u8]) -> T) -> Result<T, String> {
    let data = unsafe { (loaded.fns.memory_data)(SYSTEM_RAM) };
    let size = unsafe { (loaded.fns.memory_size)(SYSTEM_RAM) };
    if data.is_null() || size < 0x0444 {
        return Err(format!("system RAM is unavailable ({size} bytes)"));
    }
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size.min(128 * 1024)) };
    Ok(read(bytes))
}

fn decode_pixels(format: u32, width: u32, height: u32, pixels: &[u8]) -> Vec<[u8; 3]> {
    let n = (width as usize) * (height as usize);
    let mut out = Vec::with_capacity(n);
    match format {
        1 => {
            let (rows, _) = pixels.as_chunks::<4>();
            for px in rows.iter().take(n) {
                out.push([px[2], px[1], px[0]]);
            }
        }
        2 => {
            let (rows, _) = pixels.as_chunks::<2>();
            for px in rows.iter().take(n) {
                let v = u16::from_le_bytes(*px);
                out.push(rgb565(v));
            }
        }
        _ => {
            let (rows, _) = pixels.as_chunks::<2>();
            for px in rows.iter().take(n) {
                let v = u16::from_le_bytes(*px);
                out.push(rgb1555(v));
            }
        }
    }
    out
}

fn rgb565(v: u16) -> [u8; 3] {
    let r = ((v >> 11) & 0x1F) as u8;
    let g = ((v >> 5) & 0x3F) as u8;
    let b = (v & 0x1F) as u8;
    [scale5(r), scale6(g), scale5(b)]
}

fn rgb1555(v: u16) -> [u8; 3] {
    let r = ((v >> 10) & 0x1F) as u8;
    let g = ((v >> 5) & 0x1F) as u8;
    let b = (v & 0x1F) as u8;
    [scale5(r), scale5(g), scale5(b)]
}

fn scale5(v: u8) -> u8 {
    (u16::from(v) * 255 / 31) as u8
}

fn scale6(v: u8) -> u8 {
    (u16::from(v) * 255 / 63) as u8
}

fn tail_log() -> String {
    HOST.lock()
        .ok()
        .and_then(|g| g.as_ref().map(|h| h.log.join(" | ")))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "no core log".to_string())
}

unsafe extern "C" fn environment(cmd: u32, data: *mut c_void) -> bool {
    match cmd {
        ENV_GET_CAN_DUPE => {
            if !data.is_null() {
                unsafe { *data.cast::<bool>() = true };
            }
            true
        }
        ENV_SET_PIXEL_FORMAT => {
            if data.is_null() {
                return false;
            }
            let fmt = unsafe { *data.cast::<u32>() };
            if fmt > 2 {
                return false;
            }
            if let Ok(mut host) = HOST.lock()
                && let Some(state) = host.as_mut()
            {
                state.format = fmt;
            }
            true
        }
        ENV_GET_SYSTEM_DIRECTORY | ENV_GET_SAVE_DIRECTORY => {
            if data.is_null() {
                return false;
            }
            let Ok(host) = HOST.lock() else {
                return false;
            };
            let Some(state) = host.as_ref() else {
                return false;
            };
            let ptr = if cmd == ENV_GET_SYSTEM_DIRECTORY {
                state.system_dir.as_ptr()
            } else {
                state.save_dir.as_ptr()
            };
            unsafe { *data.cast::<*const c_char>() = ptr };
            true
        }
        ENV_GET_LOG_INTERFACE => {
            if data.is_null() {
                return false;
            }
            unsafe {
                *data.cast::<RetroLogCallback>() = RetroLogCallback { log: Some(core_log) };
            }
            true
        }
        ENV_GET_VARIABLE_UPDATE => {
            if !data.is_null() {
                unsafe { *data.cast::<bool>() = false };
            }
            true
        }
        ENV_GET_LANGUAGE => {
            if !data.is_null() {
                unsafe { *data.cast::<u32>() = 0 };
            }
            true
        }
        ENV_GET_CORE_OPTIONS_VERSION => {
            if !data.is_null() {
                unsafe { *data.cast::<u32>() = 2 };
            }
            true
        }
        ENV_SET_VARIABLES
        | ENV_SET_CORE_OPTIONS
        | ENV_SET_CORE_OPTIONS_INTL
        | ENV_SET_CORE_OPTIONS_V2
        | ENV_SET_CORE_OPTIONS_V2_INTL
        | ENV_SET_SYSTEM_AV_INFO
        | ENV_SET_GEOMETRY
        | ENV_SET_MEMORY_MAPS
        | ENV_SET_CONTROLLER_INFO
        | ENV_SET_SUBSYSTEM_INFO
        | ENV_GET_INPUT_BITMASKS => true,
        ENV_GET_VARIABLE => variable(data),
        _ => false,
    }
}

unsafe extern "C" fn core_log(_level: u32, msg: *const c_char) {
    if msg.is_null() {
        return;
    }
    let text = unsafe { CStr::from_ptr(msg) }.to_string_lossy().trim().to_string();
    if text.is_empty() {
        return;
    }
    if let Ok(mut host) = HOST.lock()
        && let Some(state) = host.as_mut()
        && state.log.len() < 12
    {
        state.log.push(text);
    }
}

unsafe extern "C" fn video(data: *const c_void, width: u32, height: u32, pitch: usize) {
    if data.is_null() || width == 0 || height == 0 {
        return;
    }
    let Ok(mut host) = HOST.lock() else {
        return;
    };
    let Some(state) = host.as_mut() else {
        return;
    };
    let bpp = if state.format == 1 { 4 } else { 2 };
    let row = (width as usize).saturating_mul(bpp);
    if row == 0 || pitch < row {
        return;
    }
    let total = row.saturating_mul(height as usize);
    if total == 0 {
        return;
    }
    let mut out = vec![0_u8; total];
    for y in 0..height as usize {
        unsafe {
            ptr::copy_nonoverlapping(
                data.cast::<u8>().add(y * pitch),
                out.as_mut_ptr().add(y * row),
                row,
            );
        }
    }
    state.pixels = out;
    state.width = width;
    state.height = height;
}

unsafe extern "C" fn audio(left: i16, right: i16) {
    if RECORD_AUDIO.load(std::sync::atomic::Ordering::Acquire)
        && let Ok(mut pcm) = PCM.lock()
        && pcm.len() < PCM_CAP.load(std::sync::atomic::Ordering::Acquire)
    {
        pcm.push([left, right]);
    }
}

unsafe extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    if RECORD_AUDIO.load(std::sync::atomic::Ordering::Acquire)
        && !data.is_null()
        && let Ok(mut pcm) = PCM.lock()
    {
        let n = frames.min(PCM_CAP.load(std::sync::atomic::Ordering::Acquire).saturating_sub(pcm.len()));
        // libretro supplies interleaved signed stereo, two i16 values per frame.
        pcm.extend_from_slice(unsafe { std::slice::from_raw_parts(data.cast::<[i16; 2]>(), n) });
    }
    frames
}

unsafe extern "C" fn poll_input() {}

// libretro joypad ID order: B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R.
// Reverse the low 12 bits to compare with the serial order of SNES JOY1.
pub(crate) fn pad_buttons(frame: u32) -> u16 {
    const BUTTONS: [u16; 8] = [
        0,
        1 << 7,
        1 << 8,
        0,
        1 << 6,
        (1 << 11) | (1 << 1),
        1 << 3,
        0,
    ];
    if frame % 16 == 9 {
        1 << 5 // Move down on the second pass through the keyboard.
    } else {
        BUTTONS[frame as usize % BUTTONS.len()]
    }
}

unsafe extern "C" fn input_state(port: u32, device: u32, index: u32, id: u32) -> i16 {
    if port != 0 || device != DEVICE_JOYPAD || index != 0 {
        return 0;
    }
    let Ok(lock) = HOST.lock() else { return 0 };
    let Some(host) = lock.as_ref() else { return 0 };
    match id {
        256 => host.buttons as i16,
        0..=15 => ((host.buttons >> id) & 1) as i16,
        _ => 0,
    }
}

fn verify_pad_samples(w: &[u8], frames: u32) -> Result<(), String> {
    let raw = w.get(0x500..0x520).ok_or("missing joypad samples")?;
    let marks = w.get(0x520..0x540).ok_or("missing busy-edge witnesses")?;
    if marks.iter().step_by(2).any(|&m| m != 1) {
        return Err("joypad sample missed the busy edge".into());
    }
    let samples: Vec<_> = raw
        .as_chunks::<2>().0.iter().copied()
        .map(u16::from_le_bytes)
        .collect();
    let start = frames.checked_sub(16).ok_or("short controller replay")?;
    if !samples
        .iter()
        .enumerate()
        .all(|(i, &v)| v == pad_buttons(start + i as u32).reverse_bits())
    {
        return Err(format!(
            "JOY1 sequence disagrees with consecutive pad states: {samples:04X?}"
        ));
    }
    Ok(())
}

pub fn pad_live(repo: &Path) -> Result<String, String> {
    let mut receipts = Vec::new();
    for (name, path) in installed_cores() {
        if name != "bsnes" {
            receipts.push(controller_check(repo, &path, name == "snes9x")?);
        }
    }
    if receipts.len() < 2 {
        return Err("live pad verification requires two independent WRAM results".into());
    }
    Ok(receipts.join("\n"))
}

fn controller_check(repo: &Path, core: &Path, clear: bool) -> Result<String, String> {
    let rom = crate::padbench::link_screen(repo, &["LIVE_PAD"])?;
    let early = crate::padbench::link_screen(repo, &["LIVE_PAD", "EARLY_PAD"])?;
    let composer = crate::padbench::link_screen(repo, &["LIVE_PAD", "LIVE_COMPOSE"])?;
    let poll = |image: &[u8]| drive(core, image, Some((0x10, 1)), 160, clear, Some(pad_buttons));
    let run = poll(&rom)?;
    verify_pad_samples(&run.wram, run.frames)?;
    picture_pad(run.frame.as_ref().ok_or("missing pad frame")?)?;
    let stale = poll(&early)?;
    match verify_pad_samples(&stale.wram, stale.frames) {
        Err(reason) if reason.starts_with("JOY1 sequence disagrees") => {}
        other => return Err(format!("early-read control returned {other:?}")),
    }
    let rendered = drive(core, &composer, None, 64, clear, Some(pad_buttons))?;
    verify_pad_samples(&rendered.wram, run.frames)?;
    if rendered.wram.get(0x10) != Some(&1) {
        return Err("composer did not finish".into());
    }
    let mut previous = 0;
    let mut events = Vec::new();
    for frame in run.frames - 16..run.frames {
        let buttons = pad_buttons(frame);
        let edge = buttons & !previous;
        previous = buttons;
        if let Some(event) = [(8, 4), (7, 0), (6, 1), (5, 2), (4, 3)]
            .iter()
            .find_map(|&(bit, event)| (edge & (1 << bit) != 0).then_some(event))
        {
            events.push(event);
        }
    }
    let (text, pixels) = crate::padbench::composed_picture(&composer, &rendered.wram, events)?;
    let frame = crop_black(rendered.frame.as_ref().ok_or("missing composer frame")?);
    if (frame.width, frame.height) != (256, 224) {
        return Err("unexpected composer geometry".into());
    }
    for (i, (&px, want)) in frame.rgb.iter().zip(pixels).enumerate() {
        if !match want {
            0 => is_field(px),
            1 => is_cream(px),
            _ => is_gold(px),
        } {
            return Err(format!(
                "composer pixel differs at ({}, {})",
                i % 256,
                i / 256
            ));
        }
    }
    Ok(format!(
        "{}: 16 consecutive JOY1 samples at frame {}, early read rejected, live prompt {text}, full framebuffer matched at frame 64, ROM {}",
        core.display(),
        run.frames,
        crate::sfc::sha256_hex(&composer)
    ))
}

/// Compare the same 1024 absolute indexed loads at one code address in four
/// images. Report raw endpoints and whole scanline boundaries.
pub(crate) fn index_read(repo: &Path) -> Result<String, String> {
    let mut images = Vec::new();
    for (wide, crossing) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut defs = Vec::new();
        if !wide {
            defs.push("INDEX_8");
        }
        if crossing {
            defs.push("CROSS_PAGE");
        }
        let rom = crate::rombuild::diagnostic(repo, "bench_index.s", &defs, b"5A22-INDEX\0")?;
        let want = if crossing { 0xaa } else { 0x55 };
        let cpu = crate::cpu::Cpu::run(
            &rom,
            &crate::cpu::RunOptions {
                fast: false,
                nmi_at: None,
                bad_nmi: false,
            },
        )?;
        if cpu.wram[0x40] != want {
            return Err("index-read loaded the wrong byte".into());
        }
        images.push((wide, crossing, rom, want));
    }
    let mut lines = Vec::new();
    let mut cores = 0;
    for (name, path) in installed_cores() {
        let mut start = None;
        let mut spans = Vec::new();
        for (wide, crossing, rom, want) in &images {
            let r = run_core(&path, rom, 0x10, 1, 5, name == "snes9x")?;
            if r.wram.is_empty() {
                break;
            }
            if r.wram[0x40] != *want || r.wram[0x38] & 0x10 != 0 {
                return Err(format!("{name}: wrong data byte or region"));
            }
            let a = hv_counters(&r.wram[0x30..0x34]).ok_or("invalid start")?;
            let b = hv_counters(&r.wram[0x34..0x38]).ok_or("invalid end")?;
            if start.get_or_insert(a) != &a
                || !(1..200).contains(&a.1)
                || !(a.1 + 1..224).contains(&b.1)
                || r.frames > 2
            {
                return Err(format!(
                    "{name}: unmatched phase or ambiguous interval {a:?} to {b:?}"
                ));
            }
            let span = b.1 - a.1;
            spans.push(span);
            let width = if *wide { 16 } else { 8 };
            let placement = if *crossing { "crossing" } else { "same page" };
            let digest = crate::sfc::sha256_hex(rom);
            lines.push(format!("{name}: index {width} {placement} {a:?} to {b:?}, {span} scanline boundaries, byte {want:02X}, SHA-256 {digest}"));
        }
        if let [narrow, wide, cross, wide_cross] = spans.as_slice() {
            let signature = if *wide >= narrow + 3
                && wide.abs_diff(*cross) <= 1
                && wide.abs_diff(*wide_cross) <= 1
            {
                "16-bit same-page matches crossing cost"
            } else if wide.abs_diff(*narrow) <= 1 && *cross >= narrow + 3 {
                "same-page widths have comparable cost"
            } else {
                "mixed timing"
            };
            lines.push(format!("{name}: {signature}"));
            cores += 1;
        }
    }
    if cores < 2 {
        return Err("need two independent timing receipts".into());
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    mod blind_core {
        use super::super::*;
        pub(super) unsafe extern "C" fn none() {}
        pub(super) unsafe extern "C" fn info(_: *mut RetroSystemInfo) {}
        pub(super) unsafe extern "C" fn av(_: *mut RetroAvInfo) {}
        pub(super) unsafe extern "C" fn env(_: Option<unsafe extern "C" fn(u32, *mut c_void) -> bool>) {}
        pub(super) unsafe extern "C" fn video(_: Option<unsafe extern "C" fn(*const c_void, u32, u32, usize)>) {}
        pub(super) unsafe extern "C" fn audio(_: Option<unsafe extern "C" fn(i16, i16)>) {}
        pub(super) unsafe extern "C" fn batch(_: Option<unsafe extern "C" fn(*const i16, usize) -> usize>) {}
        pub(super) unsafe extern "C" fn poll(_: Option<unsafe extern "C" fn()>) {}
        pub(super) unsafe extern "C" fn state(_: Option<unsafe extern "C" fn(u32, u32, u32, u32) -> i16>) {}
        pub(super) unsafe extern "C" fn load(_: *const RetroGameInfo) -> bool { true }
        pub(super) unsafe extern "C" fn port(_: u32, _: u32) {}
        pub(super) unsafe extern "C" fn data(_: u32) -> *mut c_void { ptr::null_mut() }
        pub(super) unsafe extern "C" fn size(_: u32) -> usize { 0 }
        pub(super) unsafe extern "C" fn ser_size() -> usize { 0 }
        pub(super) unsafe extern "C" fn ser(_: *mut c_void, _: usize) -> bool { false }
        pub(super) unsafe extern "C" fn unser(_: *const c_void, _: usize) -> bool { false }
    }

    /// A core that never exposes system RAM.
    fn blind_core() -> Loaded {
        use blind_core::*;
        Loaded {
            handle: ptr::null_mut(),
            fns: CoreFns {
                init: none, deinit: none, get_system_info: info, get_av_info: av,
                set_environment: env, set_video: video, set_audio: audio,
                set_audio_batch: batch, set_input_poll: poll, set_input_state: state,
                load_game: load, unload: none, run: none, set_port: port,
                memory_data: data, memory_size: size,
                serialize_size: ser_size, serialize: ser, unserialize: unser,
            },
        }
    }

    #[test]
    fn unreadable_wram_is_an_error_not_an_empty_success() {
        let core = blind_core();
        let flagged = run_loaded(&core, Some((0x10, 1)), Budget::Frames(4), false, None, false);
        assert!(flagged.as_ref().is_err_and(|e| e.contains("system RAM is unavailable")), "{:?}", flagged.map(|r| r.frames));
        let timed = run_loaded(&core, None, Budget::Frames(2), false, None, false);
        assert!(timed.is_err(), "a run that ends without WRAM must not return an empty view");
        let mut seen = 0;
        let mut observe = |_: &EmuRun| -> Result<(), String> {
            seen += 1;
            Ok(())
        };
        let checkpoints = run_loaded(
            &core,
            None,
            Budget::PadCheckpoints { last: 3, remaining: &[1, 2], wram_prefix: 16, observe: &mut observe },
            false,
            None,
            false,
        );
        assert!(checkpoints.is_err());
        assert_eq!(seen, 0);
    }

    #[test]
    fn power_on_modes_parse_and_fill_reproducibly() {
        assert_eq!(parse_power_on("zero"), Ok(PowerOn::Zero));
        assert_eq!(parse_power_on("ones"), Ok(PowerOn::Ones));
        assert_eq!(parse_power_on("random:7"), Ok(PowerOn::Random(7)));
        for bad in ["random", "random:", "random:-1", "noise"] {
            assert!(parse_power_on(bad).is_err(), "{bad}");
        }
        let mut a = [0u8; 37];
        let mut b = [0u8; 37];
        power_on_bytes(7, 2, &mut a);
        power_on_bytes(7, 2, &mut b);
        assert_eq!(a, b);
        power_on_bytes(8, 2, &mut b);
        assert_ne!(a, b);
        power_on_bytes(7, 3, &mut b);
        assert_ne!(a, b);
        assert!(a.iter().any(|&v| v != 0) && a.iter().any(|&v| v != a[0]));
    }

    #[test]
    fn receipt_core_keeps_selected_bytes_across_replacement() {
        let source = crate::scratch::Scratch::new("replace-core").unwrap();
        let selected = source.path().join("selected.so");
        fs::write(&selected, b"first core").unwrap();
        let captured = CoreSnapshot::new(&selected).unwrap();
        let replacement = source.path().join("replacement");
        fs::write(&replacement, b"second core").unwrap();
        fs::rename(replacement, &selected).unwrap();
        assert!(captured.path.is_absolute());
        assert_ne!(selected.plain_canonicalize().unwrap(), captured.path);
        assert_eq!(fs::read(&captured.path).unwrap(), b"first core");
        assert_eq!(captured.sha256, crate::sfc::sha256_hex(b"first core"));
        assert_ne!(captured.sha256, CoreSnapshot::new(&selected).unwrap().sha256);
    }

    #[test]
    fn replay_requires_all_wram_bytes_it_reads() {
        for needed in [0x6c, 0x1380, 0x1405, 0x11781] {
            let mut run = EmuRun { frames: 8, wram: Vec::new(), frame: None };
            assert!(run.wram_prefix(needed).is_err());
            run.wram.resize(needed - 1, 0);
            assert!(run.wram_prefix(needed).is_err());
            run.wram.push(0x5a);
            assert_eq!(run.wram_prefix(needed).unwrap().last(), Some(&0x5a));
        }
    }

    #[test]
    fn pad_samples_bind_each_button_to_its_completed_frame() {
        let mut wram = vec![0; 0x540];
        for i in 0..16 {
            let word = pad_buttons(i as u32 + 4).reverse_bits();
            wram[0x500 + 2*i..0x502 + 2*i].copy_from_slice(&word.to_le_bytes());
            wram[0x520 + 2*i] = 1;
        }
        assert!(verify_pad_samples(&wram, 20).is_ok());
        assert!(verify_pad_samples(&wram, 21).is_err());
        wram[0x520] = 0;
        assert!(verify_pad_samples(&wram, 20).is_err());
    }

    #[test]
    fn matrix_spans_agree_only_when_every_core_matches() {
        let agreed = mac_sentence(&[("opening latch pair", &[40, 40])]);
        assert!(agreed.contains("opening latch pair is 40 master clocks"));
        assert!(agreed.contains("not a per-MAC figure"));
        let differ = mac_sentence(&[("whole bench", &[10, 11])]);
        assert!(differ.contains("does not publish one number"));
        assert!(!differ.contains("whole bench is"));
        let repeated = mac_sentence(&[("whole bench", &[10, 10])]);
        assert!(!repeated.contains("10 master clocks"));
        let wram = [0; 0x54];
        assert!(outer_latches(&wram).contains("elapsed frames unrecorded"));
        let missing = mac_sentence(&[("closing latch", &[8])]);
        assert!(missing.contains("does not publish one number"));
        assert_eq!(MAC_SPANS.len(), 13);
        assert_eq!(MAC_SPANS[0].from, 0x0020);
        assert_eq!(MAC_SPANS[10].name, "zero-latch width 172 pattern 0");
        assert_eq!(MAC_SPANS[10].from, 0x0048);
        assert_eq!(MAC_SPANS[11].name, "closing latch");
        assert_eq!(MAC_SPANS[MAC_SPANS.len() - 1].name, "whole bench");
        assert_eq!(RECORD_AT.len(), 10);
        assert_eq!(RECORD_AT[9], 72);
        assert!(RECORD_AT.iter().all(|&at| at + 4 <= MAC_RESULTS_END - 0x0400));
        let mut prev_to = 0x0020_usize;
        for span in &MAC_SPANS[..MAC_SPANS.len() - 1] {
            assert_eq!(span.from, prev_to);
            assert_eq!(span.to, span.from + 4);
            assert!(span.to < 0x0400);
            prev_to = span.to;
        }
        let whole = &MAC_SPANS[MAC_SPANS.len() - 1];
        assert_eq!(whole.from, 0x0020);
        assert_eq!(whole.to, prev_to);
    }

    #[test]
    fn hv_span_counts_one_scanline_and_a_wrap() {
        let start = [0, 0, 0, 0];
        let end = [1, 0, 0, 0];
        assert_eq!(hv_span(&start, &end), Some(4));
        let wrapped = hv_span(&[0, 0, 10, 0], &[0, 0, 0, 0]);
        assert_eq!(wrapped, Some((262 - 10) * 1364));
        assert_eq!(hv_clocks(&[0x54, 1, 0, 0]), None);
        assert_eq!(hv_measure(&[0, 0, 0, 0], &[0, 0, 0, 0]), None);
        assert_eq!(hv_measure(&start, &end), Some(4));
        assert_eq!(hv_measure(&[4, 0, 0, 0], &[4, 0, 0, 0]), None);
    }

    #[test]
    fn hv_short_scanline_is_the_whole_line_only() {
        // The earlier whole bench, V 0 to V 230. It does not include scanline 240.
        assert_eq!(
            hv_counts_short_scanline(&[0x64, 0x64, 0x00, 0x00], &[0x73, 0x72, 0xE6, 0xE6]),
            Some(false)
        );
        // The pad upload wraps from V 89 to V 42, so it contains scanline 240.
        assert_eq!(
            hv_counts_short_scanline(&[0x3C, 0x3D, 0x59, 0x58], &[0x54, 0x54, 0x2A, 0x2A]),
            Some(true)
        );
        // Fast-path opening pair, one scanline.
        assert_eq!(
            hv_counts_short_scanline(&[0x99, 0x98, 0x00, 0x00], &[0xEF, 0xEE, 0x00, 0x00]),
            Some(false)
        );
        // Fast-path pattern 2, V 72 to V 90.
        assert_eq!(
            hv_counts_short_scanline(&[0x57, 0x56, 0x48, 0x48], &[0x57, 0x56, 0x5A, 0x5A]),
            Some(false)
        );
        // Fast-path pattern 4, V 104 to V 141.
        assert_eq!(
            hv_counts_short_scanline(&[0xDE, 0xDE, 0x68, 0x68], &[0xB9, 0xB8, 0x8D, 0x8C]),
            Some(false)
        );
        // Fast-path width-172 zero-latch row wraps from V 188 to V 19.
        assert_eq!(
            hv_counts_short_scanline(&[0x1F, 0x1F, 0xBC, 0xBC], &[0x65, 0x64, 0x13, 0x12]),
            Some(true)
        );
        // Fast-path outer pair, V 0 to V 19. The hidden frame is not this pair.
        assert_eq!(
            hv_counts_short_scanline(&[0x99, 0x98, 0x00, 0x00], &[0xC6, 0xC6, 0x13, 0x12]),
            Some(false)
        );
        // Ending on 240, or starting after it, does not contain the whole line.
        assert_eq!(
            hv_counts_short_scanline(&[0, 0, 239, 0], &[0, 0, 240, 0]),
            Some(false)
        );
        assert_eq!(
            hv_counts_short_scanline(&[0, 0, 239, 0], &[0, 0, 241, 0]),
            Some(true)
        );
        assert_eq!(
            hv_counts_short_scanline(&[0, 0, 250, 0], &[0, 0, 10, 0]),
            Some(false)
        );
        assert_eq!(
            hv_counts_short_scanline(&[0x54, 1, 0, 0], &[0, 0, 0, 0]),
            None
        );
        let crossed = short_line_note(&[("the pad VRAM upload", &[292332, 292332], &[true, true])]);
        assert!(crossed.contains("the pad VRAM upload"));
        assert!(crossed.contains("not corrected"));
        assert!(!crossed.contains("292332"));
        let same = short_line_note(&[("opening latch pair", &[344, 344], &[false, false])]);
        assert!(same.is_empty());
        let split = short_line_note(&[("whole bench", &[10, 10], &[true, false])]);
        assert!(split.contains("do not agree"));
        assert!(split.contains("whole bench"));
        let open = short_line_note(&[("whole bench", &[10, 11], &[true, true])]);
        assert!(open.is_empty());
        assert!(crossed.contains("does not store the field"));
        let stored = short_line_text(&[(
            "zero-latch width 172 pattern 0",
            &[149308, 149308],
            &[true, true],
        )], true);
        assert!(stored.contains("beside the latch"));
        assert!(stored.contains("does not correct"));
        assert!(!stored.contains("does not store the field"));
        assert!(!stored.contains("149308"));
    }

    #[test]
    fn both_core_kernel_table_matches_the_replay_jobs() {
        let guide = include_str!("../../../docs/verification.md");
        let mut tables = guide.split("| Both-core kernel | WRAM start | Zero tail bytes | Check fault and cursor |\n");
        tables.next();
        let table = tables.next().expect("missing kernel coverage table");
        assert!(tables.next().is_none(), "duplicate kernel coverage table");
        let mut expected = String::from("| --- | --- | ---: | --- |");
        for job in super::kernel_jobs() {
            expected.push_str(&format!(
                "\n| {} | `${:04X}` | {} | {} |",
                job.name,
                job.base,
                job.tail_zeros,
                if job.cursor { "yes" } else { "no" }
            ));
        }
        assert_eq!(table.split_once("\n\n").unwrap().0, expected);
    }

    #[test]
    fn kernel_window_rejects_a_changed_word_a_fault_and_a_dirty_tail() {
        let job = KernelJob {
            name: "tok",
            base: 0x0400,
            tail_zeros: 0,
            cursor: true,
            link: crate::t0::linked_rom,
            prove: crate::t0::prove,
        };
        let mut host = vec![0_u8; 0x1300];
        host[0x0400] = 0x34;
        host[0x0401] = 0x12;
        host[0x0018] = 2;
        let mut core = host.clone();
        assert!(window_agrees(&host, &core, &job, 1).is_ok());
        core[0x0400] = 0x35;
        let err = window_agrees(&host, &core, &job, 1).unwrap_err();
        assert!(err.contains("$0400"), "{err}");
        core[0x0400] = 0x34;
        core[0x0011] = 1;
        let err = window_agrees(&host, &core, &job, 1).unwrap_err();
        assert!(err.contains("fault"), "{err}");
        core[0x0011] = 0;
        core[0x0018] = 0;
        let err = window_agrees(&host, &core, &job, 1).unwrap_err();
        assert!(err.contains("cursor"), "{err}");
        let math = KernelJob {
            name: "math",
            base: 0x0400,
            tail_zeros: 2,
            cursor: false,
            link: crate::t0::linked_rom,
            prove: crate::t0::prove,
        };
        core[0x0018] = 2;
        assert!(window_agrees(&host, &core, &math, 1).is_ok());
        core[0x0402] = 1;
        let err = window_agrees(&host, &core, &math, 1).unwrap_err();
        assert!(err.contains("past"), "{err}");
    }

    #[test]
    fn period_picture_rejects_phosphor_and_a_flat_frame() {
        let mut rgb = vec![[16, 49, 115]; 256 * 224];
        for px in rgb.iter_mut().take(30) {
            *px = [238, 205, 131];
        }
        for px in rgb.iter_mut().skip(30).take(8) {
            *px = [0, 16, 49];
        }
        picture_title(&EmuFrame {
            width: 256,
            height: 224,
            rgb: rgb.clone(),
        })
        .expect("cream on the field");
        let gold = [255, 164, 32];
        // M at 112..116 and the cursor mark at 106..108, rows 80..84.
        for (y, m, mark) in [
            (80, &[112, 116][..], &[106][..]),
            (81, &[112, 113, 115, 116][..], &[106, 107][..]),
            (82, &[112, 114, 116][..], &[106, 107, 108][..]),
            (83, &[112, 116][..], &[106, 107][..]),
            (84, &[112, 116][..], &[106][..]),
        ] {
            for &x in m.iter().chain(mark) {
                rgb[y * 256 + x] = gold;
            }
        }
        let mut pad = EmuFrame { width: 256, height: 224, rgb: rgb.clone() };
        picture_pad(&pad).expect("gold mark and M at the last key");
        pad.rgb.swap(81 * 256 + 113, 81 * 256 + 105);
        assert!(picture_pad(&pad).unwrap_err().contains("cursor differs"));
        pad.rgb.swap(81 * 256 + 113, 81 * 256 + 105);
        pad.rgb.swap(82 * 256 + 108, 82 * 256 + 110);
        assert!(picture_pad(&pad).unwrap_err().contains("cursor differs"));
        let mut phosphor = vec![[0, 0, 0]; 256 * 224];
        for px in phosphor.iter_mut().take(30) {
            *px = [24, 213, 41];
        }
        assert!(picture_title(&EmuFrame {
            width: 256,
            height: 224,
            rgb: phosphor,
        })
        .is_err());
        rgb.fill([0, 0, 0]);
        assert!(picture_title(&EmuFrame {
            width: 256,
            height: 224,
            rgb,
        })
        .is_err());
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    fn sample_frame(gold: bool) -> EmuFrame {
        let mut rgb = vec![[0, 0, 0]; 12 * 8];
        for y in 1..7 {
            for x in 1..11 {
                rgb[y * 12 + x] = [16, 49, 115];
            }
        }
        rgb[3 * 12 + 4] = [238, 205, 131];
        rgb[4 * 12 + 4] = [0, 16, 49];
        if gold {
            rgb[3 * 12 + 7] = [255, 164, 32];
            rgb[3 * 12 + 8] = [255, 164, 32];
        }
        EmuFrame {
            width: 12,
            height: 8,
            rgb,
        }
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn readme_frames_drop_overscan_and_roundtrip_the_png() {
        let blank = sample_frame(false);
        let pad = sample_frame(true);
        let cropped = crop_black(&blank);
        assert_eq!((cropped.width, cropped.height), (10, 6));
        assert_eq!(cropped.rgb[0], [16, 49, 115]);
        let boot = scale_nearest(&cropped, 2);
        assert_eq!((boot.width, boot.height), (20, 12));
        assert_eq!(boot.rgb[0], [16, 49, 115]);
        let title = bbox(&blank, |px| is_cream(px) || is_shadow(px), 1).expect("ink");
        assert!(title.rgb.contains(&[238, 205, 131]));
        assert!(title.rgb.contains(&[0, 16, 49]));
        assert!(!title.rgb.contains(&[255, 164, 32]));
        let png = encode_png(&scale_nearest(&title, 2)).expect("png");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let width = u32::from_be_bytes(png[16..20].try_into().expect("w"));
        let height = u32::from_be_bytes(png[20..24].try_into().expect("h"));
        assert_eq!((width, height), (title.width * 2, title.height * 2));
        let scratch_dir = crate::scratch::Scratch::new("shot").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        write_readme_shots(&dir, &blank, &pad).expect("shots");
        for name in ["boot.png", "pad.png", "title.png", "cursor.png"] {
            let bytes = fs::read(dir.join(name)).expect(name);
            assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        }
        let link = dir.join("symlink");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&dir, &link).expect("link");
        let err = write_readme_shots(&link, &blank, &pad).expect_err("symlink");
        assert!(err.contains("not a real directory"), "{err}");
        let _ = fs::remove_file(&link);
    }
}
