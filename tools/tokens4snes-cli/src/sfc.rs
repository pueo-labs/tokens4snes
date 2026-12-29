//! LoROM image header, checksum, and reset contract.
//!
//! The checksum field is the 16-bit sum of every byte in a power-of-two image.
//! Its complement is that sum XOR `$FFFF`, stored little-endian just before it.
//! The four header bytes always add to `$01FE`, so zeroing them, summing, and
//! adding `$01FE` produces the value that makes the rule hold.

use std::fmt::Write as _;
use std::fs;
use std::io::Read;
use std::path::Path;

#[path = "display_init.rs"]
mod display_init;

pub const LOROM_HEADER: usize = 0x7FC0;
pub const HIROM_HEADER: usize = 0xFFC0;
pub const EXHIROM_HEADER: usize = 0x40FFC0;
pub const MIN_ROM: usize = 32 * 1024;
pub const MAX_ROM: usize = 8 * 1024 * 1024;
/// Commercial ExHiROM ceiling (D24): 6 MiB (Tales of Phantasia / Star Ocean class).
pub const EXHIROM_BYTES: usize = 6 * 1024 * 1024;
/// Bytes read from a reset or NMI vector. This is not a disassembler.
const RESET_WINDOW: usize = 96;
const NMI_WINDOW: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomMap {
    Lo,
    Hi,
    ExHi,
}

impl RomMap {
    pub fn name(self) -> &'static str {
        match self {
            Self::Lo => "LoROM",
            Self::Hi => "HiROM",
            Self::ExHi => "ExHiROM",
        }
    }

    pub fn header_offset(self) -> usize {
        match self {
            Self::Lo => LOROM_HEADER,
            Self::Hi => HIROM_HEADER,
            Self::ExHi => EXHIROM_HEADER,
        }
    }

    pub fn boot_file_offset(self, addr: u16) -> Option<usize> {
        if addr < 0x8000 {
            return None;
        }
        Some(match self {
            Self::Lo => usize::from(addr - 0x8000),
            Self::Hi => usize::from(addr),
            Self::ExHi => 0x40_0000 + usize::from(addr),
        })
    }

    pub fn file_of(self, rom_len: usize, bank: u8, addr: u16) -> Option<usize> {
        if matches!(bank, 0x7E | 0x7F) {
            return None;
        }
        match self {
            Self::Lo => {
                if addr < 0x8000 {
                    return None;
                }
                let off = (usize::from(bank & 0x7F) << 15) | usize::from(addr & 0x7FFF);
                Some(off & (rom_len - 1))
            }
            Self::Hi => {
                if bank & 0x40 == 0 && addr < 0x8000 {
                    return None;
                }
                let off = (usize::from(bank & 0x3F) << 16) | usize::from(addr);
                Some(off & (rom_len - 1))
            }
            Self::ExHi => {
                // ExHiROM inverts A23: banks $80-$FF map the lower 4 MiB (FastROM),
                // while banks $00-$7D map the upper 2 MiB (SlowROM, mirrored past 6 MiB).
                if bank >= 0xC0 {
                    let off = (usize::from(bank & 0x3F) << 16) | usize::from(addr);
                    (off < rom_len).then_some(off)
                } else if bank >= 0x80 {
                    if addr < 0x8000 {
                        return None;
                    }
                    let off = (usize::from(bank & 0x3F) << 16) | usize::from(addr);
                    (off < rom_len).then_some(off)
                } else if (0x40..=0x7D).contains(&bank) {
                    let off = 0x40_0000 + (((usize::from(bank - 0x40) << 16) | usize::from(addr)) & 0x1F_FFFF);
                    (off < rom_len).then_some(off)
                } else if addr >= 0x8000 {
                    let off = 0x40_0000 + (((usize::from(bank & 0x3F) << 16) | usize::from(addr)) & 0x1F_FFFF);
                    (off < rom_len).then_some(off)
                } else {
                    None
                }
            }
        }
    }
}

pub const EXPECTED_MODEL_SHA256: &str =
    "b0a507e7ad0f626624f17112325e66691f9076d622e1d3274d103d00299f2696";
pub const EXPECTED_MODEL_BYTES: u64 = 1_056_540;
pub const EXPECTED_TOK_SHA256: &str =
    "037cb335abb25d1fa9e8ecae30ed2a3a8ace9302862ebcdc05d51a6bbb10c312";
pub const EXPECTED_TOK_BYTES: u64 = 6_227;
#[cfg(test)]
pub const REQUIRE_STOCK_MODEL_ENV: &str = "TOKENS4SNES_REQUIRE_STOCK_MODEL";

/// When `TOKENS4SNES_REQUIRE_STOCK_MODEL` is `1` or `true`, stock checkpoint tests
/// must fail loudly instead of returning early when `models/` files are absent.
#[cfg(test)]
pub fn require_stock_model() -> bool {
    std::env::var(REQUIRE_STOCK_MODEL_ENV)
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
pub fn stock_files_present(paths: &[&Path]) -> bool {
    let missing: Vec<_> = paths
        .iter()
        .filter(|path| !path.is_file())
        .map(|path| path.display().to_string())
        .collect();
    if missing.is_empty() {
        return true;
    }
    if require_stock_model() {
        panic!(
            "{REQUIRE_STOCK_MODEL_ENV} is set, but required stock model files are missing: {}",
            missing.join(", ")
        );
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SfcReport {
    pub title: String,
    pub map: RomMap,
    pub map_mode: u8,
    pub chipset: u8,
    pub rom_size_byte: u8,
    pub ram_size_byte: u8,
    pub country: u8,
    pub version: u8,
    pub checksum: u16,
    pub reset: u16,
    pub fastrom: bool,
    pub bytes: usize,
}

/// Open a regular file.
///
/// Check the opened handle before reading. On Linux and BSD, a nonblocking
/// open also prevents a FIFO from stalling the reader before that check.
pub(crate) fn open_regular(path: &Path) -> Result<fs::File, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(any(target_os = "linux", target_vendor = "apple", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK from the host ABI. Linux MIPS and SPARC use separate
        // values, and the BSDs share the same flag for this operation.
        let nonblock = if !cfg!(target_os = "linux") { 4 }
            else if cfg!(any(target_arch = "mips", target_arch = "mips64", target_arch = "mips32r6", target_arch = "mips64r6")) { 128 }
            else if cfg!(any(target_arch = "sparc", target_arch = "sparc64")) { 0x4000 }
            else { 0o4000 };
        options.custom_flags(nonblock);
    }
    if !fs::metadata(path).map_err(|e| format!("read {}: {e}", path.display()))?.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let file = options.open(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("stat {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    Ok(file)
}

/// Read a regular file, and never more than `cap` bytes.
pub fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>, String> {
    let file = open_regular(path)?;
    let meta = file.metadata().map_err(|e| format!("stat {}: {e}", path.display()))?;
    if meta.len() > cap as u64 {
        return Err(format!(
            "{} is {} bytes, over the {cap} byte cap",
            path.display(),
            meta.len()
        ));
    }
    let mut bytes = Vec::new();
    file.take((cap as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if bytes.len() > cap {
        return Err(format!(
            "{} grew past the {cap} byte cap while it was read",
            path.display()
        ));
    }
    Ok(bytes)
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let dig = Sha256::digest(data);
    let mut out = [0_u8; 32];
    out.copy_from_slice(&dig);
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    format_sha256(&sha256_bytes(data))
}

pub(crate) fn format_sha256(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        write!(&mut out, "{b:02x}").unwrap();
    }
    out
}

fn rom_checksum_sum(rom: &[u8], map: RomMap) -> u16 {
    match map {
        RomMap::Lo | RomMap::Hi => {
            rom.iter().fold(0u32, |acc, &b| acc + u32::from(b)) as u16
        }
        RomMap::ExHi => {
            let low: u32 = rom[..0x40_0000].iter().map(|&b| u32::from(b)).sum();
            let high: u32 = rom[0x40_0000..].iter().map(|&b| u32::from(b)).sum();
            low.wrapping_add(high.wrapping_mul(2)) as u16
        }
    }
}

pub fn fix_checksum(rom: &mut [u8], map: RomMap) -> Result<u16, String> {
    match map {
        RomMap::Lo => check_geometry(rom)?,
        RomMap::Hi => {
            if rom.len() < 64 * 1024 || rom.len() > 4 * 1024 * 1024 || !rom.len().is_power_of_two() {
                return Err(format!(
                    "HiROM length {} must be a power of two from 64 KiB to 4 MiB",
                    rom.len()
                ));
            }
        }
        RomMap::ExHi => {
            if rom.len() != EXHIROM_BYTES {
                return Err(format!(
                    "ExHiROM length {} must be 6 MiB ({EXHIROM_BYTES} bytes, D24 ceiling)",
                    rom.len()
                ));
            }
        }
    }
    let hdr = map.header_offset();
    let mirror_ex = map == RomMap::ExHi
        && rom[HIROM_HEADER..HIROM_HEADER + 0x16] == rom[EXHIROM_HEADER..EXHIROM_HEADER + 0x16];
    rom[hdr + 0x1C] = 0;
    rom[hdr + 0x1D] = 0;
    rom[hdr + 0x1E] = 0;
    rom[hdr + 0x1F] = 0;
    if mirror_ex {
        rom[HIROM_HEADER + 0x1C] = 0;
        rom[HIROM_HEADER + 0x1D] = 0;
        rom[HIROM_HEADER + 0x1E] = 0;
        rom[HIROM_HEADER + 0x1F] = 0;
    }
    let base = u32::from(rom_checksum_sum(rom, map));
    // ExHiROM's header lives in the upper 2 MiB mirror counted twice in the 6 MiB sum;
    // a mirrored header at 0x00FFC0 adds one more $01FE in the lower 4 MiB.
    let hdr_add = match (map, mirror_ex) {
        (RomMap::ExHi, true) => 0x5FA,
        (RomMap::ExHi, false) => 0x3FC,
        _ => 0x1FE,
    };
    let checksum = (base + hdr_add) as u16;
    let complement = !checksum;
    rom[hdr + 0x1C] = complement as u8;
    rom[hdr + 0x1D] = (complement >> 8) as u8;
    rom[hdr + 0x1E] = checksum as u8;
    rom[hdr + 0x1F] = (checksum >> 8) as u8;
    if mirror_ex {
        rom[HIROM_HEADER + 0x1C] = complement as u8;
        rom[HIROM_HEADER + 0x1D] = (complement >> 8) as u8;
        rom[HIROM_HEADER + 0x1E] = checksum as u8;
        rom[HIROM_HEADER + 0x1F] = (checksum >> 8) as u8;
    }
    Ok(checksum)
}

pub fn fix_lorom_checksum(rom: &mut [u8]) -> Result<u16, String> {
    fix_checksum(rom, RomMap::Lo)
}

fn header_plausible(rom: &[u8], hdr: usize, allowed: &[u8]) -> bool {
    if hdr + 0x40 > rom.len() {
        return false;
    }
    let mode = rom[hdr + 0x15];
    if !allowed.contains(&mode) {
        return false;
    }
    let comp = u16::from_le_bytes([rom[hdr + 0x1C], rom[hdr + 0x1D]]);
    let chk = u16::from_le_bytes([rom[hdr + 0x1E], rom[hdr + 0x1F]]);
    comp == !chk
}

fn detect_map(rom: &[u8]) -> Result<RomMap, String> {
    if rom.len() % 1024 == 512 {
        return Err("image has a 512-byte copier header; Tokens4SNES images do not".to_string());
    }
    if rom.len() == EXHIROM_BYTES {
        return Ok(RomMap::ExHi);
    }
    check_geometry(rom)?;
    if rom.len() >= 64 * 1024 && rom.len() <= 4 * 1024 * 1024 {
        let hi_mode = matches!(rom[HIROM_HEADER + 0x15], 0x21 | 0x31);
        let lo_mode = matches!(rom[LOROM_HEADER + 0x15], 0x20 | 0x30);
        if hi_mode && (!lo_mode || (header_plausible(rom, HIROM_HEADER, &[0x21, 0x31]) && !header_plausible(rom, LOROM_HEADER, &[0x20, 0x30]))) {
            return Ok(RomMap::Hi);
        }
    }
    Ok(RomMap::Lo)
}

pub fn inspect(rom: &[u8]) -> Result<SfcReport, String> {
    let map = detect_map(rom)?;
    let hdr = map.header_offset();
    let title_bytes = &rom[hdr..hdr + 21];
    // Older builders may pad the fixed-width title with NULs or spaces.
    // Discard padding before checking text that is printed by rom-check.
    let title_end = title_bytes.iter().rposition(|&b| b != b' ' && b != 0)
        .map_or(0, |i| i + 1);
    let title_bytes = &title_bytes[..title_end];
    if !title_bytes.iter().all(|b| (0x20..=0x7e).contains(b)) {
        return Err("header title contains a non-printable or non-ASCII byte".to_string());
    }
    let title = String::from_utf8_lossy(title_bytes).into_owned();
    if title.is_empty() {
        return Err("header title is empty".to_string());
    }
    let map_mode = rom[hdr + 0x15];
    match map {
        RomMap::Lo => {
            if !matches!(map_mode, 0x20 | 0x30) {
                return Err(format!(
                    "map mode ${map_mode:02X} at $00:FFD5 (file 0x7FD5) is not stock LoROM $20 or $30; HiROM, ExHiROM, and other map bytes are later lanes"
                ));
            }
        }
        RomMap::Hi => {
            if !matches!(map_mode, 0x21 | 0x31) {
                return Err(format!(
                    "map mode ${map_mode:02X} at $00:FFD5 (file 0xFFD5) is not HiROM $21 or $31"
                ));
            }
        }
        RomMap::ExHi => {
            if !matches!(map_mode, 0x25 | 0x35) {
                return Err(format!(
                    "map mode ${map_mode:02X} at $00:FFD5 (file 0x40FFD5) is not ExHiROM $25 or $35"
                ));
            }
        }
    }
    let rom_size_byte = rom[hdr + 0x17];
    if rom_size_byte >= 31 {
        return Err(format!(
            "ROM size byte {rom_size_byte} is not a shift count"
        ));
    }
    let declared = 1024u64 << rom_size_byte;
    let size_ok = match map {
        RomMap::ExHi => rom_size_byte == 13 && rom.len() == EXHIROM_BYTES,
        RomMap::Lo | RomMap::Hi => declared == rom.len() as u64,
    };
    if !size_ok {
        return Err(format!(
            "ROM size byte {rom_size_byte} declares {declared} bytes, image is {}",
            rom.len()
        ));
    }
    let complement = u16::from_le_bytes([rom[hdr + 0x1C], rom[hdr + 0x1D]]);
    let checksum = u16::from_le_bytes([rom[hdr + 0x1E], rom[hdr + 0x1F]]);
    if complement != !checksum {
        return Err(format!(
            "checksum complement ${complement:04X} is not the XOR of ${checksum:04X}"
        ));
    }
    let sum = rom_checksum_sum(rom, map);
    if sum != checksum {
        return Err(format!(
            "checksum ${checksum:04X} does not match the byte sum ${sum:04X}"
        ));
    }
    let reset = u16::from_le_bytes([rom[hdr + 0x3C], rom[hdr + 0x3D]]);
    if !(0x8000..0xFFC0).contains(&reset) {
        return Err(format!("reset vector ${reset:04X} is outside bank 0 code"));
    }
    let off = map.boot_file_offset(reset).unwrap();
    let entry = &rom[off..off + 3];
    if entry != [0x78, 0x18, 0xFB] {
        return Err(format!(
            "reset at ${reset:04X} is {:02X} {:02X} {:02X}, expected SEI CLC XCE",
            entry[0], entry[1], entry[2]
        ));
    }
    Ok(SfcReport {
        title,
        map,
        map_mode,
        chipset: rom[hdr + 0x16],
        rom_size_byte,
        ram_size_byte: rom[hdr + 0x18],
        country: rom[hdr + 0x19],
        version: rom[hdr + 0x1B],
        checksum,
        reset,
        fastrom: map_mode & 0x10 != 0,
        bytes: rom.len(),
    })
}

/// Static checks beyond the header contract. `inspect` stays the checksum
/// and reset gate so the kernel benches keep passing. The matrix bench NMI
/// stores to `$211B` on purpose, and this function rejects that image.
///
/// A direct-page write in the NMI window is read as if D is `$2100`, the page
/// the matrix loop uses. Read-modify-write counts as a write: INC, DEC, ASL,
/// LSR, ROL, ROR, TSB, and TRB, absolute or direct page. The scan is not a
/// disassembler. A `$40` ends that path only when it is the opcode. A branch
/// in the window is followed. An unconditional branch skips the bytes it
/// jumps over. A conditional branch is read both ways. A call or an indirect
/// jump is rejected, because that body is not in the window. A one-byte
/// opcode at the last byte of the image is still classified, and the scan
/// does not read past the file. The native NMI inherits any M/X width pair, and `REP` and `SEP`
/// update them along each path. An indexed write is judged by its base
/// address. The FastROM claim is the first 96 bytes at the reset
/// vector, read as instructions. `STA $420D` is opcode `$8D` only, and it
/// counts when the previous instruction is `LDA #` with bit 0 set. The
/// accumulator is not tracked through any other instruction. The last
/// straight-line write to `$420D` is the one that counts. `STZ`, a
/// read-modify-write, or a long store to a system-bank mirror clears it. `JML` and `JSL` count only
/// as opcodes, after enabling MEMSEL, into the stock linker window `$80-$FF:8000-FFFF`. A `JML` ends the path. So do
/// `JMP`, `BRA`, `BRL`, a conditional branch, `RTS`, `RTL`, `BRK`, `COP`,
/// `STP`, and an indirect jump. The flags are not tracked, and the target
/// is not followed. A `JSL` returns, so the walk continues. An RTI opcode
/// ends that path too. The same bytes later in the image do not count. HDMA
/// tables, bank-crossing weights, and the save layout are reported as not
/// checked. An execution trace is issue #17.
///
/// The reset path must also write the window, color-math, mosaic and
/// SETINI registers before it stores a display-on value to INIDISP, because
/// a console powers on with them undefined. That walk follows calls, jumps
/// and both sides of every branch, tracks M/X width, the data bank, direct
/// page and immediate loads, and reports a path it cannot finish as not
/// checked. See `display_init.rs`.
pub fn preflight(rom: &[u8]) -> Result<Vec<String>, String> {
    let report = inspect(rom)?;
    check_reset_cld(rom, report.map, report.reset)?;
    check_fastrom_claim(rom, report.map, report.fastrom)?;
    check_sram_header(rom, report.map)?;
    check_destination(rom, report.map)?;
    check_nmi_latch(rom, report.map)?;
    check_far_bank_accesses(rom, report.map, report.reset)?;
    check_hdma_d3_hazards(rom, report.map, report.reset)?;
    let mut notes = vec![
        "dynamic HDMA table reconfiguration is not checked without an execution trace (#17; static reset-window D3 register scan passed)".to_string(),
        "weight column bank boundaries are not checked without a range manifest or --packed-tables".to_string(),
        "game save allocation is not checked without a game-specific layout".to_string(),
    ];
    if let display_init::Outcome::NotChecked(why) = display_init::check(rom, report.map, report.reset)? {
        notes.push(format!("display register init is not checked: {why}"));
    }
    Ok(notes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MidnightBoard {
    Tape,
    Live,
    FastLive,
}
pub fn midnight_board(rom: &[u8], board: MidnightBoard) -> Result<(), String> {
    let report = inspect(rom)?;
    let rom_size = if board == MidnightBoard::Tape { 5 } else { 9 };
    let map = if board == MidnightBoard::FastLive { 0x30 } else { 0x20 };
    board_header(&report, "Midnight Signal", map, rom_size, 5)
}

fn board_header(report: &SfcReport, game: &str, map: u8, rom_size: u8, ram_size: u8) -> Result<(), String> {
    for (address, name, actual, required) in [
        (0xffd5, "ROM speed", report.map_mode, map),
        (0xffd6, "ROM, RAM and battery", report.chipset, 2),
        (0xffd7, "ROM capacity", report.rom_size_byte, rom_size),
        (0xffd8, "SRAM capacity", report.ram_size_byte, ram_size),
        (0xffd9, "North American destination", report.country, 1),
    ] {
        if actual != required {
            return Err(format!(
                "{game} {name} at $00:{address:04X}: expected ${required:02X}, found ${actual:02X}"
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub enum BoardProfile {
    Midnight(MidnightBoard),
    HiRom4M,
    ExHiRom6M,
    PictureLetters,
    PostcardHarbor,
    Intermission,
    VanishingAct,
    StageTrial,
    Museum,
    Turtle,
    LowWater,
}

const SAVE_LAYOUT: usize = 0x7f90;

impl BoardProfile {
    pub fn verify(self, rom: &[u8]) -> Result<String, String> {
        let (name, title, kind, ram_size, stride, used, allowed_starts) = match self {
            Self::Midnight(board) => {
                midnight_board(rom, board)?;
                return Ok("Midnight Signal board matches the selected profile with 32 KiB battery SRAM".into());
            }
            Self::HiRom4M => {
                let report = inspect(rom)?;
                if report.map != RomMap::Hi || rom.len() != 4 * 1024 * 1024 {
                    return Err(format!(
                        "HiROM 4 MiB board requires a 4 MiB HiROM image, found {} ({} bytes)",
                        report.map.name(),
                        rom.len()
                    ));
                }
                let speed = if report.fastrom { 0x31 } else { 0x21 };
                board_header(&report, "4 MiB HiROM", speed, 12, 5)?;
                return Ok(format!(
                    "4 MiB {} HiROM board (${speed:02X}) with 32 KiB battery SRAM ($30-$33/$B0-$B3:6000-$7FFF)",
                    if report.fastrom { "FastROM" } else { "SlowROM" }
                ));
            }
            Self::ExHiRom6M => {
                let report = inspect(rom)?;
                if report.map != RomMap::ExHi || rom.len() != EXHIROM_BYTES {
                    return Err(format!(
                        "ExHiROM 6 MiB board requires a 6 MiB ExHiROM image (D24), found {} ({} bytes)",
                        report.map.name(),
                        rom.len()
                    ));
                }
                let speed = if report.fastrom { 0x35 } else { 0x25 };
                board_header(&report, "6 MiB ExHiROM", speed, 13, 5)?;
                return Ok(format!(
                    "6 MiB {} ExHiROM board (${speed:02X}, D24) with 32 KiB battery SRAM ($B0-$B3:6000-$7FFF)",
                    if report.fastrom { "FastROM" } else { "SlowROM" }
                ));
            }
            Self::Intermission => ("Intermission Club", b"INTERMISSION CLUB    ", 6, 1, 16, 9, &[0][..]),
            Self::LowWater => ("Low Water Village", b"LOW WATER VILLAGE    ", 10, 1, 16, 8, &[256][..]),
            Self::Turtle => ("Super TURTLE", b"SUPER TURTLE         ", 5, 1, 16, 12, &[0][..]),
            Self::Museum => ("The Ferry Chest", b"THE FERRY CHEST      ", 3, 1, 8, 8, &[0][..]),
            Self::PictureLetters => ("Picture Letters", b"PICTURE LETTERS      ", 1, 1, 1024, 781, &[0][..]),
            Self::PostcardHarbor => ("Postcard Harbor", b"POSTCARD HARBOR      ", 1, 1, 1024, 781, &[0][..]),
            Self::VanishingAct => ("The Vanishing Act", b"THE VANISHING ACT    ", 2, 3, 8, 6, &[0, 16, 32][..]),
            Self::StageTrial => ("The Vanishing Act challenger", b"THE VANISHING ACT    ", 2, 3, 8, 6, &[48][..]),
        };
        let report = inspect(rom)?;
        // The linker fixes the address. The assembly emits the base, stride
        // and record extent from the same constants used by the save routines.
        let layout = &rom[SAVE_LAYOUT..SAVE_LAYOUT + 14];
        if &layout[..5] != b"T4SR\x01" {
            return Err(format!("{name}: missing or unsupported save layout descriptor at $00:FF90"));
        }
        let (mode, size) = if matches!(self, Self::Museum | Self::Turtle | Self::Intermission) && rom.len() == 512 * 1024
        {
            (0x30, 9)
        } else {
            (0x20, 5)
        };
        board_header(&report, name, mode, size, ram_size)?;
        let live_museum = matches!(self, Self::Museum) && size == 9;
        let live_club = matches!(self, Self::Intermission) && size == 9;
        let version = rom[LOROM_HEADER + 0x1b];
        if &rom[LOROM_HEADER..LOROM_HEADER + 21] != title
            || rom[LOROM_HEADER + 0x1a] != 0
            || !match (live_club, live_museum) {
                (true, _) => matches!(version, 1 | 2),
                (_, true) => version <= 1,
                _ => version == 0,
            }
        {
            return Err(format!("{name}: wrong cartridge title, maker code or release version"));
        }

        let start = usize::from(u16::from_le_bytes([layout[6], layout[7]]));
        let spacing = usize::from(u16::from_le_bytes([layout[9], layout[10]]));
        let bytes = usize::from(u16::from_le_bytes([layout[11], layout[12]]));
        let slots = usize::from(layout[13]);
        let capacity = 1024usize << ram_size;
        let end = start + slots * spacing;
        if layout[8] != 0x70 || bytes == 0 || bytes > spacing || slots == 0 || end > capacity {
            return Err(format!("{name}: save layout overlaps records or exceeds the {capacity}-byte SRAM window at $70:0000"));
        }
        let expected_slots = if matches!(self, Self::Intermission) { 4 } else { 2 };
        if layout[5] != kind || !allowed_starts.contains(&start) || spacing != stride || bytes != used || slots != expected_slots {
            return Err(format!("{name}: save layout differs from the selected board at $00:FF90"));
        }
        let mut result = format!("{name}: {capacity} bytes of battery SRAM; {slots} records of {bytes} bytes, stride {spacing}, reserved $70:{start:04X} through $70:{:04X}", end - 1);
        if live_club {
            let (layout, used): (&[u8], u8) = match version {
                1 => (b"T4SR\x01\x07\x40\x00\x70\x40\x00\x21\x00\x04", 33),
                2 => (b"T4SR\x01\x08\x40\x00\x70\x40\x00\x3c\x00\x04", 60),
                _ => return Err("unsupported live set version".into()),
            };
            if &rom[SAVE_LAYOUT + 14..SAVE_LAYOUT + 28] != layout {
                return Err("Intermission Club: incorrect live set list layout at $00:FF9E".into());
            }
            result.push_str(&format!("; four {used}-byte live set records, stride 64, reserved $70:0040 through $70:013F"));
        }
        if matches!(self, Self::Museum) {
            let extension = &rom[SAVE_LAYOUT + 14..SAVE_LAYOUT + 28];
            if version == 1 || extension.starts_with(b"T4SR") {
                // Live archive shares the battery with the version-one case files.
                const LIVE_FILE: &[u8] = b"T4SR\x01\x04\x10\x00\x70\x40\x00\x31\x00\x02";
                if extension != LIVE_FILE {
                    return Err("The Ferry Chest: missing or incorrect live archive layout at $00:FF9E".into());
                }
                result.push_str("; two 49-byte live records, stride 64, reserved $70:0010 through $70:008F");
            }
        }
        Ok(result)
    }
}

fn check_reset_cld(rom: &[u8], map: RomMap, reset: u16) -> Result<(), String> {
    let off = map.boot_file_offset(reset).unwrap() + 3;
    let got = rom.get(off).copied().unwrap_or(0);
    if got == 0xD8 {
        return Ok(());
    }
    Err(format!(
        "reset at ${reset:04X} fourth byte is ${got:02X}, expected CLD ($D8) at {}",
        bus_of_file_map(map, off)
    ))
}

fn check_fastrom_claim(rom: &[u8], map: RomMap, fastrom: bool) -> Result<(), String> {
    if !fastrom {
        return Ok(());
    }
    let hdr = map.header_offset();
    let reset = u16::from_le_bytes([rom[hdr + 0x3C], rom[hdr + 0x3D]]);
    let start = map.boot_file_offset(reset).unwrap();
    let end = (start + RESET_WINDOW).min(hdr);
    let FastReset { memsel, transfer, unproven_bank } = fastrom_path(&rom[start..end]);
    if let Some((bank, address, enabled)) = transfer
        && bank >= 0x80
    {
        if map == RomMap::Lo && address < 0x8000 {
            return Err(format!(
                "FastROM reset transfer to ${bank:02X}:${address:04X} is outside the stock linker's upper LoROM window; use ${bank:02X}:8000-FFFF"
            ));
        }
        if matches!(map, RomMap::Hi | RomMap::ExHi) && bank < 0xC0 && address < 0x8000 {
            return Err(format!(
                "FastROM reset transfer to ${bank:02X}:${address:04X} is outside the FastROM system mirror; use $80-$BF:8000-FFFF or $C0-$FF:0000-FFFF"
            ));
        }
        let Some(offset) = map.file_of(rom.len(), bank, address) else {
            return Err(format!(
                "FastROM reset transfer to ${bank:02X}:${address:04X} is unmapped on {}",
                map.name()
            ));
        };
        if (hdr..hdr + 0x40).contains(&offset) {
            return Err(format!(
                "FastROM reset transfer to ${bank:02X}:${address:04X} maps to reserved header/vector data at file 0x{offset:04X}"
            ));
        }
        if memsel && !enabled {
            return Err(format!(
                "FastROM reset transfer to ${bank:02X}:${address:04X} precedes MEMSEL enable at $420D"
            ));
        }
    }
    let high = transfer.is_some_and(|(bank, _, _)| bank >= 0x80);
    if memsel && high {
        return Ok(());
    }
    let missing = if !memsel && !high {
        "no STA $420D (8D 0D 42) of an LDA # with bit 0 set and no JML or JSL to bank $80-$FF"
    } else if !memsel {
        "no STA $420D (8D 0D 42) of an LDA # with bit 0 set"
    } else {
        "no JML or JSL to bank $80-$FF"
    };
    let timing = if transfer.is_some_and(|(bank, _, enabled)| bank >= 0x80 && !enabled) {
        ", high-bank transfer precedes MEMSEL proof"
    } else { "" };
    let detail = unproven_bank.map(|(offset, bank)| {
        let target = bank.map_or_else(|| "unknown DBR".to_owned(), |b| format!("DBR ${b:02X}"));
        format!(", absolute store at {} uses {target}", bus_of_file_map(map, start + offset))
    }).unwrap_or_default();
    Err(format!(
        "FastROM bit set at $00:FFD5 (file 0x{:X}) but the reset path at ${reset:04X} has {missing}{detail}{timing}",
        hdr + 0x15
    ))
}

struct FastReset {
    memsel: bool,
    transfer: Option<(u8, u16, bool)>,
    unproven_bank: Option<(usize, Option<u8>)>,
}

/// Walk the reset path as instructions. M and X start 8-bit.
/// An RTI opcode ends the walk. So does `JML`, `JMP`, `BRA`, `BRL`, a
/// conditional branch, `RTS`, `RTL`, `BRK`, `COP`, `STP`, and an indirect
/// jump. The flags are not tracked, and the target is not followed. `JSL`
/// returns, so the walk continues and the later bank byte wins.
/// `STA $420D` is opcode `$8D` only, and only when the previous instruction
/// was `LDA #` with bit 0 set. A later `STZ`, read-modify-write, indexed
/// store, or long store to a system-bank mirror clears that claim. The accumulator is not
/// tracked further.
fn fastrom_path(path: &[u8]) -> FastReset {
    let mut i = 0;
    let mut m16 = false;
    let mut x16 = false;
    let mut memsel = false;
    let mut transfer = None;
    let mut loaded_byte = None;
    let mut data_bank = Some(0u8);
    let mut pushed_byte = None;
    let mut unproven_bank = None;
    while i < path.len() {
        let op = path[i];
        // The next fetch is not known. A branch may be taken, and BRK, COP,
        // and STP do not fall through. The flags are not tracked, and the
        // target is not followed.
        if ends_fastrom_path(op) {
            break;
        }
        let len = op_len(op, m16, x16);
        if i + len > path.len() {
            break;
        }
        let abs = if len >= 3 {
            u16::from_le_bytes([path[i + 1], path[i + 2]])
        } else {
            0
        };
        let long_store = matches!(op, 0x8F | 0x9F);
        let bank = if long_store { Some(path[i + 3]) } else { data_bank };
        let system = bank.map(|b| b & 0x40 == 0);
        let wide = match op { 0x8c | 0x8e => x16, _ => m16 };
        let touches_memsel = abs == 0x420d || (wide && abs == 0x420c);
        if op == 0x8d && abs == 0x420d {
            if system != Some(false) {
                memsel = system == Some(true) && loaded_byte.is_some_and(|b| b & 1 == 1);
            }
            unproven_bank = if system == Some(true) { None } else { Some((i, bank)) };
        } else if touches_memsel && system != Some(false) && (writes_abs(op) || long_store) {
            memsel = false;
            unproven_bank = None;
        } else if matches!(op, 0x22 | 0x5C) {
            transfer = Some((path[i + 3], abs, memsel));
        }
        // Reset executes in bank zero. Recognize adjacent pushes and pulls;
        // other stack contents cannot establish a bank for an absolute write.
        match op {
            0xab => data_bank = pushed_byte,
            0x44 | 0x54 => data_bank = Some(path[i + 1]),
            0x20 | 0x22 => data_bank = None,
            _ => (),
        }
        pushed_byte = match op {
            0x4b => Some(0), // PHK
            0x8b => data_bank, // PHB
            0x48 => loaded_byte, // PHA pushes the low byte last
            _ => None,
        };
        loaded_byte = if op == 0xa9 { Some(path[i + 1]) } else { None };
        if matches!(op, 0xC2 | 0xE2) {
            apply_width(op, path[i + 1], &mut m16, &mut x16);
        }
        i += len;
        if op == 0x5C {
            break;
        }
    }
    FastReset { memsel, transfer, unproven_bank }
}

/// Opcodes after which the next byte in the window may not be fetched.
fn ends_fastrom_path(op: u8) -> bool {
    matches!(
        op,
        0x00 | 0x02 | 0x10 | 0x30 | 0x40 | 0x4C | 0x50 | 0x60 | 0x6B | 0x6C | 0x70 | 0x7C
            | 0x80 | 0x82 | 0x90 | 0xB0 | 0xD0 | 0xDB | 0xDC | 0xF0
    )
}

fn check_sram_header(rom: &[u8], map: RomMap) -> Result<(), String> {
    let hdr = map.header_offset();
    let chip = rom[hdr + 0x16];
    let ram = rom[hdr + 0x18];
    // SNESdev: $00 ROM, $01 ROM+RAM, $02 ROM+RAM+battery. Above that is a coprocessor.
    if chip > 0x02 {
        return Err(format!(
            "chipset ${chip:02X} at $00:FFD6 (file 0x{:X}) is not stock ROM, RAM, or battery; coprocessor boards are a later lane",
            hdr + 0x16
        ));
    }
    if ram > 7 {
        return Err(format!(
            "RAM size byte {ram} at $00:FFD8 (file 0x{:X}) is outside 0..=7",
            hdr + 0x18
        ));
    }
    if (chip == 0x01 || chip == 0x02) && ram == 0 {
        return Err(format!(
            "chipset ${chip:02X} at $00:FFD6 claims RAM but RAM size at $00:FFD8 is 0"
        ));
    }
    if chip == 0x00 && ram != 0 {
        return Err(format!(
            "chipset $00 at $00:FFD6 is ROM only but RAM size at $00:FFD8 is {ram}"
        ));
    }
    // Real board/emulator aliasing check (#16, proven in #1 on Mesen-S):
    // On plain LoROM < 2 MiB, declaring >= 64 KiB SRAM ($FFD8 >= $06) aliases
    // bank $71 onto $70 in hardware/Mesen-S decoders. Require 4 MiB HiROM ($31)
    // or >= 2 MiB LoROM for 64 KiB+ SRAM.
    if map == RomMap::Lo && rom.len() < 2 * 1024 * 1024 && ram >= 6 {
        let kib = 1usize << ram;
        return Err(format!(
            "LoROM SRAM aliasing hazard at $00:FFD8 (file 0x{:X}): {kib} KiB SRAM on a {} KiB LoROM aliases bank $71 onto $70; use <= 32 KiB SRAM ($FFD8 <= $05) or 4 MiB HiROM ($31)",
            hdr + 0x18,
            rom.len() / 1024
        ));
    }
    Ok(())
}

/// Bounded read-only scan of the reset window for 24-bit long instructions
/// (`$0F/$2F/$4F/$6F/$8F/$9F/$AF/$BF/$CF/$EF/$22/$5C`) targeting far banks
/// (`$40-$7D` or `$C0-$FF`), rejecting out-of-bounds ROM accesses before flash (#16).
pub fn check_far_bank_accesses(rom: &[u8], map: RomMap, reset: u16) -> Result<(), String> {
    let hdr = map.header_offset();
    let Some(start) = map.boot_file_offset(reset) else {
        return Ok(());
    };
    let end = (start + 256).min(hdr).min(rom.len());
    let path = &rom[start..end];
    let mut m16 = false;
    let mut x16 = false;
    let mut i = 0usize;
    while i < path.len() {
        let op = path[i];
        let len = op_len(op, m16, x16);
        if i + len > path.len() {
            break;
        }
        let is_long = matches!(
            op,
            0x0f | 0x2f | 0x4f | 0x6f | 0x8f | 0x9f | 0xaf | 0xbf | 0xcf | 0xef | 0x22 | 0x5c
        );
        if is_long && len == 4 {
            let addr = u16::from_le_bytes([path[i + 1], path[i + 2]]);
            let bank = path[i + 3];
            let far_bank = (0x40..=0x7d).contains(&bank) || bank >= 0xc0;
            // LoROM battery SRAM sits in $70-$7D:0000-$7FFF; skip valid LoROM SRAM stores/loads.
            let is_lorom_sram = map == RomMap::Lo && (0x70..=0x7d).contains(&bank) && addr < 0x8000;
            if far_bank && !is_lorom_sram {
                let pc_bus = bus_of_file_map(map, start + i);
                match map {
                    RomMap::Lo => {
                        let max_banks = rom.len() / 0x8000;
                        let phys_bank = usize::from(bank & 0x7f);
                        if addr < 0x8000 || phys_bank >= max_banks {
                            return Err(format!(
                                "far-bank LoROM access at {pc_bus} targets ${bank:02X}:{addr:04X}, outside {} KiB image ({max_banks} banks at $8000-$FFFF)",
                                rom.len() / 1024
                            ));
                        }
                    }
                    RomMap::Hi => {
                        let max_banks = rom.len() / 0x10000;
                        let phys_bank = usize::from(bank & 0x3f);
                        if phys_bank >= max_banks {
                            return Err(format!(
                                "far-bank HiROM access at {pc_bus} targets ${bank:02X}:{addr:04X}, outside {} KiB image ({max_banks} 64 KiB banks)",
                                rom.len() / 1024
                            ));
                        }
                    }
                    RomMap::ExHi => {
                        if map.file_of(rom.len(), bank, addr).is_none() {
                            return Err(format!(
                                "far-bank ExHiROM access at {pc_bus} targets unmapped ${bank:02X}:{addr:04X} outside {} KiB image",
                                rom.len() / 1024
                            ));
                        }
                    }
                }
            }
        }
        if matches!(op, 0xc2 | 0xe2) && i + 1 < path.len() {
            apply_width(op, path[i + 1], &mut m16, &mut x16);
        }
        i += len;
        if matches!(op, 0x00 | 0x02 | 0x40 | 0x4c | 0x5c | 0x60 | 0x6b | 0x6c | 0x80 | 0x82 | 0xdb | 0xdc) {
            break;
        }
    }
    Ok(())
}

/// Bounded read-only scan of the reset window for static HDMA setups that write
/// a D3 forbidden PPU register (`$210D-$2114` or `$211B-$2120`) into any DMA
/// channel's `BBADx` (`$43x1`) alongside an `HDMAEN` (`$420C`) enable (#16).
pub fn check_hdma_d3_hazards(rom: &[u8], map: RomMap, reset: u16) -> Result<(), String> {
    let hdr = map.header_offset();
    let Some(start) = map.boot_file_offset(reset) else {
        return Ok(());
    };
    let end = (start + 256).min(hdr).min(rom.len());
    let path = &rom[start..end];
    let mut m16 = false;
    let mut x16 = false;
    let mut last_imm_a: Option<u8> = None;
    let mut d3_bbad: [Option<(u8, usize)>; 8] = [None; 8];
    let mut i = 0usize;
    while i < path.len() {
        let op = path[i];
        let len = op_len(op, m16, x16);
        if i + len > path.len() {
            break;
        }
        if op == 0xa9 && !m16 && i + 1 < path.len() {
            last_imm_a = Some(path[i + 1]);
        } else if matches!(op, 0x8d | 0x8f) {
            let abs = u16::from_le_bytes([path[i + 1], path[i + 2]]);
            let bank_ok = op == 0x8d || (path[i + 3] & 0x40 == 0);
            if bank_ok {
                if (0x4301..=0x4371).contains(&abs) && (abs & 0x000f) == 1 {
                    let ch = ((abs - 0x4301) >> 4) as usize;
                    if let Some(reg) = last_imm_a {
                        let d3_forbidden = (0x0d..=0x14).contains(&reg) || (0x1b..=0x20).contains(&reg);
                        d3_bbad[ch] = d3_forbidden.then_some((reg, start + i));
                    } else {
                        d3_bbad[ch] = None;
                    }
                } else if abs == 0x420c
                    && let Some(mask) = last_imm_a
                {
                    for (ch, slot) in d3_bbad.iter().enumerate() {
                        if (mask & (1 << ch)) != 0
                            && let Some((reg, at)) = *slot
                        {
                            return Err(format!(
                                "D3 HDMA multiplier/scroll hazard: channel {ch} sets BBAD{ch} = ${reg:02X} (PPU $21{reg:02X}) at {} and enables HDMAEN=${mask:02X} at {}",
                                bus_of_file_map(map, at),
                                bus_of_file_map(map, start + i)
                            ));
                        }
                    }
                }
            }
            last_imm_a = None;
        } else if op == 0x9c {
            let abs = u16::from_le_bytes([path[i + 1], path[i + 2]]);
            if abs == 0x420c {
                // Disabling HDMA is always safe.
            }
            last_imm_a = None;
        } else if !matches!(op, 0xc2 | 0xe2 | 0xea) {
            last_imm_a = None;
        }
        if matches!(op, 0xc2 | 0xe2) && i + 1 < path.len() {
            apply_width(op, path[i + 1], &mut m16, &mut x16);
        }
        i += len;
        if matches!(op, 0x00 | 0x02 | 0x40 | 0x4c | 0x5c | 0x60 | 0x6b | 0x6c | 0x80 | 0x82 | 0xdb | 0xdc) {
            break;
        }
    }
    Ok(())
}

/// Verify a declared linker/converter range manifest has zero bank-boundary
/// straddles and zero overlaps with reserved header/vector bytes ($FFC0..$FFFF) (#16).
pub fn check_range_bank_bounds(
    map: RomMap,
    rom_len: usize,
    ranges: &[(&str, u8, u16, usize)],
) -> Result<(), String> {
    let bank_end: usize = 0x10000;
    for &(label, bank, addr, len) in ranges {
        if len == 0 {
            continue;
        }
        if map == RomMap::Lo && addr < 0x8000 {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} starts below LoROM $8000 window"
            ));
        }
        let Some(end) = usize::from(addr).checked_add(len) else {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} ({len} B) overflows address space"
            ));
        };
        if end > bank_end {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} ({len} B) crosses bank boundary past ${bank:02X}:FFFF"
            ));
        }
        let Some(f0) = map.file_of(rom_len, bank, addr) else {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} is outside {} KiB {} image",
                rom_len / 1024,
                map.name()
            ));
        };
        let hdr = map.header_offset();
        let Some(f_end) = f0.checked_add(len) else {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} ({len} B) overflows file offset"
            ));
        };
        if f0 < hdr + 64 && f_end > hdr {
            return Err(format!(
                "range {label} at ${bank:02X}:{addr:04X} overlaps reserved header/vectors at file 0x{hdr:X}"
            ));
        }
    }
    Ok(())
}

/// Self-test verb (`preflight-check`, wired into `ci host`, #16):
/// Proves real builds pass extended preflight and ALL 5 planted failure twins
/// (recomputed checksums, zero ROM execution) fail closed with bank/address evidence.
pub(crate) fn preflight_self_test(repo: &Path) -> Result<String, String> {
    let blank = crate::rombuild::diagnostic(repo, "rom_blank.s", &[], b"TOKENS4SNES-BLANK")?;
    preflight(&blank)?;

    // Plant 1: LoROM < 2 MiB claiming 64 KiB SRAM ($FFD8 = $06) -> aliasing hazard!
    let mut p_sram = blank.clone();
    p_sram[LOROM_HEADER + 0x16] = 0x02;
    p_sram[LOROM_HEADER + 0x18] = 0x06;
    fix_lorom_checksum(&mut p_sram)?;
    match preflight(&p_sram) {
        Err(e) if e.contains("aliasing hazard") && e.contains("$00:FFD8") => {}
        other => return Err(format!("preflight missed planted LoROM 64 KiB SRAM alias: {other:?}")),
    }

    // Plant 2: Out-of-bounds far-bank long read (`LDA f:$C40000`) on 32 KiB LoROM!
    let mut p_far = blank.clone();
    let reset_off = RomMap::Lo.boot_file_offset(inspect(&blank)?.reset).unwrap();
    // Keep SEI/CLC/XCE/CLD at +0..+3, plant `AF 00 00 C4` (`LDA f:$C40000`) at +4..+7
    p_far[reset_off + 4..reset_off + 8].copy_from_slice(&[0xaf, 0x00, 0x00, 0xc4]);
    fix_lorom_checksum(&mut p_far)?;
    match preflight(&p_far) {
        Err(e) if e.contains("far-bank LoROM") && e.contains("$C4:0000") => {}
        other => return Err(format!("preflight missed planted far-bank $C4:0000 access: {other:?}")),
    }

    // Plant 3: Static D3 HDMA hazard (`LDA #$1B / STA $4301 / LDA #$01 / STA $420C`)!
    let mut p_hdma = blank.clone();
    p_hdma[reset_off + 4..reset_off + 14].copy_from_slice(&[
        0xa9, 0x1b, // LDA #$1B (PPU $211B M7A multiply latch!)
        0x8d, 0x01, 0x43, // STA $4301 (BBAD0)
        0xa9, 0x01, // LDA #$01
        0x8d, 0x0c, 0x42, // STA $420C (HDMAEN ch 0)
    ]);
    fix_lorom_checksum(&mut p_hdma)?;
    match preflight(&p_hdma) {
        Err(e) if e.contains("D3 HDMA") && e.contains("$211B") => {}
        other => return Err(format!("preflight missed planted D3 HDMA $211B hazard: {other:?}")),
    }

    // Plant 4: Weight column crossing a LoROM bank boundary (`$81:FF80 + 256 B`)!
    check_range_bank_bounds(RomMap::Lo, 512 * 1024, &[("layer0_wq", 0x81, 0x8000, 0x4000)])?;
    match check_range_bank_bounds(RomMap::Lo, 512 * 1024, &[("straddle_wq", 0x81, 0xff80, 256)]) {
        Err(e) if e.contains("crosses bank boundary") && e.contains("$81:FF80") => {}
        other => return Err(format!("preflight missed planted bank-straddling range: {other:?}")),
    }

    // Plant 5: Weight range overlapping LoROM header/vectors (`$00:FF00 + 256 B`)!
    match check_range_bank_bounds(RomMap::Lo, 512 * 1024, &[("hdr_hit", 0x00, 0xff00, 256)]) {
        Err(e) if e.contains("overlaps reserved header") => {}
        other => return Err(format!("preflight missed planted header overlap: {other:?}")),
    }

    Ok(
        "preflight-check OK (blank LoROM passes; 5/5 planted hazards caught with bank/address evidence: LoROM 64K SRAM alias, far-bank $C4:0000 OOB, D3 HDMA $211B, bank straddle $81:FF80, header overlap)".into()
    )
}

fn check_destination(rom: &[u8], map: RomMap) -> Result<(), String> {
    let hdr = map.header_offset();
    // SNESdev: $00 and $01 are always NTSC. Other codes are not settled here.
    let country = rom[hdr + 0x19];
    if matches!(country, 0x00 | 0x01) {
        return Ok(());
    }
    Err(format!(
        "destination ${country:02X} at $00:FFD9 (file 0x{:X}) is not stock NTSC $00 or $01",
        hdr + 0x19
    ))
}

fn check_nmi_latch(rom: &[u8], map: RomMap) -> Result<(), String> {
    let hdr = map.header_offset();
    let vec = u16::from_le_bytes([rom[hdr + 0x2A], rom[hdr + 0x2B]]);
    let Some(start) = map.boot_file_offset(vec) else {
        return Err(format!(
            "NMI vector ${vec:04X} at $00:FFEA (file 0x{:X}) is outside the ROM window",
            hdr + 0x2A
        ));
    };
    if start >= rom.len() {
        return Err(format!(
            "NMI vector ${vec:04X} at $00:FFEA points past the image"
        ));
    }
    let bank_end = hdr + 0x40;
    let end = (start + NMI_WINDOW).min(bank_end).min(rom.len());
    // File offset, M width, X width. The FastROM walk stops at a branch
    // because a proof past it may not run. This walk follows, because a
    // store past it may.
    let incoming = |pc| [(pc, true, true), (pc, true, false), (pc, false, true), (pc, false, false)];
    let mut work = Vec::from(incoming(start));
    let mut seen = vec![0u8; end - start];
    while let Some((i, m16, x16)) = work.pop() {
        if i >= end {
            return Err(format!("NMI ${vec:04X} falls through its scan window after {}", bus_of_file_map(map, i - 1)));
        }
        let bit = 1u8 << (u8::from(m16) + 2 * u8::from(x16));
        if seen[i - start] & bit != 0 {
            continue;
        }
        seen[i - start] |= bit;
        let op = rom[i];
        // RTI leaves the handler. STP fetches nothing further.
        if matches!(op, 0x40 | 0xDB) {
            continue;
        }
        let len = op_len(op, m16, x16);
        if i + len > end {
            return Err(format!("NMI ${vec:04X} has a truncated instruction at {}", bus_of_file_map(map, i)));
        }
        if let Some(err) = nmi_store(rom, map, i, vec, m16, x16) {
            return Err(err);
        }
        if op == 0x28 { // PLP restores the interrupted or another saved status.
            work.extend(incoming(i + len));
            continue;
        }
        if op == 0xfb {
            return Err(format!("NMI changes emulation mode at {}; width after XCE is not proven", bus_of_file_map(map, i)));
        }
        let mut next_m = m16;
        let mut next_x = x16;
        if matches!(op, 0xC2 | 0xE2) {
            apply_width(op, rom[i + 1], &mut next_m, &mut next_x);
        }
        match nmi_transfer(rom, map, i, op) {
            NmiXfer::Fall => work.push((i + len, next_m, next_x)),
            NmiXfer::Go { target, also_fall } => {
                if target < start as isize || target >= end as isize {
                    return Err(format!(
                        "NMI ${vec:04X} at $00:FFEA branches outside the {NMI_WINDOW}-byte window at {}",
                        bus_of_file_map(map, i)
                    ));
                }
                work.push((target as usize, next_m, next_x));
                if also_fall {
                    work.push((i + len, next_m, next_x));
                }
            }
            NmiXfer::Opaque => {
                return Err(format!(
                    "NMI ${vec:04X} at $00:FFEA leaves the scan at {}; a call or indirect jump is not followed",
                    bus_of_file_map(map, i)
                ));
            }
        }
    }
    Ok(())
}

enum NmiXfer {
    Fall,
    Go { target: isize, also_fall: bool },
    Opaque,
}

fn nmi_transfer(rom: &[u8], map: RomMap, i: usize, op: u8) -> NmiXfer {
    // The caller kept this instruction inside the window, so an operand that
    // the length accounts for is in the image. A one-byte opcode has none.
    match op {
        0x80 | 0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => {
            let rel8 = i as isize + 2 + rom[i + 1] as i8 as isize;
            NmiXfer::Go {
                target: rel8,
                also_fall: op != 0x80,
            }
        }
        0x82 => {
            let rel = i16::from_le_bytes([rom[i + 1], rom[i + 2]]) as isize;
            NmiXfer::Go {
                target: i as isize + 3 + rel,
                also_fall: false,
            }
        }
        0x4C => {
            let addr = u16::from_le_bytes([rom[i + 1], rom[i + 2]]);
            NmiXfer::Go {
                target: map.boot_file_offset(addr).map_or(-1, |o| o as isize),
                also_fall: false,
            }
        }
        0x00 | 0x02 | 0x20 | 0x22 | 0x5C | 0x60 | 0x6B | 0x6C | 0x7C | 0xDC | 0xFC => NmiXfer::Opaque,
        _ => NmiXfer::Fall,
    }
}

fn nmi_store(rom: &[u8], map: RomMap, i: usize, vec: u16, m16: bool, x16: bool) -> Option<String> {
    let op = rom[i];
    let dp = writes_dp(op);
    let (bank, base) = if dp {
        (0, 0x2100 + u16::from(rom[i + 1]))
    } else if writes_abs(op) || matches!(op, 0x8F | 0x9F) {
        let bank = if matches!(op, 0x8F | 0x9F) { rom[i + 3] } else { 0 };
        if bank & 0x40 != 0 {
            return None;
        }
        (bank, u16::from_le_bytes([rom[i + 1], rom[i + 2]]))
    } else {
        return None;
    };
    // STX and STY follow X, while STA, STZ and read-modify-write follow M.
    let wide = match op {
        0x84 | 0x86 | 0x8C | 0x8E | 0x94 | 0x96 => x16,
        _ => m16,
    };
    let hit = (0..=u16::from(wide))
        .map(|offset| base.wrapping_add(offset))
        .find(|&addr| latch_addr(addr))?;
    let mode = if dp {
        format!("direct page ${:02X} (D=$2100) ", rom[i + 1])
    } else {
        String::new()
    };
    Some(format!(
        "NMI ${vec:04X} at $00:FFEA stores {mode}${hit:04X} via ${bank:02X}:{base:04X} at {}",
        bus_of_file_map(map, i)
    ))
}

/// Instruction length. Immediates use M or X. Other lengths do not.
fn op_len(op: u8, m16: bool, x16: bool) -> usize {
    let imm_m = if m16 { 3 } else { 2 };
    let imm_x = if x16 { 3 } else { 2 };
    match op {
        0x08 | 0x0A | 0x0B | 0x18 | 0x1A | 0x1B | 0x28 | 0x2A | 0x2B | 0x38 | 0x3A | 0x3B | 0x40
        | 0x48 | 0x4A | 0x4B | 0x58 | 0x5A | 0x5B | 0x60 | 0x68 | 0x6A | 0x6B | 0x78 | 0x7A
        | 0x7B | 0x88 | 0x8A | 0x8B | 0x98 | 0x9A | 0x9B | 0xA8 | 0xAA | 0xAB | 0xB8 | 0xBA
        | 0xBB | 0xC8 | 0xCA | 0xCB | 0xD8 | 0xDA | 0xDB | 0xE8 | 0xEA | 0xEB | 0xF8 | 0xFA
        | 0xFB => 1,
        0x00 | 0x02 | 0x10 | 0x30 | 0x42 | 0x50 | 0x70 | 0x80 | 0x90 | 0xB0 | 0xC2 | 0xD0
        | 0xE2 | 0xF0 => 2,
        0xA9 | 0x69 | 0xE9 | 0xC9 | 0x29 | 0x09 | 0x49 | 0x89 => imm_m,
        0xA0 | 0xA2 | 0xC0 | 0xE0 => imm_x,
        0x01 | 0x03 | 0x04 | 0x05 | 0x06 | 0x07 | 0x11 | 0x12 | 0x13 | 0x14 | 0x15 | 0x16 | 0x17
        | 0x21 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x31 | 0x32 | 0x33 | 0x34 | 0x35 | 0x36
        | 0x37 | 0x41 | 0x43 | 0x45 | 0x46 | 0x47 | 0x51 | 0x52 | 0x53 | 0x55 | 0x56 | 0x57
        | 0x61 | 0x63 | 0x64 | 0x65 | 0x66 | 0x67 | 0x71 | 0x72 | 0x73 | 0x74 | 0x75 | 0x76
        | 0x77 | 0x81 | 0x83 | 0x84 | 0x85 | 0x86 | 0x87 | 0x91 | 0x92 | 0x93 | 0x94 | 0x95
        | 0x96 | 0x97 | 0xA1 | 0xA3 | 0xA4 | 0xA5 | 0xA6 | 0xA7 | 0xB1 | 0xB2 | 0xB3 | 0xB4
        | 0xB5 | 0xB6 | 0xB7 | 0xC1 | 0xC3 | 0xC4 | 0xC5 | 0xC6 | 0xC7 | 0xD1 | 0xD2 | 0xD3
        | 0xD4 | 0xD5 | 0xD6 | 0xD7 | 0xE1 | 0xE3 | 0xE4 | 0xE5 | 0xE6 | 0xE7 | 0xF1 | 0xF2
        | 0xF3 | 0xF5 | 0xF6 | 0xF7 => 2,
        0x0C | 0x0D | 0x0E | 0x19 | 0x1C | 0x1D | 0x1E | 0x20 | 0x2C | 0x2D | 0x2E | 0x39 | 0x3C
        | 0x3D | 0x3E | 0x44 | 0x4C | 0x4D | 0x4E | 0x54 | 0x59 | 0x5D | 0x5E | 0x62 | 0x6C
        | 0x6D | 0x6E | 0x79 | 0x7C | 0x7D | 0x7E | 0x82 | 0x8C | 0x8D | 0x8E | 0x99 | 0x9C
        | 0x9D | 0x9E | 0xAC | 0xAD | 0xAE | 0xB9 | 0xBC | 0xBD | 0xBE | 0xCC | 0xCD | 0xCE
        | 0xD9 | 0xDC | 0xDD | 0xDE | 0xEC | 0xED | 0xEE | 0xF4 | 0xF9 | 0xFC | 0xFD | 0xFE => 3,
        0x0F | 0x1F | 0x22 | 0x2F | 0x3F | 0x4F | 0x5C | 0x5F | 0x6F | 0x7F | 0x8F | 0x9F | 0xAF
        | 0xBF | 0xCF | 0xDF | 0xEF | 0xFF => 4,
    }
}

/// `REP` clears status bits. `SEP` sets them. Bit 5 set means 8-bit A.
/// Bit 4 set means 8-bit X and Y.
fn apply_width(op: u8, mask: u8, m16: &mut bool, x16: &mut bool) {
    // REP clears the named status bits, which widens A or the index.
    let wide = op == 0xC2;
    if mask & 0x20 != 0 {
        *m16 = wide;
    }
    if mask & 0x10 != 0 {
        *x16 = wide;
    }
}

fn latch_addr(addr: u16) -> bool {
    matches!(addr, 0x210D | 0x210E | 0x211B..=0x2120)
}

/// Absolute stores and read-modify-write. The base is the address operand.
/// STY/STA/STX/STZ and their indexed forms, plus TSB, TRB, ASL, ROL, LSR,
/// ROR, DEC, and INC.
fn writes_abs(op: u8) -> bool {
    matches!(
        op,
        0x0C | 0x0E | 0x1C | 0x1E | 0x2E | 0x3E | 0x4E | 0x5E | 0x6E | 0x7E | 0x8C | 0x8D | 0x8E
            | 0x99 | 0x9C | 0x9D | 0x9E | 0xCE | 0xDE | 0xEE | 0xFE
    )
}

/// Direct-page stores and read-modify-write. Same groups as `writes_abs`.
fn writes_dp(op: u8) -> bool {
    matches!(
        op,
        0x04 | 0x06 | 0x14 | 0x16 | 0x26 | 0x36 | 0x46 | 0x56 | 0x64 | 0x66 | 0x74 | 0x76 | 0x84
            | 0x85 | 0x86 | 0x94 | 0x95 | 0x96 | 0xC6 | 0xD6 | 0xE6 | 0xF6
    )
}

fn bus_of_file_map(map: RomMap, off: usize) -> String {
    match map {
        RomMap::Lo => {
            let bank = off / 0x8000;
            let addr = 0x8000 + (off % 0x8000);
            format!("${bank:02X}:{addr:04X} (file 0x{off:X})")
        }
        RomMap::Hi => {
            let bank = 0xC0 + (off >> 16);
            let addr = off & 0xFFFF;
            format!("${bank:02X}:{addr:04X} (file 0x{off:X})")
        }
        RomMap::ExHi => {
            let (bank, addr) = if off < 0x40_0000 {
                (0xC0 + (off >> 16), off & 0xFFFF)
            } else {
                (0x40 + ((off - 0x40_0000) >> 16), off & 0xFFFF)
            };
            format!("${bank:02X}:{addr:04X} (file 0x{off:X})")
        }
    }
}

fn check_geometry(rom: &[u8]) -> Result<(), String> {
    if rom.len() % 1024 == 512 {
        return Err("image has a 512-byte copier header; Tokens4SNES images do not".to_string());
    }
    if rom.len() < MIN_ROM || rom.len() > MAX_ROM || !rom.len().is_power_of_two() {
        return Err(format!(
            "image length {} is outside a power-of-two LoROM from 32 KiB to 8 MiB",
            rom.len()
        ));
    }
    Ok(())
}

/// `canonicalize`, but on Windows without the `\\?\` verbatim prefix that
/// ca65, ld65 and libretro cores cannot open. UNC verbatim paths are kept.
pub trait PlainCanonical {
    fn plain_canonicalize(&self) -> std::io::Result<std::path::PathBuf>;
}

impl PlainCanonical for std::path::Path {
    fn plain_canonicalize(&self) -> std::io::Result<std::path::PathBuf> {
        let canon = self.canonicalize()?;
        #[cfg(windows)]
        {
            let text = canon.to_string_lossy();
            if let Some(rest) = text.strip_prefix(r"\\?\")
                && !rest.starts_with("UNC\\")
            {
                return Ok(std::path::PathBuf::from(rest));
            }
        }
        Ok(canon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn byte_sum(rom: &[u8]) -> u16 {
        rom.iter().fold(0u32, |acc, b| acc + u32::from(*b)) as u16
    }

    #[test]
    fn capped_read_rejects_a_directory_and_stops_at_the_cap() {
        let scratch_dir = crate::scratch::Scratch::new("cap").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let err = read_capped(&dir, 16).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
        let file = dir.join("ok.bin");
        fs::write(&file, [1, 2, 3, 4]).unwrap();
        assert_eq!(read_capped(&file, 4).unwrap(), vec![1, 2, 3, 4]);
        let err = read_capped(&file, 3).unwrap_err();
        assert!(err.contains("byte cap"), "{err}");
    }

    #[test]
    #[cfg(unix)] // symlinks, FIFOs or raw OsStr bytes
    fn capped_read_rejects_a_fifo_without_opening_it() {
        let scratch_dir = crate::scratch::Scratch::new("cap-fifo").unwrap();
        let dir = scratch_dir.path().to_path_buf();
        let fifo = dir.join("pipe.bin");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let err = read_capped(&fifo, 16).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
        let via = dir.join("pipe.link");
        std::os::unix::fs::symlink(&fifo, &via).unwrap();
        let err = read_capped(&via, 16).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
        let file = dir.join("ok.bin");
        fs::write(&file, [1, 2, 3, 4]).unwrap();
        let link = dir.join("ok.link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(read_capped(&link, 16).unwrap(), vec![1, 2, 3, 4]);
    }

    #[test]
    fn checksum_matches_its_own_byte_sum() {
        let mut state = 0x1234_5678u32;
        for n in 0..8 {
            let mut rom = vec![0u8; 32 * 1024];
            for b in &mut rom {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                *b = (state >> 16) as u8;
            }
            rom[0x100] = n;
            let stored = fix_lorom_checksum(&mut rom).unwrap();
            let complement =
                u16::from_le_bytes([rom[LOROM_HEADER + 0x1C], rom[LOROM_HEADER + 0x1D]]);
            assert_eq!(complement, !stored);
            assert_eq!(byte_sum(&rom), stored);
            rom[0x200] ^= 0x01;
            assert_ne!(byte_sum(&rom), stored);
        }
    }

    #[test]
    fn inspect_accepts_a_header_that_follows_the_reset_contract() {
        let mut rom = vec![0u8; 32 * 1024];
        rom[0] = 0x78;
        rom[1] = 0x18;
        rom[2] = 0xFB;
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        let title = b"TOKENS4SNES";
        rom[LOROM_HEADER..LOROM_HEADER + title.len()].copy_from_slice(title);
        for b in &mut rom[LOROM_HEADER + title.len()..LOROM_HEADER + 21] {
            *b = b' ';
        }
        rom[LOROM_HEADER + 0x15] = 0x20;
        rom[LOROM_HEADER + 0x17] = 5;
        fix_lorom_checksum(&mut rom).unwrap();
        let report = inspect(&rom).unwrap();
        assert_eq!(report.title, "TOKENS4SNES");
        assert!(!report.fastrom);
        assert_eq!(report.reset, 0x8000);
    }

    #[test]
    fn rejects_a_copier_header_and_a_non_power_of_two() {
        assert!(inspect(&vec![0u8; 32 * 1024 + 512]).is_err());
        assert!(inspect(&vec![0u8; 40 * 1024]).is_err());
    }

    fn base_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 32 * 1024];
        // Reset at $8000 is SEI CLC XCE CLD. Native NMI at $8004 is a lone RTI.
        rom[0] = 0x78;
        rom[1] = 0x18;
        rom[2] = 0xFB;
        rom[3] = 0xD8;
        rom[4] = 0x40;
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        rom[0x7FEA] = 0x04;
        rom[0x7FEB] = 0x80;
        let title = b"TOKENS4SNES";
        rom[LOROM_HEADER..LOROM_HEADER + title.len()].copy_from_slice(title);
        for b in &mut rom[LOROM_HEADER + title.len()..LOROM_HEADER + 21] {
            *b = b' ';
        }
        rom[LOROM_HEADER + 0x15] = 0x20;
        rom[LOROM_HEADER + 0x16] = 0x00;
        rom[LOROM_HEADER + 0x17] = 5;
        rom[LOROM_HEADER + 0x18] = 0;
        fix_lorom_checksum(&mut rom).unwrap();
        rom
    }

    #[test]
    fn printed_titles_handle_padding_and_reject_embedded_controls() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 11..LOROM_HEADER + 21].fill(0);
        fix_lorom_checksum(&mut rom).unwrap();
        assert_eq!(inspect(&rom).unwrap().title, "TOKENS4SNES");
        for byte in [0, 9, 10, 27, 127, 128] {
            rom[LOROM_HEADER + 2] = byte;
            fix_lorom_checksum(&mut rom).unwrap();
            assert!(inspect(&rom).unwrap_err().contains("header title"));
        }
        rom[LOROM_HEADER..LOROM_HEADER + 11].fill(b' ');
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(inspect(&rom).unwrap_err().contains("empty"));
    }

    #[test]
    fn midnight_board_rejects_rechecksummed_header_substitutions() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x16] = 2;
        rom[LOROM_HEADER + 0x18] = 5;
        rom[LOROM_HEADER + 0x19] = 1;
        fix_lorom_checksum(&mut rom).unwrap();
        midnight_board(&rom, MidnightBoard::Tape).unwrap();
        assert!(midnight_board(&rom, MidnightBoard::Live).unwrap_err().contains("$00:FFD7"));
        for (field, value, address) in [
            (0x15, 0x30, "$00:FFD5"),
            (0x16, 1, "$00:FFD6"),
            (0x18, 4, "$00:FFD8"),
            (0x19, 0, "$00:FFD9"),
        ] {
            let mut changed = rom.clone();
            changed[LOROM_HEADER + field] = value;
            fix_lorom_checksum(&mut changed).unwrap();
            assert!(midnight_board(&changed, MidnightBoard::Tape).unwrap_err().contains(address));
        }
        rom.resize(512 * 1024, 0xff);
        rom[LOROM_HEADER + 0x17] = 9;
        fix_lorom_checksum(&mut rom).unwrap();
        midnight_board(&rom, MidnightBoard::Live).unwrap();
        assert!(midnight_board(&rom, MidnightBoard::FastLive).unwrap_err().contains("$00:FFD5"));
        assert!(midnight_board(&rom, MidnightBoard::Tape).unwrap_err().contains("$00:FFD7"));
    }

    #[test]
    fn game_boards_check_rechecksummed_substitutions_and_legacy_images() {
        for (profile, title, kind, ram_size, stride, used, starts) in [
            (BoardProfile::Intermission, b"INTERMISSION CLUB    ", 6, 1, 16u16, 9u16, &[0u16][..]),
            (BoardProfile::LowWater, b"LOW WATER VILLAGE    ", 10, 1, 16u16, 8u16, &[256u16][..]),
            (BoardProfile::Turtle, b"SUPER TURTLE         ", 5, 1, 16u16, 12u16, &[0u16][..]),
            (BoardProfile::Museum, b"THE FERRY CHEST      ", 3, 1, 8u16, 8u16, &[0u16][..]),
            (BoardProfile::PictureLetters, b"PICTURE LETTERS      ", 1, 1, 1024u16, 781u16, &[0u16][..]),
            (BoardProfile::PostcardHarbor, b"POSTCARD HARBOR      ", 1, 1, 1024u16, 781u16, &[0u16][..]),
            (BoardProfile::VanishingAct, b"THE VANISHING ACT    ", 2, 3, 8, 6, &[0, 16, 32][..]),
            (BoardProfile::StageTrial, b"THE VANISHING ACT    ", 2, 3, 8, 6, &[48][..]),
        ] {
            let mut rom = base_rom();
            rom[LOROM_HEADER..LOROM_HEADER + 21].copy_from_slice(title);
            rom[LOROM_HEADER + 0x16..LOROM_HEADER + 0x1a].copy_from_slice(&[2, 5, ram_size, 1]);
            fix_lorom_checksum(&mut rom).unwrap();
            preflight(&rom).unwrap();
            assert!(profile.verify(&rom).unwrap_err().contains("unsupported save layout"));
            let d = &mut rom[SAVE_LAYOUT..SAVE_LAYOUT + 14];
            d[..6].copy_from_slice(&[b'T', b'4', b'S', b'R', 1, kind]);
            d[8] = 0x70;
            d[9..11].copy_from_slice(&stride.to_le_bytes());
            d[11..13].copy_from_slice(&used.to_le_bytes());
            d[13] = if matches!(profile, BoardProfile::Intermission) { 4 } else { 2 };
            for &base in starts {
                rom[SAVE_LAYOUT + 6..SAVE_LAYOUT + 8].copy_from_slice(&base.to_le_bytes());
                fix_lorom_checksum(&mut rom).unwrap();
                profile.verify(&rom).unwrap();
            }
            for (field, value, why) in [
                (LOROM_HEADER, b'X', "title"),
                (LOROM_HEADER + 0x15, 0x30, "FFD5"),
                (LOROM_HEADER + 0x16, 1, "FFD6"),
                (LOROM_HEADER + 0x18, 2, "FFD8"),
                (LOROM_HEADER + 0x19, 0, "FFD9"),
                (LOROM_HEADER + 0x1a, 1, "maker"),
                (LOROM_HEADER + 0x1b, 1, "version"),
                (SAVE_LAYOUT + 4, 2, "unsupported"),
                (SAVE_LAYOUT + 5, 9, "selected board"),
                (SAVE_LAYOUT + 7, 0x7f, "exceeds"),
                (SAVE_LAYOUT + 8, 0x71, "SRAM window"),
                (SAVE_LAYOUT + 10, 0xff, "exceeds"),
                (SAVE_LAYOUT + 12, 0xff, "overlaps"),
                (SAVE_LAYOUT + 13, 0, "SRAM window"),
                (SAVE_LAYOUT + 13, 1, "selected board"),
            ] {
                let mut wrong = rom.clone();
                wrong[field] = value;
                fix_lorom_checksum(&mut wrong).unwrap();
                assert!(profile.verify(&wrong).unwrap_err().contains(why), "field {field:04X}");
            }
            if matches!(profile, BoardProfile::Turtle | BoardProfile::Intermission) {
                let mut live = rom.clone();
                live.resize(512 * 1024, 0xff);
                live[LOROM_HEADER + 0x17] = 9;
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap_err().contains("FFD5"));
                live[LOROM_HEADER + 0x15] = 0x30;
                fix_lorom_checksum(&mut live).unwrap();
                if matches!(profile, BoardProfile::Intermission) {
                    assert!(profile.verify(&live).unwrap_err().contains("version"));
                    live[LOROM_HEADER + 0x1b] = 1;
                    fix_lorom_checksum(&mut live).unwrap();
                    assert!(profile.verify(&live).unwrap_err().contains("live set list"));
                    let extension = SAVE_LAYOUT + 14;
                    live[extension..extension + 14].copy_from_slice(b"T4SR\x01\x07\x40\x00\x70\x40\x00\x21\x00\x04");
                    let mut long = live.clone();
                    long[LOROM_HEADER + 0x1b] = 2;
                    fix_lorom_checksum(&mut long).unwrap();
                    assert!(profile.verify(&long).unwrap_err().contains("live set list"));
                    long[extension+5]=8;
                    long[extension+11]=60;
                    fix_lorom_checksum(&mut long).unwrap();
                    assert!(profile.verify(&long).unwrap().contains("four 60-byte"));
                    long[LOROM_HEADER + 0x1b]=1;
                    fix_lorom_checksum(&mut long).unwrap();
                    assert!(profile.verify(&long).unwrap_err().contains("live set list"));
                    for i in 0..14 {
                        let mut bad = live.clone();
                        bad[extension + i] ^= 1;
                        fix_lorom_checksum(&mut bad).unwrap();
                        assert!(profile.verify(&bad).unwrap_err().contains("live set list"));
                    }
                    fix_lorom_checksum(&mut live).unwrap();
                }
                profile.verify(&live).unwrap();
                live[SAVE_LAYOUT + 9] = 8;
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap_err().contains("overlaps"));
            }
            if matches!(profile, BoardProfile::Museum) {
                let mut live = rom.clone();
                live.resize(512 * 1024, 0xff);
                live[LOROM_HEADER + 0x17] = 9;
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap_err().contains("FFD5"));
                live[LOROM_HEADER + 0x15] = 0x30;
                fix_lorom_checksum(&mut live).unwrap();
                profile.verify(&live).unwrap();
                live[LOROM_HEADER + 0x1b] = 1;
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap_err().contains("live archive"));
                let ext = SAVE_LAYOUT + 14;
                live[ext..ext+14].copy_from_slice(b"T4SR\x01\x04\x10\x00\x70\x40\x00\x31\x00\x02");
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap().contains("through $70:008F"));
                for field in 0..14 {
                    let mut bad = live.clone();
                    bad[ext + field] ^= 1;
                    fix_lorom_checksum(&mut bad).unwrap();
                    assert!(profile.verify(&bad).unwrap_err().contains("live archive"));
                }
                live[SAVE_LAYOUT + 11] = 9;
                fix_lorom_checksum(&mut live).unwrap();
                assert!(profile.verify(&live).unwrap_err().contains("overlaps"));
            }
            rom.resize(65536, 0xff);
            rom[LOROM_HEADER + 0x17] = 6;
            fix_lorom_checksum(&mut rom).unwrap();
            assert!(profile.verify(&rom).unwrap_err().contains("FFD7"));
        }
    }

    #[test]
    fn preflight_accepts_a_slowrom_with_an_empty_nmi() {
        let rom = base_rom();
        let notes = preflight(&rom).unwrap();
        assert!(notes.iter().any(|n| n.contains("not checked")));
    }

    #[test]
    fn preflight_rejects_a_map_byte_outside_20_and_30() {
        // $00 and $10 have a LoROM low nibble. $21, $23, and $31 are other maps.
        for mode in [0x00u8, 0x10, 0x21, 0x23, 0x31, 0x40] {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x15] = mode;
            fix_lorom_checksum(&mut rom).unwrap();
            let err = preflight(&rom).unwrap_err();
            assert!(err.contains(&format!("map mode ${mode:02X}")), "{err}");
            assert!(err.contains("$00:FFD5"), "{err}");
            assert!(err.contains("$20 or $30"), "{err}");
        }
    }

    #[test]
    fn preflight_rejects_a_reset_that_skips_cld() {
        let mut rom = base_rom();
        rom[3] = 0xEA;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("CLD"), "{err}");
        assert!(err.contains("$EA"), "{err}");
        assert!(err.contains("$00:8003"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_destination_outside_00_and_01() {
        // $02 is Europe. $0F is Canada. The page does not call either always NTSC.
        for country in [0x02u8, 0x0F, 0x10] {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x19] = country;
            fix_lorom_checksum(&mut rom).unwrap();
            let err = preflight(&rom).unwrap_err();
            assert!(
                err.contains(&format!("destination ${country:02X}")),
                "{err}"
            );
            assert!(err.contains("$00:FFD9"), "{err}");
            assert!(err.contains("$00 or $01"), "{err}");
        }
    }

    #[test]
    fn preflight_accepts_japan_and_north_america() {
        for country in [0x00u8, 0x01] {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x19] = country;
            fix_lorom_checksum(&mut rom).unwrap();
            let notes = preflight(&rom).unwrap();
            assert_eq!(notes.len(), 3);
        }
    }

    #[test]
    fn preflight_rejects_a_fastrom_bit_without_memsel_or_a_high_bank() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$00:FFD5"), "{err}");
        assert!(err.contains("8D 0D 42"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_coprocessor_chipset() {
        for chip in [0x03u8, 0x13, 0x35, 0xF0] {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x16] = chip;
            fix_lorom_checksum(&mut rom).unwrap();
            let err = preflight(&rom).unwrap_err();
            assert!(err.contains(&format!("chipset ${chip:02X}")), "{err}");
            assert!(err.contains("$00:FFD6"), "{err}");
            assert!(err.contains("coprocessor"), "{err}");
        }
    }

    #[test]
    fn preflight_accepts_stock_ram_and_battery_chipsets() {
        for (chip, ram) in [(0x01u8, 1u8), (0x02, 5)] {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x16] = chip;
            rom[LOROM_HEADER + 0x18] = ram;
            fix_lorom_checksum(&mut rom).unwrap();
            let notes = preflight(&rom).unwrap();
            assert_eq!(notes.len(), 3);
            assert!(notes.iter().all(|n| n.contains("not checked")));
        }
    }

    #[test]
    fn preflight_rejects_battery_ram_with_a_zero_size() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x16] = 0x02;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$00:FFD6"), "{err}");
        assert!(err.contains("$00:FFD8"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_direct_page_nmi_store_when_d_is_2100() {
        let mut rom = base_rom();
        rom[0x100] = 0x85;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("direct page $1B"), "{err}");
        assert!(err.contains("$211B"), "{err}");
        assert!(err.contains("$00:FFEA"), "{err}");
        assert!(err.contains("file 0x100"), "{err}");
    }

    #[test]
    fn preflight_accepts_a_direct_page_store_outside_the_latch() {
        let mut rom = base_rom();
        rom[0x100] = 0x85;
        rom[0x101] = 0x00;
        rom[0x102] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let notes = preflight(&rom).unwrap();
        assert_eq!(notes.len(), 3);
        assert!(notes.iter().any(|n| n.contains("HDMA")));
        assert!(notes.iter().all(|n| n.contains("not checked")));
    }

    #[test]
    fn preflight_rejects_an_nmi_store_after_lda_immediate_40() {
        let mut rom = base_rom();
        // LDA #$40, STA $211B, RTI. The immediate must not end the scan.
        rom[0x100] = 0xA9;
        rom[0x101] = 0x40;
        rom[0x102] = 0x8D;
        rom[0x103] = 0x1B;
        rom[0x104] = 0x21;
        rom[0x105] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
        assert!(err.contains("$00:8102"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_nmi_store_after_a_16_bit_immediate() {
        let mut rom = base_rom();
        // REP #$20, LDA #$0040, STA $211B, RTI.
        rom[0x100] = 0xC2;
        rom[0x101] = 0x20;
        rom[0x102] = 0xA9;
        rom[0x103] = 0x40;
        rom[0x104] = 0x00;
        rom[0x105] = 0x8D;
        rom[0x106] = 0x1B;
        rom[0x107] = 0x21;
        rom[0x108] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
        assert!(err.contains("$00:8105"), "{err}");
    }

    #[test]
    fn preflight_accepts_an_nmi_whose_only_40_is_an_immediate() {
        let mut rom = base_rom();
        rom[0x100] = 0xA9;
        rom[0x101] = 0x40;
        rom[0x102] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        // In native mode a wide immediate also consumes the apparent RTI.
        assert!(preflight(&rom).is_err());
        rom[0x103] = 0x40;
        fix_lorom_checksum(&mut rom).unwrap();
        let notes = preflight(&rom).unwrap();
        assert_eq!(notes.len(), 3);
    }

    fn rom_with_nmi(bytes: &[u8]) -> Vec<u8> {
        let mut rom = base_rom();
        rom[0x100..0x100 + bytes.len()].copy_from_slice(bytes);
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        rom
    }

    #[test]
    fn preflight_rejects_an_nmi_store_reached_by_a_branch() {
        // BRA over the early RTI. BEQ's other path is that store. A straight
        // scan stops at the first RTI and misses it.
        let plants: &[&[u8]] = &[
            &[0x80, 0x01, 0x40, 0x8D, 0x1B, 0x21, 0x40],
            &[0xF0, 0x01, 0x40, 0x8D, 0x1B, 0x21, 0x40],
        ];
        for plant in plants {
            let err = preflight(&rom_with_nmi(plant)).unwrap_err();
            assert!(err.contains("$211B"), "{err}");
            assert!(err.contains("$00:8103"), "{err}");
        }
    }

    #[test]
    fn preflight_accepts_an_nmi_store_an_unconditional_branch_skips() {
        // BRA over STA $211B to RTI. That store is not fetched.
        let rom = rom_with_nmi(&[0x80, 0x03, 0x8D, 0x1B, 0x21, 0x40]);
        let notes = preflight(&rom).unwrap();
        assert_eq!(notes.len(), 3);
    }

    #[test]
    fn preflight_rejects_an_nmi_that_calls() {
        let rom = rom_with_nmi(&[0x20, 0x00, 0x80, 0x40]);
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("not followed"), "{err}");
        assert!(err.contains("$00:8100"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_nmi_return_at_the_last_byte() {
        // RTS is one byte. The old walk read the next file byte before it
        // classified the opcode, and that byte is not in the image.
        let mut rom = base_rom();
        rom[0x7FFF] = 0x60;
        rom[0x7FEA] = 0xFF;
        rom[0x7FEB] = 0xFF;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("not followed"), "{err}");
        assert!(err.contains("$00:FFFF"), "{err}");
    }

    #[test]
    fn preflight_at_last_byte_requires_an_nmi_terminator() {
        let mut rom = base_rom();
        rom[0x7FFF] = 0xEA;
        rom[0x7FEA] = 0xFF;
        rom[0x7FEB] = 0xFF;
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).unwrap_err().contains("falls through"));
        rom[0x7FFF] = 0x40;
        fix_lorom_checksum(&mut rom).unwrap();
        let notes = preflight(&rom).unwrap();
        assert_eq!(notes.len(), 3);
    }

    #[test]
    fn preflight_rejects_an_nmi_store_to_the_multiplier() {
        let mut rom = base_rom();
        rom[0x100] = 0x8D;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
        assert!(err.contains("$00:FFEA"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_nmi_stz_absolute_of_the_multiplier() {
        let mut rom = base_rom();
        rom[0x100] = 0x9C;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
    }

    #[test]
    fn preflight_checks_both_store_bytes_and_register_mirrors() {
        for plant in [
            &[0x8D, 0x1A, 0x21, 0x40][..],             // interrupted accumulator may be wide
            &[0xE2, 0x20, 0x28, 0x8D, 0x1A, 0x21, 0x40], // PLP can widen it again
            &[0xC2, 0x20, 0x8D, 0x1A, 0x21, 0x40][..], // 16-bit STA
            &[0xC2, 0x10, 0x86, 0x1A, 0x40],           // 16-bit STX, D=$2100
            &[0x8F, 0x1B, 0x21, 0xBF, 0x40],           // high I/O mirror
            &[0x8F, 0x1B, 0x21, 0x3F, 0x40],           // low I/O mirror
        ] {
            let err = preflight(&rom_with_nmi(plant)).unwrap_err();
            assert!(err.contains("$211B") && err.contains("$00:81"), "{err}");
        }
        for safe in [
            &[0xE2, 0x20, 0xC2, 0x10, 0x8D, 0x1A, 0x21, 0x40][..], // STA narrow
            &[0xE2, 0x10, 0xC2, 0x20, 0x86, 0x1A, 0x40], // STX narrow
            &[0x8F, 0x1B, 0x21, 0xC0, 0x40],           // outside I/O mirrors
        ] {
            preflight(&rom_with_nmi(safe)).unwrap();
        }
    }

    #[test]
    fn preflight_rejects_an_nmi_inc_absolute_of_the_multiplier() {
        let mut rom = base_rom();
        // INC absolute of $211B, then RTI. A non-latch target still passes.
        rom[0x100] = 0xEE;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
        rom[0x101] = 0x00;
        rom[0x102] = 0x02;
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).is_ok());
    }

    #[test]
    fn preflight_rejects_an_nmi_dec_direct_page_of_the_multiplier() {
        let mut rom = base_rom();
        // DEC direct page $1B. With D=$2100 that is $211B.
        rom[0x100] = 0xC6;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("direct page $1B"), "{err}");
        assert!(err.contains("$211B"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_nmi_long_indexed_store_into_bank_zero() {
        let mut rom = base_rom();
        rom[0x100] = 0x9F;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x00;
        rom[0x104] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
        rom[0x103] = 0x7E;
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).is_ok());
    }

    #[test]
    fn preflight_accepts_fastrom_when_memsel_and_a_high_bank_call_are_present() {
        // JML ($5C) and JSL ($22) both count, before the RTI opcode.
        // #$01 and #$81 both set MEMSEL bit 0.
        for op in [0x5Cu8, 0x22] {
            for imm in [0x01u8, 0x81] {
                let mut rom = base_rom();
                rom[LOROM_HEADER + 0x15] = 0x30;
                rom[4] = 0xA9;
                rom[5] = imm;
                rom[6] = 0x8D;
                rom[7] = 0x0D;
                rom[8] = 0x42;
                rom[9] = op;
                rom[10] = 0x00;
                rom[11] = 0x80;
                rom[12] = 0x80;
                rom[13] = 0x40;
                rom[0x7FEA] = 0x0D;
                rom[0x7FEB] = 0x80;
                fix_lorom_checksum(&mut rom).unwrap();
                let notes = preflight(&rom).unwrap();
                assert_eq!(notes.len(), 3);
            }
        }
    }

    #[test]
    fn fastrom_requires_a_rom_window_and_memsel_at_transfer() {
        for op in [0x22, 0x5c] {
            for (bank, hi, lo) in [(0x80, 0x01, 0xff), (0xbf, 0x42, 0x0d), (0xf0, 0x00, 0x00)] {
                let rom = rom_with_fastrom_plant(&[0xa9, 1, 0x8d, 0x0d, 0x42, op, lo, hi, bank, 0x40]);
                let err = preflight(&rom).unwrap_err();
                assert!(err.contains(&format!("${bank:02X}:${hi:02X}{lo:02X}")), "{err}");
            }
        }
        let late = rom_with_fastrom_plant(&[0x22, 0, 0x80, 0x80, 0xa9, 1, 0x8d, 0x0d, 0x42, 0x40]);
        assert!(preflight(&late).unwrap_err().contains("precedes MEMSEL"));
        let mirrored = rom_with_fastrom_plant(&[0xa9, 1, 0x8d, 0x0d, 0x42, 0xa9, 0, 0x8f, 0x0d, 0x42, 0xbf, 0x5c, 0, 0x80, 0x80, 0x40]);
        assert!(preflight(&mirrored).unwrap_err().contains("no STA"));
    }

    #[test]
    fn fastrom_reset_tracks_the_data_bank_and_second_store_byte() {
        let cart = |setup: &[u8], later: &[u8]| {
            let code = [setup, &[0xa9, 1, 0x8d, 0x0d, 0x42], later, &[0x5c, 0, 0x80, 0x80, 0x40]].concat();
            rom_with_fastrom_plant(&code)
        };
        for bank in [0x40, 0x7e, 0x7f, 0xc0] {
            for setup in [vec![0xa9, bank, 0x48, 0xab], vec![0x54, bank, 0], vec![0x44, bank, 0]] {
                let msg = preflight(&cart(&setup, &[])).unwrap_err();
                assert!(msg.contains(&format!("DBR ${bank:02X}")) && msg.contains("absolute store at"), "{msg}");
            }
        }
        assert!(preflight(&cart(&[0xab], &[])).unwrap_err().contains("unknown DBR"));
        for setup in [&[0xab, 0x4b, 0xab][..], &[0xa9, 0xbf, 0x48, 0xab], &[0x8b, 0xab]] {
            preflight(&cart(setup, &[])).unwrap();
        }
        // A write to WRAM after a proven enable leaves the register alone.
        preflight(&cart(&[], &[0xa9, 0x7e, 0x48, 0xab, 0x9c, 0x0d, 0x42])).unwrap();
        for store in [&[0xc2, 0x20, 0x9c, 0x0c, 0x42][..], &[0xc2, 0x10, 0x8e, 0x0c, 0x42],
                      &[0xc2, 0x20, 0x8f, 0x0c, 0x42, 0x80]] {
            assert!(preflight(&cart(&[], store)).is_err());
        }
        preflight(&cart(&[], &[0x9c, 0x0c, 0x42])).unwrap();
    }

    #[test]
    fn fastrom_rejects_header_aliases_but_accepts_code_at_same_address_in_next_bank() {
        let make = |bank| rom_with_fastrom_plant(&[0xa9, 1, 0x8d, 0x0d, 0x42, 0x5c, 0xfc, 0xff, bank, 0x40]);
        for bank in [0x80, 0x81, 0xff] {
            let err = preflight(&make(bank)).unwrap_err();
            assert!(err.contains("reserved header/vector data at file 0x7FFC"), "{err}");
        }
        let mut two_banks = make(0x81);
        two_banks.resize(65536, 0xea);
        two_banks[LOROM_HEADER + 0x17] = 6;
        fix_lorom_checksum(&mut two_banks).unwrap();
        preflight(&two_banks).unwrap();

        let mut oversized = make(0x80);
        oversized[LOROM_HEADER + 0x17] = 30;
        fix_lorom_checksum(&mut oversized).unwrap();
        assert!(inspect(&oversized).unwrap_err().contains("1099511627776 bytes"));
    }

    #[test]
    fn preflight_rejects_fastrom_bytes_that_are_not_on_the_reset_path() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        // Past the 96-byte reset window. A whole-image search would accept these.
        rom[0x1000] = 0x8D;
        rom[0x1001] = 0x0D;
        rom[0x1002] = 0x42;
        rom[0x1004] = 0x5C;
        rom[0x1005] = 0x00;
        rom[0x1006] = 0x80;
        rom[0x1007] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("reset path"), "{err}");
        assert!(err.contains("$8000"), "{err}");
        assert!(err.contains("8D 0D 42"), "{err}");
    }

    #[test]
    fn preflight_rejects_fastrom_that_stores_memsel_but_never_leaves_the_low_banks() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        rom[4] = 0xA9;
        rom[5] = 0x01;
        rom[6] = 0x8D;
        rom[7] = 0x0D;
        rom[8] = 0x42;
        rom[9] = 0x5C;
        rom[10] = 0x00;
        rom[11] = 0x80;
        rom[12] = 0x7F;
        rom[13] = 0x40;
        rom[0x7FEA] = 0x0D;
        rom[0x7FEB] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("no JML or JSL"), "{err}");
        assert!(!err.contains("no STA"), "{err}");
    }

    #[test]
    fn preflight_rejects_fastrom_bytes_after_an_rti_opcode() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        // The base image RTI is at file offset 4. These bytes are inside the
        // 96-byte window and after that opcode.
        rom[5] = 0x8D;
        rom[6] = 0x0D;
        rom[7] = 0x42;
        rom[8] = 0x5C;
        rom[9] = 0x00;
        rom[10] = 0x80;
        rom[11] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("reset path"), "{err}");
        assert!(err.contains("no STA $420D"), "{err}");
        assert!(err.contains("no JML or JSL"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_operand_that_looks_like_sta_420d() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        // LDA #$8D, ORA $0042, JML $80:8000, RTI. Bytes 8D 0D 42 are the
        // immediate and the next opcode, not STA $420D.
        rom[4] = 0xA9;
        rom[5] = 0x8D;
        rom[6] = 0x0D;
        rom[7] = 0x42;
        rom[8] = 0x00;
        rom[9] = 0x5C;
        rom[10] = 0x00;
        rom[11] = 0x80;
        rom[12] = 0x80;
        rom[13] = 0x40;
        rom[0x7FEA] = 0x0D;
        rom[0x7FEB] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("no STA $420D"), "{err}");
        assert!(!err.contains("no JML"), "{err}");
    }

    #[test]
    fn preflight_rejects_an_operand_that_looks_like_a_high_bank_call() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        // LDA #$01, STA $420D, JMP $805C, LDA #$80, RTI. Bytes 5C 80 A9 80
        // are a JMP operand and the next immediate, not JML.
        rom[4] = 0xA9;
        rom[5] = 0x01;
        rom[6] = 0x8D;
        rom[7] = 0x0D;
        rom[8] = 0x42;
        rom[9] = 0x4C;
        rom[10] = 0x5C;
        rom[11] = 0x80;
        rom[12] = 0xA9;
        rom[13] = 0x80;
        rom[14] = 0x40;
        rom[0x7FEA] = 0x0E;
        rom[0x7FEB] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("no JML or JSL"), "{err}");
        assert!(!err.contains("no STA"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_memsel_store_whose_immediate_leaves_bit_0_clear() {
        // #$00 stores zero. #$02 sets bit 1, which is not MEMSEL here.
        // REP #$20 / LDA #$0100 stores a zero low byte. A NOP between the
        // load and the store drops the load.
        let plants: &[&[u8]] = &[
            &[0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40],
            &[0xA9, 0x02, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40],
            &[
                0xC2, 0x20, 0xA9, 0x00, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
            &[0xA9, 0x01, 0xEA, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40],
        ];
        for plant in plants {
            let mut rom = base_rom();
            rom[LOROM_HEADER + 0x15] = 0x30;
            rom[4..4 + plant.len()].copy_from_slice(plant);
            rom[0x7FEA] = (3 + plant.len()) as u8;
            rom[0x7FEB] = 0x80;
            fix_lorom_checksum(&mut rom).unwrap();
            let err = preflight(&rom).unwrap_err();
            assert!(err.contains("bit 0"), "{err}");
            assert!(!err.contains("no JML"), "{err}");
        }
    }

    #[test]
    fn preflight_accepts_a_16_bit_lda_whose_low_byte_sets_bit_0() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        // REP #$20, LDA #$0001, STA $420D, JML $80:8000, RTI.
        let plant = [
            0xC2, 0x20, 0xA9, 0x01, 0x00, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40,
        ];
        rom[4..4 + plant.len()].copy_from_slice(&plant);
        rom[0x7FEA] = (3 + plant.len()) as u8;
        rom[0x7FEB] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        let notes = preflight(&rom).unwrap();
        assert_eq!(notes.len(), 3);
    }

    fn rom_with_fastrom_plant(bytes: &[u8]) -> Vec<u8> {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x15] = 0x30;
        rom[4..4 + bytes.len()].copy_from_slice(bytes);
        // The plant ends in RTI. Point NMI at that opcode.
        rom[0x7FEA] = (3 + bytes.len()) as u8;
        rom[0x7FEB] = 0x80;
        fix_lorom_checksum(&mut rom).unwrap();
        rom
    }

    #[test]
    fn preflight_rejects_a_later_write_that_clears_memsel() {
        // The last straight-line write before JML is the one that counts.
        let plants: &[&[u8]] = &[
            // LDA #$01 / STA, then LDA #$00 / STA.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80,
                0x40,
            ],
            // STZ $420D.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x9C, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
            // INC $420D. The value is no longer the immediate.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0xEE, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
            // STA long to bank 0. A long store is not the claim, and it overwrites.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x8F, 0x0D, 0x42, 0x00, 0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
            // JSL returns, so the later STA of zero runs.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x22, 0x00, 0x80, 0x80, 0xA9, 0x00, 0x8D, 0x0D, 0x42,
                0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
        ];
        for plant in plants {
            let err = preflight(&rom_with_fastrom_plant(plant)).unwrap_err();
            assert!(err.contains("bit 0"), "{err}");
            assert!(!err.contains("no JML"), "{err}");
        }
    }

    #[test]
    fn preflight_keeps_the_last_good_store_and_ignores_bytes_after_jml() {
        let plants: &[&[u8]] = &[
            // A zero store, then LDA #$01 / STA, then JML.
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80,
                0x40,
            ],
            // STA of zero after JML is not fetched.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80, 0x80, 0xA9, 0x00, 0x8D, 0x0D, 0x42,
                0x40,
            ],
            // JSL to a low bank returns. The later JML is the one that leaves.
            &[
                0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x22, 0x00, 0x80, 0x7F, 0x5C, 0x00, 0x80, 0x80, 0x40,
            ],
        ];
        for plant in plants {
            let notes = preflight(&rom_with_fastrom_plant(plant)).unwrap();
            assert_eq!(notes.len(), 3);
        }
    }

    #[test]
    fn preflight_rejects_a_fastrom_proof_that_is_not_fetched() {
        // LDA #$00 / STA, then a transfer. The later LDA #$01 / STA / JML is
        // still inside the window and is not fetched. JMP, BRA, and JML indirect.
        let plants: &[&[u8]] = &[
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x4C, 0x00, 0x80, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C,
                0x00, 0x80, 0x80, 0x40,
            ],
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x80, 0x00, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00,
                0x80, 0x80, 0x40,
            ],
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0xDC, 0x00, 0x20, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C,
                0x00, 0x80, 0x80, 0x40,
            ],
        ];
        for plant in plants {
            let err = preflight(&rom_with_fastrom_plant(plant)).unwrap_err();
            assert!(err.contains("bit 0"), "{err}");
            assert!(err.contains("no JML"), "{err}");
        }
    }

    #[test]
    fn preflight_rejects_a_fastrom_proof_after_a_branch_or_brk() {
        // The flags are not tracked, so a conditional branch ends the path.
        // BRK, COP, and STP do not fall through either.
        let plants: &[&[u8]] = &[
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0xF0, 0x00, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00,
                0x80, 0x80, 0x40,
            ],
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x00, 0x00, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00,
                0x80, 0x80, 0x40,
            ],
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0x02, 0x00, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00,
                0x80, 0x80, 0x40,
            ],
            &[
                0xA9, 0x00, 0x8D, 0x0D, 0x42, 0xDB, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x00, 0x80,
                0x80, 0x40,
            ],
        ];
        for plant in plants {
            let err = preflight(&rom_with_fastrom_plant(plant)).unwrap_err();
            assert!(err.contains("bit 0"), "{err}");
            assert!(err.contains("no JML"), "{err}");
        }
    }

    #[test]
    fn preflight_rejects_rom_only_chipset_with_a_ram_size() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x18] = 1;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("chipset $00"), "{err}");
        assert!(err.contains("$00:FFD8"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_ram_size_past_seven() {
        let mut rom = base_rom();
        rom[LOROM_HEADER + 0x18] = 8;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("outside 0..=7"), "{err}");
    }

    #[test]
    fn preflight_rejects_a_long_nmi_store_into_bank_zero() {
        let mut rom = base_rom();
        rom[0x100] = 0x8F;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x00;
        rom[0x104] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$211B"), "{err}");
    }

    #[test]
    fn preflight_distinguishes_long_io_mirrors_from_non_io_banks() {
        let mut rom = base_rom();
        rom[0x100] = 0x8F;
        rom[0x101] = 0x1B;
        rom[0x102] = 0x21;
        rom[0x103] = 0x01;
        rom[0x104] = 0x40;
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x81;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("$01:211B"), "{err}");
        rom[0x103] = 0x41;
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).is_ok());
    }

    #[test]
    fn long_nmi_scans_late_stores_and_rejects_linear_escape() {
        let mut rom = base_rom();
        rom[4..4 + NMI_WINDOW].fill(0xea);
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).unwrap_err().contains("falls through"));
        rom[150..154].copy_from_slice(&[0x8d, 0x1b, 0x21, 0x40]);
        fix_lorom_checksum(&mut rom).unwrap();
        assert!(preflight(&rom).unwrap_err().contains("211B"));
        rom[151] = 0x18;
        fix_lorom_checksum(&mut rom).unwrap();
        preflight(&rom).unwrap();
    }

    #[test]
    fn preflight_rejects_an_nmi_vector_outside_the_rom_window() {
        let mut rom = base_rom();
        rom[0x7FEA] = 0x00;
        rom[0x7FEB] = 0x00;
        fix_lorom_checksum(&mut rom).unwrap();
        let err = preflight(&rom).unwrap_err();
        assert!(err.contains("outside the ROM window"), "{err}");
    }

    #[test]
    fn hirom_4m_and_exhirom_6m_headers_checksums_and_preflight_pass_and_reject_tampering() {
        // 4 MiB FastROM HiROM ($31) with 32 KiB battery SRAM ($02 / $05).
        let mut hi = vec![0u8; 4 * 1024 * 1024];
        // Boot at $00:8000 (file 0x8000): SEI CLC XCE CLD LDA #1 STA $420D JML $C0:8010; STP at 0x8010; RTI at 0x8020.
        hi[0x8000..0x800D].copy_from_slice(&[
            0x78, 0x18, 0xFB, 0xD8, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x10, 0x80, 0xC0,
        ]);
        hi[0x8010] = 0xDB;
        hi[0x8020] = 0x40;
        // Put sentinel bytes in low half ($C0:0000) and top bank ($FF:FFFE).
        hi[0x0000] = 0x5A;
        hi[0x3F_FFFE] = 0xA5;
        let hdr = HIROM_HEADER;
        hi[hdr..hdr + 21].copy_from_slice(b"HIROM 4M TEST        ");
        hi[hdr + 0x15] = 0x31; // FastROM HiROM
        hi[hdr + 0x16] = 0x02; // ROM + RAM + battery
        hi[hdr + 0x17] = 12; // 4 MiB
        hi[hdr + 0x18] = 5; // 32 KiB SRAM
        hi[hdr + 0x19] = 0x01; // NTSC
        hi[hdr + 0x2A..hdr + 0x2C].copy_from_slice(&0x8020u16.to_le_bytes());
        hi[hdr + 0x3C..hdr + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        fix_checksum(&mut hi, RomMap::Hi).unwrap();

        let rep = inspect(&hi).unwrap();
        assert_eq!(rep.map, RomMap::Hi);
        assert_eq!(rep.map_mode, 0x31);
        assert!(rep.fastrom);
        assert_eq!(rep.bytes, 4 * 1024 * 1024);
        assert_eq!(rep.ram_size_byte, 5);
        preflight(&hi).unwrap();

        // 6 MiB FastROM ExHiROM ($35, D24 ceiling) with 32 KiB battery SRAM ($02 / $05).
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0x00, 0x8000), Some(0x40_8000));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0x40, 0x0000), Some(0x40_0000));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0x60, 0x0000), Some(0x40_0000));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0x80, 0x8000), Some(0x00_8000));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0xC0, 0x0000), Some(0x00_0000));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0xFF, 0xFFFF), Some(0x3F_FFFF));
        assert_eq!(RomMap::ExHi.file_of(EXHIROM_BYTES, 0x5F, 0xFFFF), Some(0x5F_FFFF));
        BoardProfile::HiRom4M.verify(&hi).unwrap();
        // Corrupting a byte outside bank 0 breaks checksum.
        hi[0x3F_FFFE] ^= 1;
        assert!(inspect(&hi).is_err());

        let mut ex = vec![0u8; EXHIROM_BYTES];
        // Boot at $00:8000 (file 0x408000): SEI CLC XCE CLD LDA #1 STA $420D JML $80:8010;
        // STP at $80:8010 (file 0x008010); RTI at $00:8020 (file 0x408020).
        ex[0x40_8000..0x40_800D].copy_from_slice(&[
            0x78, 0x18, 0xFB, 0xD8, 0xA9, 0x01, 0x8D, 0x0D, 0x42, 0x5C, 0x10, 0x80, 0x80,
        ]);
        ex[0x00_8010] = 0xDB;
        ex[0x40_8020] = 0x40;
        ex[0x00_0000] = 0x12; // Lower 4 MiB ($C0:0000)
        ex[0x5F_FFFE] = 0x34; // Upper 2 MiB ($5F:FFFE)
        let eh = EXHIROM_HEADER;
        ex[eh..eh + 21].copy_from_slice(b"EXHIROM 6M TEST      ");
        ex[eh + 0x15] = 0x35; // FastROM ExHiROM
        ex[eh + 0x16] = 0x02; // ROM + RAM + battery
        ex[eh + 0x17] = 13; // 8 MiB ceiling declared for 6 MiB ExHiROM
        ex[eh + 0x18] = 5; // 32 KiB SRAM
        ex[eh + 0x19] = 0x01; // NTSC
        ex[eh + 0x2A..eh + 0x2C].copy_from_slice(&0x8020u16.to_le_bytes());
        ex[eh + 0x3C..eh + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        fix_checksum(&mut ex, RomMap::ExHi).unwrap();

        let erep = inspect(&ex).unwrap();
        assert_eq!(erep.map, RomMap::ExHi);
        assert_eq!(erep.map_mode, 0x35);
        assert!(erep.fastrom);
        assert_eq!(erep.bytes, EXHIROM_BYTES);
        preflight(&ex).unwrap();
        BoardProfile::ExHiRom6M.verify(&ex).unwrap();

        // Corrupting either lower 4 MiB or upper 2 MiB breaks the weighted ExHiROM checksum.
        ex[0x00_0000] ^= 1;
        assert!(inspect(&ex).is_err());
        ex[0x00_0000] ^= 1;
        ex[0x5F_FFFE] ^= 1;
        assert!(inspect(&ex).is_err());
    }
}

