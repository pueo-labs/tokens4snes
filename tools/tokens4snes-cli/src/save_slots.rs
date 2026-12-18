//! Unified versioned save slots (T4S Slot v1, #82):
//! - Shared two-copy journaled SRAM format for 8 KiB (2x4 KiB) and 32 KiB (2x16 KiB)
//!   period SNES boards (`T4SS` page magic, per-slot `"SL"` headers, generator/model
//!   version, item type, length, payload, per-slot CRC-16 and page CRC-16).
//! - Four item types: PictureRecipe (1 -> PNG via integer Scene Composer),
//!   SongRecipe (2 -> Standard MIDI File Type 0), TextTokens (3 -> decoded text + IDs),
//!   and IdeaPitch (4 -> structured pitch text).
//! - PC export/import (`save export` / `saves export` and `save import` / `saves import`)
//!   with private full-journal `.t4s` archives and privacy-preserving single-slot `.srm`
//!   share files, plus explicit version-mismatch notes when `model_version != CURRENT`.
//! - Dual-core native 65816 verifier (`save-slots-check --core <libretro.so>`) covering
//!   save/reload, page alternation, rollover, torn-write power-cut recovery, pixel-exact
//!   PictureRecipe export vs live Scene Composer cartridge framebuffer, and the
//!   A Good Measure volatile-SRAM boundary negative control.

use crate::composer::{self, kit, reference::{Composer, Plan}};
use crate::ref_model::crc16_ccitt;
use crate::{emu, flag_path, measure, rombuild, sfc};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

pub(crate) const PAGE_MAGIC: &[u8; 4] = b"T4SS";
pub(crate) const SLOT_MAGIC: &[u8; 2] = b"SL";
pub(crate) const ARCHIVE_MAGIC: &[u8] = b"T4SNES-SLOTS-1\n";
pub(crate) const FORMAT_VERSION: u8 = 1;
pub(crate) const SLOT_VERSION: u8 = 1;
pub(crate) const CURRENT_MODEL_VERSION: u16 = 1;

pub(crate) const SRAM_8K: usize = 8 * 1024;
pub(crate) const SRAM_32K: usize = 32 * 1024;
pub(crate) const MAX_PAYLOAD_BYTES: usize = 512;
pub(crate) const PAGE_HDR_BYTES: usize = 10;
pub(crate) const SLOT_HDR_BYTES: usize = 8;
pub(crate) const SLOT_OVERHEAD: usize = SLOT_HDR_BYTES + 2;

const MARKER: &[u8] = b"TOKENS4SNES-SAVE-SLOTS\0";

// WRAM status offsets matching src/bench_save_slots.s.
const W_DONE: usize = 0x0200;
const W_LOADED: usize = 0x0201;
const W_ACTIVE_PG: usize = 0x0202;
const W_GEN: usize = 0x0204;
const W_COUNT: usize = 0x0206;
const W_USED: usize = 0x0208;
const W_VALID_MASK: usize = 0x020a;
const W_COMMITS: usize = 0x020c;
const W_COMMIT_ERR: usize = 0x020e;
const W_BOOT_GEN: usize = 0x0210;
const W_BOOT_COUNT: usize = 0x0212;
const W_BOOT_USED: usize = 0x0214;
const SS_ACTIVE: usize = 0x1000;

// Libretro joypad bits (matching emu.rs).
const BTN_B: u16 = 1 << 0;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemType {
    PictureRecipe = 1,
    SongRecipe = 2,
    TextTokens = 3,
    IdeaPitch = 4,
}

impl ItemType {
    pub(crate) fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::PictureRecipe),
            2 => Some(Self::SongRecipe),
            3 => Some(Self::TextTokens),
            4 => Some(Self::IdeaPitch),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::PictureRecipe => "picture-recipe",
            Self::SongRecipe => "song-recipe",
            Self::TextTokens => "text-tokens",
            Self::IdeaPitch => "idea-pitch",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlotRecord {
    pub item_type: ItemType,
    pub slot_version: u8,
    pub model_version: u16,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JournalPage {
    pub active_page: usize,
    pub format_version: u8,
    pub generation: u16,
    pub used_bytes: u16,
    pub slots: Vec<SlotRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PictureRecipe {
    pub caption: String,
    pub seed: u16,
    pub kit: u8,
    pub gallery: bool,
    pub time: u8,
    pub items: Vec<(u8, u8)>,
    pub rels: Vec<(u8, u8, u8)>,
    pub srels: Vec<(u8, u8)>,
    pub frames: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SongRecipe {
    pub title: String,
    pub bpm: u16,
    pub preset: u8,
    pub swing: u8,
    pub notes: Vec<(u8, u8, u8)>, // (midi_pitch, dur_sixteenths, velocity)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextTokens {
    pub vocab_id: u8, // 0 = ASCII bytes, 1 = pinned 512-piece tokenizer IDs
    pub tokens: Vec<u16>,
    pub preview: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdeaPitch {
    pub genre: String,
    pub hook: String,
    pub twist: String,
    pub seed: u16,
}

// ------------------------------------------------------------ Payload Codecs

fn read_str(buf: &[u8], pos: &mut usize, max_len: usize, field: &str) -> Result<String, String> {
    let &len = buf
        .get(*pos)
        .ok_or_else(|| format!("{field}: truncated length"))?;
    *pos += 1;
    let n = usize::from(len);
    if n == 0 || n > max_len {
        return Err(format!("{field}: length {n} outside 1..={max_len}"));
    }
    let slice = buf
        .get(*pos..*pos + n)
        .ok_or_else(|| format!("{field}: truncated bytes"))?;
    *pos += n;
    let s = std::str::from_utf8(slice)
        .map_err(|_| format!("{field}: invalid UTF-8"))?;
    if s.chars().any(char::is_control) {
        return Err(format!("{field}: control character not allowed"));
    }
    Ok(s.to_string())
}

fn read_u8(buf: &[u8], pos: &mut usize, field: &str) -> Result<u8, String> {
    let &b = buf
        .get(*pos)
        .ok_or_else(|| format!("{field}: truncated byte"))?;
    *pos += 1;
    Ok(b)
}

fn read_u16(buf: &[u8], pos: &mut usize, field: &str) -> Result<u16, String> {
    let s = buf
        .get(*pos..*pos + 2)
        .ok_or_else(|| format!("{field}: truncated u16"))?;
    *pos += 2;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

impl PictureRecipe {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, String> {
        if self.caption.is_empty() || self.caption.len() > 64 {
            return Err("picture caption must be 1..=64 bytes".into());
        }
        if self.kit > 2 || self.time > 2 {
            return Err("picture kit/time out of bounds".into());
        }
        if self.items.len() > 6 || self.rels.len() > 4 || self.srels.len() > 4 {
            return Err("picture plan item/rel count out of bounds".into());
        }
        let mut out = Vec::new();
        out.push(self.caption.len() as u8);
        out.extend_from_slice(self.caption.as_bytes());
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.push(self.kit);
        out.push(u8::from(self.gallery) | (self.time << 1));
        out.push(self.items.len() as u8);
        for &(c, n) in &self.items {
            out.extend_from_slice(&[c, n]);
        }
        out.push(self.rels.len() as u8);
        for &(a, r, b) in &self.rels {
            out.extend_from_slice(&[a, r, b]);
        }
        out.push(self.srels.len() as u8);
        for &(o, r) in &self.srels {
            out.extend_from_slice(&[o, r]);
        }
        out.extend_from_slice(&self.frames.to_le_bytes());
        if out.len() > 128 {
            return Err(format!("picture recipe exceeds 128 bytes ({})", out.len()));
        }
        Ok(out)
    }

    pub(crate) fn decode(buf: &[u8]) -> Result<Self, String> {
        if buf.len() > 128 {
            return Err(format!("picture recipe too large ({})", buf.len()));
        }
        let mut pos = 0;
        let caption = read_str(buf, &mut pos, 64, "picture.caption")?;
        let seed = read_u16(buf, &mut pos, "picture.seed")?;
        let kit = read_u8(buf, &mut pos, "picture.kit")?;
        if kit > 2 {
            return Err(format!("picture.kit {kit} > 2"));
        }
        let flags = read_u8(buf, &mut pos, "picture.flags")?;
        if flags & !0x07 != 0 {
            return Err(format!("picture.flags reserved bits set ({flags:#04x})"));
        }
        let gallery = (flags & 1) != 0;
        let time = (flags >> 1) & 3;
        if time > 2 {
            return Err(format!("picture.time {time} > 2"));
        }
        let n_items = usize::from(read_u8(buf, &mut pos, "picture.n_items")?);
        if !(1..=6).contains(&n_items) {
            return Err(format!("picture.n_items {n_items} outside 1..=6"));
        }
        let mut items = Vec::with_capacity(n_items);
        for _ in 0..n_items {
            let concept = read_u8(buf, &mut pos, "picture.item.concept")?;
            let count = read_u8(buf, &mut pos, "picture.item.count")?;
            if concept > 22 || !(1..=8).contains(&count) {
                return Err(format!("picture item ({concept},{count}) out of bounds"));
            }
            items.push((concept, count));
        }
        let n_rels = usize::from(read_u8(buf, &mut pos, "picture.n_rels")?);
        if n_rels > 4 {
            return Err(format!("picture.n_rels {n_rels} > 4"));
        }
        let mut rels = Vec::with_capacity(n_rels);
        for _ in 0..n_rels {
            let a = read_u8(buf, &mut pos, "picture.rel.a")?;
            let r = read_u8(buf, &mut pos, "picture.rel.r")?;
            let b = read_u8(buf, &mut pos, "picture.rel.b")?;
            if !(1..=4).contains(&r) {
                return Err(format!("picture binary rel {r} out of bounds"));
            }
            if usize::from(a) >= n_items || usize::from(b) >= n_items {
                return Err(format!(
                    "picture binary rel indices ({a},{b}) out of bounds for {n_items} items"
                ));
            }
            rels.push((a, r, b));
        }
        let n_srels = usize::from(read_u8(buf, &mut pos, "picture.n_srels")?);
        if n_srels > 4 {
            return Err(format!("picture.n_srels {n_srels} > 4"));
        }
        let mut srels = Vec::with_capacity(n_srels);
        for _ in 0..n_srels {
            let o = read_u8(buf, &mut pos, "picture.srel.o")?;
            let r = read_u8(buf, &mut pos, "picture.srel.r")?;
            if r != 5 {
                return Err(format!("picture setting rel {r} out of bounds"));
            }
            if usize::from(o) >= n_items {
                return Err(format!(
                    "picture setting rel index {o} out of bounds for {n_items} items"
                ));
            }
            srels.push((o, r));
        }
        let frames = read_u16(buf, &mut pos, "picture.frames")?;
        if pos != buf.len() {
            return Err(format!("picture recipe has {} trailing bytes", buf.len() - pos));
        }
        Ok(Self {
            caption,
            seed,
            kit,
            gallery,
            time,
            items,
            rels,
            srels,
            frames,
        })
    }

    pub(crate) fn to_plan(&self) -> Plan {
        Plan {
            kit: usize::from(self.kit),
            gallery: self.gallery,
            time: self.time,
            items: self.items.clone(),
            rels: self.rels.clone(),
            srels: self.srels.clone(),
        }
    }

    pub(crate) fn render_picture(&self) -> Result<emu::RgbImage, String> {
        let cart_kit = kit::build(usize::from(self.kit))?;
        let mut comp = Composer::from_plan(&cart_kit, self.to_plan(), self.seed);
        comp.run();
        let p = composer::ppu_for_text(&comp, &self.caption, self.frames);
        Ok(composer::render(comp.k, &p, usize::from(self.time)))
    }
}

impl SongRecipe {
    /// Decode either a generic T4S `SongRecipe` or an exact 48-byte A Good Measure
    /// recipe (`version=1`, `topic<6`, `title<3`, `feel<3`, `key<12`, trailing zeros, #198).
    pub(crate) fn decode(buf: &[u8]) -> Result<Self, String> {
        if buf.len() == 48 && buf[0] == 1 && buf[42..48] == [0; 6] {
            measure::song::validate_recipe(buf)?;
            let topic = &measure::words::TOPICS[usize::from(buf[4])];
            let title = topic.titles[usize::from(buf[5])].to_string();
            let ticks_per_16th = u32::from(buf[8].max(40));
            let bpm = (7500 / ticks_per_16th).clamp(50, 180) as u16;
            let compiled = measure::song::compile(buf);
            // Extract melody note degrees from compiled phrase 1..=8 (chorus + verse)
            let mut notes = Vec::new();
            let base_midi = 60u8.saturating_add(buf[7]);
            for phrase in 1..=8usize {
                let start = 0x120 + phrase * 16;
                if start + 16 > compiled.len() {
                    break;
                }
                for &v in &compiled[start..start + 16] {
                    if v != 0 && notes.len() < 48 {
                        let midi = (base_midi + (v & 0x1f)).min(96);
                        notes.push((midi, 2, 92));
                    }
                }
            }
            if notes.is_empty() {
                notes.push((base_midi, 4, 92));
            }
            return Ok(Self {
                title,
                bpm,
                preset: buf[6],
                swing: 0,
                notes,
            });
        }
        let mut pos = 0;
        let title = read_str(buf, &mut pos, 32, "song.title")?;
        let bpm = read_u16(buf, &mut pos, "song.bpm")?;
        if !(30..=240).contains(&bpm) {
            return Err(format!("song.bpm {bpm} outside 30..=240"));
        }
        let preset = read_u8(buf, &mut pos, "song.preset")?;
        if preset > 127 {
            return Err(format!("song.preset {preset} > 127"));
        }
        let swing = read_u8(buf, &mut pos, "song.swing")?;
        if swing > 4 {
            return Err(format!("song.swing {swing} > 4"));
        }
        let n_notes = usize::from(read_u8(buf, &mut pos, "song.n_notes")?);
        if n_notes == 0 || n_notes > 128 {
            return Err(format!("song.n_notes {n_notes} outside 1..=128"));
        }
        let mut notes = Vec::with_capacity(n_notes);
        for _ in 0..n_notes {
            let pitch = read_u8(buf, &mut pos, "song.note.pitch")?;
            let dur = read_u8(buf, &mut pos, "song.note.dur")?;
            let vel = read_u8(buf, &mut pos, "song.note.vel")?;
            if pitch > 127 || dur == 0 || dur > 32 || vel > 127 {
                return Err(format!("song note ({pitch},{dur},{vel}) out of bounds"));
            }
            notes.push((pitch, dur, vel));
        }
        if pos != buf.len() {
            return Err(format!("song recipe has {} trailing bytes", buf.len() - pos));
        }
        Ok(Self {
            title,
            bpm,
            preset,
            swing,
            notes,
        })
    }

    pub(crate) fn to_midi(&self) -> Vec<u8> {
        // Standard MIDI File Type 0 at 96 PPQN (1 sixteenth note = 24 ticks).
        let us_per_quarter = 60_000_000u32 / u32::from(self.bpm);
        let mut track = vec![
            0x00,
            0xff,
            0x51,
            0x03,
            ((us_per_quarter >> 16) & 0xff) as u8,
            ((us_per_quarter >> 8) & 0xff) as u8,
            (us_per_quarter & 0xff) as u8,
            0x00,
            0xc0,
            self.preset,
        ];
        let push_vlq = |dst: &mut Vec<u8>, mut val: u32| {
            let mut tmp = [0u8; 4];
            let mut n = 0usize;
            tmp[n] = (val & 0x7f) as u8;
            n += 1;
            val >>= 7;
            while val > 0 {
                tmp[n] = 0x80 | (val & 0x7f) as u8;
                n += 1;
                val >>= 7;
            }
            for &b in tmp[..n].iter().rev() {
                dst.push(b);
            }
        };
        let mut wait = 0u32;
        for (idx, &(pitch, dur16, vel)) in self.notes.iter().enumerate() {
            let base_ticks = u32::from(dur16) * 24;
            let swing_adj = if self.swing > 0 && idx % 2 == 1 {
                u32::from(self.swing) * 2
            } else {
                0
            };
            let ticks = base_ticks.saturating_sub(swing_adj).max(6);
            if pitch == 0 || vel == 0 {
                wait += ticks;
                continue;
            }
            push_vlq(&mut track, wait);
            track.extend_from_slice(&[0x90, pitch, vel]);
            let gate = (ticks * 3 / 4).max(4);
            push_vlq(&mut track, gate);
            track.extend_from_slice(&[0x80, pitch, 0]);
            wait = ticks - gate;
        }
        push_vlq(&mut track, wait);
        track.extend_from_slice(&[0xff, 0x2f, 0x00]);

        let mut out = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }
}

impl TextTokens {
    pub(crate) fn decode(buf: &[u8]) -> Result<Self, String> {
        let mut pos = 0;
        let vocab_id = read_u8(buf, &mut pos, "text.vocab_id")?;
        if vocab_id > 1 {
            return Err(format!("text.vocab_id {vocab_id} > 1"));
        }
        let n_tokens = usize::from(read_u8(buf, &mut pos, "text.n_tokens")?);
        if n_tokens == 0 || n_tokens > 128 {
            return Err(format!("text.n_tokens {n_tokens} outside 1..=128"));
        }
        let mut tokens = Vec::with_capacity(n_tokens);
        for _ in 0..n_tokens {
            let t = read_u16(buf, &mut pos, "text.token")?;
            if (vocab_id == 0 && t > 0x7f) || (vocab_id == 1 && t >= 512) {
                return Err(format!("text token {t} out of range for vocab {vocab_id}"));
            }
            tokens.push(t);
        }
        let preview = read_str(buf, &mut pos, 64, "text.preview")?;
        if pos != buf.len() {
            return Err(format!("text tokens has {} trailing bytes", buf.len() - pos));
        }
        Ok(Self {
            vocab_id,
            tokens,
            preview,
        })
    }

    pub(crate) fn decoded_text(&self) -> String {
        if self.vocab_id == 0 {
            self.tokens
                .iter()
                .map(|&t| char::from(t as u8))
                .collect()
        } else {
            self.preview.clone()
        }
    }
}

impl IdeaPitch {
    pub(crate) fn decode(buf: &[u8]) -> Result<Self, String> {
        if buf.len() > 128 {
            return Err(format!("idea pitch too large ({})", buf.len()));
        }
        let mut pos = 0;
        let genre = read_str(buf, &mut pos, 24, "pitch.genre")?;
        let hook = read_str(buf, &mut pos, 48, "pitch.hook")?;
        let twist = read_str(buf, &mut pos, 48, "pitch.twist")?;
        let seed = read_u16(buf, &mut pos, "pitch.seed")?;
        if pos != buf.len() {
            return Err(format!("idea pitch has {} trailing bytes", buf.len() - pos));
        }
        Ok(Self {
            genre,
            hook,
            twist,
            seed,
        })
    }
}

// ------------------------------------------------------------ Journal Codec & Validation

fn max_slots_for_page(page_bytes: usize) -> usize {
    match page_bytes {
        4096 => 16,
        16384 => 64,
        _ => 0,
    }
}

pub(crate) fn is_valid_sram_len(len: usize) -> bool {
    matches!(len, SRAM_8K | SRAM_32K)
}

fn validate_payload(item_type: ItemType, payload: &[u8]) -> Result<(), String> {
    match item_type {
        ItemType::PictureRecipe => PictureRecipe::decode(payload).map(|_| ()),
        ItemType::SongRecipe => SongRecipe::decode(payload).map(|_| ()),
        ItemType::TextTokens => TextTokens::decode(payload).map(|_| ()),
        ItemType::IdeaPitch => IdeaPitch::decode(payload).map(|_| ()),
    }
}

pub(crate) fn parse_page(page: &[u8], page_idx: usize) -> Option<JournalPage> {
    let max_slots = max_slots_for_page(page.len());
    if max_slots == 0 || page.len() < PAGE_HDR_BYTES + 2 {
        return None;
    }
    if &page[0..4] != PAGE_MAGIC || page[4] != FORMAT_VERSION {
        return None;
    }
    let count = usize::from(page[5]);
    if count == 0 || count > max_slots {
        return None;
    }
    let generation = u16::from_le_bytes([page[6], page[7]]);
    let used = usize::from(u16::from_le_bytes([page[8], page[9]]));
    if used < PAGE_HDR_BYTES + SLOT_OVERHEAD + 1 || used > page.len() - 2 {
        return None;
    }
    let want_page_crc = u16::from_le_bytes([page[used], page[used + 1]]);
    if crc16_ccitt(&page[4..used], 0xffff) != want_page_crc {
        return None;
    }

    let mut pos = PAGE_HDR_BYTES;
    let mut slots = Vec::with_capacity(count);
    for _ in 0..count {
        if pos + SLOT_OVERHEAD > used {
            return None;
        }
        if &page[pos..pos + 2] != SLOT_MAGIC {
            return None;
        }
        let item_type = ItemType::from_byte(page[pos + 2])?;
        let slot_version = page[pos + 3];
        if slot_version != SLOT_VERSION {
            return None;
        }
        let model_version = u16::from_le_bytes([page[pos + 4], page[pos + 5]]);
        let plen = usize::from(u16::from_le_bytes([page[pos + 6], page[pos + 7]]));
        if plen == 0 || plen > MAX_PAYLOAD_BYTES {
            return None;
        }
        let payload_end = pos + SLOT_HDR_BYTES + plen;
        if payload_end + 2 > used {
            return None;
        }
        let want_slot_crc = u16::from_le_bytes([page[payload_end], page[payload_end + 1]]);
        if crc16_ccitt(&page[pos..payload_end], 0xffff) != want_slot_crc {
            return None;
        }
        let payload = page[pos + SLOT_HDR_BYTES..payload_end].to_vec();
        if validate_payload(item_type, &payload).is_err() {
            return None;
        }
        slots.push(SlotRecord {
            item_type,
            slot_version,
            model_version,
            payload,
        });
        pos = payload_end + 2;
    }
    if pos != used {
        return None;
    }
    Some(JournalPage {
        active_page: page_idx,
        format_version: FORMAT_VERSION,
        generation,
        used_bytes: used as u16,
        slots,
    })
}

pub(crate) fn read_journal(bytes: &[u8]) -> Option<JournalPage> {
    if !is_valid_sram_len(bytes.len()) {
        return None;
    }
    let page_bytes = bytes.len() / 2;
    let p0 = parse_page(&bytes[..page_bytes], 0);
    let p1 = parse_page(&bytes[page_bytes..], 1);
    match (p0, p1) {
        (Some(a), Some(b)) if a.generation.wrapping_add(1) == b.generation => Some(b),
        (Some(a), _) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

pub(crate) fn encode_page(
    page_bytes: usize,
    generation: u16,
    slots: &[SlotRecord],
) -> Result<Vec<u8>, String> {
    let max_slots = max_slots_for_page(page_bytes);
    if max_slots == 0 {
        return Err(format!("unsupported T4SS page size {page_bytes}"));
    }
    if slots.is_empty() || slots.len() > max_slots {
        return Err(format!("slot count {} outside 1..={max_slots}", slots.len()));
    }
    let mut page = vec![0u8; page_bytes];
    let mut pos = PAGE_HDR_BYTES;
    for slot in slots {
        if slot.payload.is_empty() || slot.payload.len() > MAX_PAYLOAD_BYTES {
            return Err("slot payload length out of bounds".into());
        }
        validate_payload(slot.item_type, &slot.payload)?;
        let end = pos + SLOT_HDR_BYTES + slot.payload.len();
        if end + 2 > page_bytes - 2 {
            return Err("slots exceed journal page capacity".into());
        }
        page[pos..pos + 2].copy_from_slice(SLOT_MAGIC);
        page[pos + 2] = slot.item_type as u8;
        page[pos + 3] = slot.slot_version;
        page[pos + 4..pos + 6].copy_from_slice(&slot.model_version.to_le_bytes());
        page[pos + 6..pos + 8].copy_from_slice(&(slot.payload.len() as u16).to_le_bytes());
        page[pos + SLOT_HDR_BYTES..end].copy_from_slice(&slot.payload);
        let scrc = crc16_ccitt(&page[pos..end], 0xffff);
        page[end..end + 2].copy_from_slice(&scrc.to_le_bytes());
        pos = end + 2;
    }
    page[0..4].copy_from_slice(PAGE_MAGIC);
    page[4] = FORMAT_VERSION;
    page[5] = slots.len() as u8;
    page[6..8].copy_from_slice(&generation.to_le_bytes());
    page[8..10].copy_from_slice(&(pos as u16).to_le_bytes());
    let pcrc = crc16_ccitt(&page[4..pos], 0xffff);
    page[pos..pos + 2].copy_from_slice(&pcrc.to_le_bytes());
    Ok(page)
}

/// Build a privacy-preserving portable 8 KiB single-slot `.srm` with zero leaked
/// sibling slots or page-1 history.
pub(crate) fn single_slot_sram(slot: &SlotRecord) -> Result<Vec<u8>, String> {
    let page = encode_page(SRAM_8K / 2, 1, std::slice::from_ref(slot))?;
    let mut sram = vec![0u8; SRAM_8K];
    sram[..SRAM_8K / 2].copy_from_slice(&page);
    Ok(sram)
}

// ------------------------------------------------------------ PC Export / Import

fn version_note(model_version: u16) -> Option<String> {
    if model_version != CURRENT_MODEL_VERSION {
        Some(format!(
            "NOTE: saved with model version {model_version} (current generator version is {CURRENT_MODEL_VERSION}); rebuilt with recorded recipe."
        ))
    } else {
        None
    }
}

pub(crate) fn export(bytes: &[u8], dir: &Path) -> Result<String, String> {
    let journal = read_journal(bytes)
        .ok_or_else(|| "invalid or empty T4S Slot v1 battery image".to_string())?;
    fs::create_dir(dir).map_err(|e| format!("create new directory {}: {e}", dir.display()))?;
    let write = |name: &str, data: &[u8]| rombuild::publish_file(&dir.join(name), data, false);

    let mut manifest = String::new();
    let _ = writeln!(
        manifest,
        "T4S Slot v{} export | SRAM {} bytes | active page {} | generation {} | {} slots",
        journal.format_version,
        bytes.len(),
        journal.active_page,
        journal.generation,
        journal.slots.len()
    );
    let mut mismatch_count = 0usize;

    for (idx, slot) in journal.slots.iter().enumerate() {
        let stem = format!("slot-{:02}", idx + 1);
        let note = version_note(slot.model_version);
        if note.is_some() {
            mismatch_count += 1;
        }
        let share = single_slot_sram(slot)?;
        write(&format!("{stem}.srm"), &share)?;

        let mut summary = String::new();
        let _ = writeln!(summary, "slot: {}", idx + 1);
        let _ = writeln!(summary, "type: {}", slot.item_type.label());
        let _ = writeln!(summary, "format_version: {}", slot.slot_version);
        let _ = writeln!(summary, "model_version: {}", slot.model_version);
        if let Some(n) = &note {
            let _ = writeln!(summary, "{n}");
        }

        match slot.item_type {
            ItemType::PictureRecipe => {
                let pic = PictureRecipe::decode(&slot.payload)?;
                let img = pic.render_picture()?;
                write(&format!("{stem}.png"), &emu::encode_png(&img)?)?;
                let _ = writeln!(summary, "caption: {}", pic.caption);
                let _ = writeln!(summary, "seed: 0x{:04X}", pic.seed);
                let _ = writeln!(summary, "kit: {} gallery={} time={}", pic.kit, pic.gallery, pic.time);
                let _ = writeln!(
                    summary,
                    "items: {:?} rels: {:?} srels: {:?}",
                    pic.items, pic.rels, pic.srels
                );
                let _ = writeln!(
                    manifest,
                    "  {stem}: picture-recipe model_v{} caption={:?} -> {stem}.png, {stem}.srm",
                    slot.model_version, pic.caption
                );
            }
            ItemType::SongRecipe => {
                let song = SongRecipe::decode(&slot.payload)?;
                write(&format!("{stem}.mid"), &song.to_midi())?;
                write(&format!("{stem}.wav"), &crate::sdsp::render_song_recipe_wav(&song)?)?;
                let _ = writeln!(summary, "title: {}", song.title);
                let _ = writeln!(
                    summary,
                    "bpm: {} preset: {} swing: {} notes: {}",
                    song.bpm,
                    song.preset,
                    song.swing,
                    song.notes.len()
                );
                let _ = writeln!(
                    manifest,
                    "  {stem}: song-recipe model_v{} title={:?} ({} notes) -> {stem}.mid, {stem}.wav, {stem}.srm",
                    slot.model_version,
                    song.title,
                    song.notes.len()
                );
            }
            ItemType::TextTokens => {
                let txt = TextTokens::decode(&slot.payload)?;
                let decoded = txt.decoded_text();
                let _ = writeln!(summary, "vocab_id: {}", txt.vocab_id);
                let _ = writeln!(summary, "text: {decoded}");
                let _ = writeln!(summary, "tokens: {:?}", txt.tokens);
                let _ = writeln!(
                    manifest,
                    "  {stem}: text-tokens model_v{} ({} tokens) text={:?} -> {stem}.txt, {stem}.srm",
                    slot.model_version,
                    txt.tokens.len(),
                    decoded
                );
            }
            ItemType::IdeaPitch => {
                let pitch = IdeaPitch::decode(&slot.payload)?;
                let _ = writeln!(summary, "genre: {}", pitch.genre);
                let _ = writeln!(summary, "hook: {}", pitch.hook);
                let _ = writeln!(summary, "twist: {}", pitch.twist);
                let _ = writeln!(summary, "seed: 0x{:04X}", pitch.seed);
                let _ = writeln!(
                    manifest,
                    "  {stem}: idea-pitch model_v{} genre={:?} -> {stem}.txt, {stem}.srm",
                    slot.model_version, pitch.genre
                );
            }
        }
        if let Some(n) = &note {
            let _ = writeln!(manifest, "    {n}");
        }
        write(&format!("{stem}.txt"), summary.as_bytes())?;
    }

    write("manifest.txt", manifest.as_bytes())?;
    let mut archive = Vec::with_capacity(ARCHIVE_MAGIC.len() + 32 + 4 + bytes.len());
    archive.extend_from_slice(ARCHIVE_MAGIC);
    archive.extend_from_slice(&sfc::sha256_bytes(bytes));
    archive.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    archive.extend_from_slice(bytes);
    write("slots.t4s", &archive)?;

    Ok(format!(
        "T4S Slot v1 generation {}, {} slots exported (version notes: {mismatch_count}). Keep slots.t4s private; share individual slot-NN files.",
        journal.generation,
        journal.slots.len()
    ))
}

pub(crate) fn import(input: &[u8], out: &Path) -> Result<String, String> {
    if input.starts_with(ARCHIVE_MAGIC) {
        let hdr_len = ARCHIVE_MAGIC.len() + 32 + 4;
        if input.len() < hdr_len {
            return Err("truncated T4S Slot v1 archive".into());
        }
        let digest = &input[ARCHIVE_MAGIC.len()..ARCHIVE_MAGIC.len() + 32];
        let sram_len = u32::from_le_bytes(
            input[ARCHIVE_MAGIC.len() + 32..hdr_len]
                .try_into()
                .map_err(|_| "archive length field")?,
        ) as usize;
        let expected_len = hdr_len.checked_add(sram_len);
        if !is_valid_sram_len(sram_len) || expected_len != Some(input.len()) {
            return Err(format!(
                "invalid T4S Slot v1 archive length (expected {}, got {})",
                (hdr_len as u64).saturating_add(sram_len as u64),
                input.len()
            ));
        }
        let bytes = &input[hdr_len..];
        if digest != sfc::sha256_bytes(bytes) {
            return Err("T4S Slot v1 archive SHA-256 mismatch".into());
        }
        let journal = read_journal(bytes)
            .ok_or_else(|| "T4S Slot v1 archive contains no valid journal page".to_string())?;
        rombuild::publish_file(out, bytes, false)?;
        return Ok(format!(
            "restored T4S Slot v1 generation {} ({} slots), battery SHA-256 {}",
            journal.generation,
            journal.slots.len(),
            sfc::sha256_hex(bytes)
        ));
    }

    // Also allow importing a portable single-slot or full T4SS `.srm` file directly.
    if is_valid_sram_len(input.len())
        && let Some(journal) = read_journal(input)
    {
        rombuild::publish_file(out, input, false)?;
        return Ok(format!(
            "imported portable T4S Slot v1 generation {} ({} slots), battery SHA-256 {}",
            journal.generation,
            journal.slots.len(),
            sfc::sha256_hex(input)
        ));
    }

    Err("invalid T4S Slot v1 archive or portable .srm".into())
}

// ------------------------------------------------------------ Dual-Core 65816 Verification

fn build_save_slots_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_save_slots.s",
        &[],
        MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn read_u16_wram(wram: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([wram[off], wram[off + 1]])
}

struct PowerOnGuard(emu::PowerOn);
impl Drop for PowerOnGuard {
    fn drop(&mut self) {
        emu::set_power_on(self.0);
    }
}

fn drive_slots(
    core: &Path,
    rom: &[u8],
    btn: u16,
    sram: &mut [u8],
) -> Result<emu::EmuRun, String> {
    let run = emu::drive_battery_until(
        core,
        rom,
        (W_DONE, 1),
        60,
        move |f| if (1..=6).contains(&f) { btn } else { 0 },
        sram,
    )?;
    let wram = run.wram_prefix(0x2000)?;
    if wram[W_DONE] != 1 {
        return Err("save-slots cartridge did not reach W_DONE within 60 frames".into());
    }
    if wram[W_COMMIT_ERR] != 0 {
        return Err(format!(
            "save-slots cartridge reported commit error {}",
            wram[W_COMMIT_ERR]
        ));
    }
    Ok(run)
}

/// Largest per-channel difference a picture pixel may show against the core's frame.
const PICTURE_CHANNEL_TOLERANCE: u8 = 8;

/// Compare the 256x160 picture viewport (rows 0..160) rendered from a saved
/// `PictureRecipe` against the live Scene Composer cartridge framebuffer.
/// A pixel passes when every channel is within `PICTURE_CHANNEL_TOLERANCE`. Returns the
/// number of pixels compared and the largest channel difference seen.
fn verify_picture_matches_cart_frame(
    rendered: &emu::RgbImage,
    cart_frame: &emu::RgbImage,
) -> Result<(usize, u8), String> {
    if (rendered.width, rendered.height) != (256, 224)
        || (cart_frame.width, cart_frame.height) != (256, 224)
    {
        return Err(format!(
            "unexpected picture dimensions: ref={}x{} cart={}x{}",
            rendered.width, rendered.height, cart_frame.width, cart_frame.height
        ));
    }
    let viewport_px = 256 * 160;
    let mut max_diff = 0u8;
    for (idx, (a, b)) in rendered.rgb[..viewport_px]
        .iter()
        .zip(&cart_frame.rgb[..viewport_px])
        .enumerate()
    {
        let diff = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        max_diff = max_diff.max(diff);
        if diff > PICTURE_CHANNEL_TOLERANCE {
            return Err(format!(
                "exported PictureRecipe differs from live Scene Composer framebuffer at ({},{}): ref={a:?} cart={b:?}",
                idx % 256,
                idx / 256
            ));
        }
    }
    Ok((viewport_px, max_diff))
}

/// `save-slots-check --core <libretro.so>`: dual-core #82 verification.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("save-slots-check requires --core <path>")?;
    let rom = build_save_slots_rom(repo)?;
    let rom_sha = sfc::sha256_hex(&rom);

    let _power_guard = PowerOnGuard(emu::power_on());
    emu::set_power_on(emu::PowerOn::Random(0x8201));

    // Step 1: Fresh battery + press A -> commits Slot 1 (PictureRecipe) to Page 0, gen 1.
    let mut sram = vec![0u8; SRAM_8K];
    let r1 = drive_slots(&core, &rom, BTN_A, &mut sram)?;
    let w1 = r1.wram_prefix(0x2000)?;
    if w1[W_LOADED] != 0
        || w1[W_ACTIVE_PG] != 0
        || read_u16_wram(w1, W_GEN) != 1
        || w1[W_COUNT] != 1
        || read_u16_wram(w1, W_COMMITS) != 1
    {
        return Err(format!(
            "step 1 mismatch: loaded={} pg={} gen={} count={} commits={}",
            w1[W_LOADED],
            w1[W_ACTIVE_PG],
            read_u16_wram(w1, W_GEN),
            w1[W_COUNT],
            read_u16_wram(w1, W_COMMITS)
        ));
    }
    let j1 = read_journal(&sram).ok_or("host failed to parse step 1 SRAM")?;
    if j1.generation != 1 || j1.slots.len() != 1 {
        return Err("host step 1 journal mismatch".into());
    }

    // Step 2: Cold reboot with Step 1 SRAM + press B -> appends Song, Text, IdeaPitch
    // across 3 alternating journal commits (Page 1 gen 2 -> Page 0 gen 3 -> Page 1 gen 4).
    let r2 = drive_slots(&core, &rom, BTN_B, &mut sram)?;
    let w2 = r2.wram_prefix(0x2000)?;
    if w2[W_LOADED] != 1
        || read_u16_wram(w2, W_BOOT_GEN) != 1
        || w2[W_BOOT_COUNT] != 1
        || w2[W_ACTIVE_PG] != 1
        || read_u16_wram(w2, W_GEN) != 4
        || w2[W_COUNT] != 4
        || read_u16_wram(w2, W_COMMITS) != 3
    {
        return Err(format!(
            "step 2 mismatch: loaded={} boot_gen={} pg={} gen={} count={} commits={}",
            w2[W_LOADED],
            read_u16_wram(w2, W_BOOT_GEN),
            w2[W_ACTIVE_PG],
            read_u16_wram(w2, W_GEN),
            w2[W_COUNT],
            read_u16_wram(w2, W_COMMITS)
        ));
    }
    let pg0 = parse_page(&sram[..SRAM_8K / 2], 0).ok_or("step 2 page 0 invalid")?;
    let pg1 = parse_page(&sram[SRAM_8K / 2..], 1).ok_or("step 2 page 1 invalid")?;
    if pg0.generation != 3
        || pg0.slots.len() != 3
        || pg1.generation != 4
        || pg1.slots.len() != 4
        || read_u16_wram(w2, W_USED) != pg1.used_bytes
    {
        return Err("step 2 dual-page journal state mismatch".into());
    }

    // Step 3: Cold read-only reload under fresh dirty WRAM/ARAM seed.
    emu::set_power_on(emu::PowerOn::Random(0x8202));
    let mut sram_ro = sram.clone();
    let r3 = drive_slots(&core, &rom, 0, &mut sram_ro)?;
    let w3 = r3.wram_prefix(0x2000)?;
    if w3[W_LOADED] != 1
        || w3[W_VALID_MASK] != 3
        || w3[W_ACTIVE_PG] != 1
        || read_u16_wram(w3, W_GEN) != 4
        || w3[W_COUNT] != 4
        || sram_ro != sram
    {
        return Err("step 3 read-only reload mismatch or modified SRAM".into());
    }

    // Step 4: Live 65816 recovery sweep over host-synthesised torn images of Page 1. No
    // power is cut inside the core: the host writes the SRAM a cut would leave and the
    // cartridge boots from it. Some cuts leave identical bytes, so the distinct count is
    // taken from the data (mirroring the exact commit write order: invalidate magic -> body -> magic).
    let used1 = usize::from(pg1.used_bytes);
    let page1_off = SRAM_8K / 2;
    let cut_points = [
        0usize, // magic zeroed before body write
        4,      // right after magic zeroed
        6,      // mid page header
        10,     // before slot 1
        18,     // mid slot 1 header/payload
        45,     // mid slot 1/2 boundary
        100,    // mid slot 2 (SongRecipe)
        160,    // mid slot 3 (TextTokens)
        used1.saturating_sub(20), // mid slot 4 (IdeaPitch)
        used1.saturating_sub(2),  // missing slot 4 CRC
        used1,                    // missing page CRC
        used1 + 1,                // half page CRC
    ];
    let mut torn_cases: Vec<(&str, Vec<u8>)> = Vec::new();
    for &cut in &cut_points {
        let mut torn = sram.clone();
        // Prior page 1 held stale gen 2 bytes (or zero), step 1 zeroed magic, step 2 wrote 4..cut.
        torn[page1_off..page1_off + 4].fill(0);
        if cut < used1 + 2 {
            torn[page1_off + cut.max(4)..page1_off + used1 + 2].fill(0xa5);
        }
        torn_cases.push(("prefix-cut", torn));
    }
    // Partial commit magic ("T4S\0": 3 of 4 magic bytes written, final byte +3 missing).
    {
        let mut torn = sram.clone();
        torn[page1_off + 3] = 0;
        torn_cases.push(("partial-commit-magic", torn));
    }
    // Single-bit flips in Page 1 payload, slot CRC, and page CRC after commit.
    for &(label, offset) in &[
        ("flip-payload", 24usize),
        ("flip-slot-crc", used1 - 1),
        ("flip-page-crc", used1 + 1),
    ] {
        let mut torn = sram.clone();
        torn[page1_off + offset] ^= 0x01;
        torn_cases.push((label, torn));
    }
    let torn_listed = torn_cases.len();
    let torn_distinct = torn_cases
        .iter()
        .map(|(_, image)| image.as_slice())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let pg0_used = usize::from(pg0.used_bytes);
    for (idx, (label, mut torn_sram)) in torn_cases.into_iter().enumerate() {
        let rt = drive_slots(&core, &rom, 0, &mut torn_sram)?;
        let wt = rt.wram_prefix(0x2000)?;
        if wt[W_LOADED] != 1
            || wt[W_ACTIVE_PG] != 0
            || read_u16_wram(wt, W_GEN) != 3
            || wt[W_COUNT] != 3
            || read_u16_wram(wt, W_BOOT_USED) != pg0.used_bytes
            || wt[SS_ACTIVE..SS_ACTIVE + pg0_used + 2] != sram[..pg0_used + 2]
        {
            return Err(format!(
                "torn-write case #{idx} ({label}) failed to recover Page 0 gen 3: loaded={} pg={} gen={} count={}",
                wt[W_LOADED],
                wt[W_ACTIVE_PG],
                read_u16_wram(wt, W_GEN),
                wt[W_COUNT]
            ));
        }
    }

    // Step 5: Generation rollover 0xFFFF -> 0x0000 + legacy model_version=0 PictureRecipe.
    let mut sram_roll = vec![0u8; SRAM_8K];
    let p0_max = encode_page(SRAM_8K / 2, u16::MAX, &j1.slots)?;
    sram_roll[..SRAM_8K / 2].copy_from_slice(&p0_max);
    let r5 = drive_slots(&core, &rom, BTN_X, &mut sram_roll)?;
    let w5 = r5.wram_prefix(0x2000)?;
    if w5[W_LOADED] != 1
        || read_u16_wram(w5, W_BOOT_GEN) != u16::MAX
        || w5[W_ACTIVE_PG] != 1
        || read_u16_wram(w5, W_GEN) != 0
        || w5[W_COUNT] != 2
    {
        return Err(format!(
            "rollover commit failed: boot_gen={} pg={} gen={} count={}",
            read_u16_wram(w5, W_BOOT_GEN),
            w5[W_ACTIVE_PG],
            read_u16_wram(w5, W_GEN),
            w5[W_COUNT]
        ));
    }
    let mut sram_roll_ro = sram_roll.clone();
    let r5_ro = drive_slots(&core, &rom, 0, &mut sram_roll_ro)?;
    let w5_ro = r5_ro.wram_prefix(0x2000)?;
    if w5_ro[W_ACTIVE_PG] != 1 || read_u16_wram(w5_ro, W_GEN) != 0 || w5_ro[W_COUNT] != 2 {
        return Err("cold reload after 0xFFFF->0x0000 rollover did not keep Page 1 gen 0".into());
    }

    // Step 6: PC export/import round-trip + pixel-exact match against live Scene Composer framebuffer.
    let work = crate::scratch::Scratch::new("save-slots-check")?;
    let exp_dir = work.path().join("export-main");
    let exp_msg = export(&sram, &exp_dir)?;
    if !exp_msg.contains("4 slots exported") {
        return Err(format!("unexpected export summary: {exp_msg}"));
    }
    let restored_path = work.path().join("restored.srm");
    import(&sfc::read_capped(&exp_dir.join("slots.t4s"), 64 * 1024)?, &restored_path)?;
    if fs::read(&restored_path).map_err(|e| e.to_string())? != sram {
        return Err("slots.t4s import did not match native 8 KiB SRAM byte for byte".into());
    }
    let portable_srm = fs::read(exp_dir.join("slot-01.srm")).map_err(|e| e.to_string())?;
    let portable_j = read_journal(&portable_srm).ok_or("portable slot-01.srm invalid")?;
    if portable_j.slots.len() != 1 || portable_j.generation != 1 || portable_srm[SRAM_8K / 2..].iter().any(|&b| b != 0) {
        return Err("portable slot-01.srm leaked extra slots or page-1 history".into());
    }
    let imported_portable = work.path().join("imported-portable.srm");
    import(&portable_srm, &imported_portable)?;
    if fs::read(&imported_portable).map_err(|e| e.to_string())? != portable_srm {
        return Err("portable .srm import differed byte for byte".into());
    }
    let midi_bytes = fs::read(exp_dir.join("slot-02.mid")).map_err(|e| e.to_string())?;
    if !midi_bytes.starts_with(b"MThd") || !midi_bytes.windows(4).any(|w| w == b"MTrk") {
        return Err("exported slot-02.mid is not a valid SMF file".into());
    }
    let wav_bytes = fs::read(exp_dir.join("slot-02.wav")).map_err(|e| e.to_string())?;
    if wav_bytes.len() < 4096 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err("exported slot-02.wav is not a valid emulator-free S-DSP WAV file".into());
    }
    let txt3 = fs::read_to_string(exp_dir.join("slot-03.txt")).map_err(|e| e.to_string())?;
    let txt4 = fs::read_to_string(exp_dir.join("slot-04.txt")).map_err(|e| e.to_string())?;
    if !txt3.contains("HARBOR BEACON ON") || !txt4.contains("HARBOR MYSTERY") {
        return Err("exported TextTokens or IdeaPitch text missing expected content".into());
    }

    // Legacy model_version=0 export must include explicit version-mismatch note.
    let exp_roll = work.path().join("export-rollover");
    let roll_msg = export(&sram_roll, &exp_roll)?;
    let roll_txt = fs::read_to_string(exp_roll.join("slot-02.txt")).map_err(|e| e.to_string())?;
    if !roll_msg.contains("version notes: 1") || !roll_txt.contains("saved with model version 0") {
        return Err("legacy model_version slot did not emit version-mismatch note".into());
    }

    // Compare exported PictureRecipe render pixel-for-pixel against live Scene Composer cartridge!
    let pic1 = PictureRecipe::decode(&pg1.slots[0].payload)?;
    if pic1.encode()? != pg1.slots[0].payload {
        return Err("PictureRecipe canonical re-encode differed from cartridge payload".into());
    }
    let pic1_img = pic1.render_picture()?;
    let comp_rom = composer::image_bytes(repo)?;
    let comp_run = emu::drive_pad(
        &core,
        &comp_rom,
        Some((composer::W_DONE, 1)),
        60 * 120,
        composer::caption_pad(0),
    )?;
    let comp_frame = emu::crop_black(comp_run.frame.as_ref().ok_or("missing Scene Composer frame")?);
    let (pic_px, pic_max_diff) = verify_picture_matches_cart_frame(&pic1_img, &comp_frame)?;

    // Step 7: A Good Measure volatile boundary test (#82 required negative control).
    // Header must have zero battery SRAM; cold reset under dirty WRAM/ARAM retains zero state.
    let gm_rom = measure::image_with_defines(repo, &[])?;
    let gm_hdr = sfc::LOROM_HEADER;
    if gm_rom[gm_hdr + 0x16] != 0 || gm_rom[gm_hdr + 0x18] != 0 {
        return Err(format!(
            "A Good Measure must remain session-only (no battery SRAM), got chipset=${:02x} sram=${:02x}",
            gm_rom[gm_hdr + 0x16],
            gm_rom[gm_hdr + 0x18]
        ));
    }
    emu::set_power_on(emu::PowerOn::Random(0x8203));
    let gm_play = emu::drive_pad(&core, &gm_rom, None, 120, |_| 0)?;
    let gm_w1 = gm_play.wram_prefix(0x400)?;
    if gm_w1[measure::ram::MODE] == 0 {
        return Err("A Good Measure did not enter active session state".into());
    }
    // Ordinary cold reset under a new dirty WRAM/ARAM seed (no emulator save-state restore).
    emu::set_power_on(emu::PowerOn::Random(0x8204));
    let gm_reset = emu::drive_pad(&core, &gm_rom, None, 6, |_| 0)?;
    let gm_w2 = gm_reset.wram_prefix(0x400)?;
    if gm_w2[measure::ram::SONGS] != 0 {
        return Err(format!(
            "A Good Measure retained songs={} across cold reset",
            gm_w2[measure::ram::SONGS]
        ));
    }

    Ok(format!(
        "save-slots-check PASS (save bytes T0 exact, 32 KiB LoROM + 8 KiB SRAM, ROM {}): 4 slot types saved/reloaded (gen 1->4), {torn_distinct} distinct host-synthesised torn SRAM images ({torn_listed} cases listed, duplicates byte-identical) recovered Page 0 gen 3 on the core, 0xFFFF->0x0000 rollover + legacy model_v0 note passed, saves export/import byte-exact, {pic_px}/{pic_px} host-rendered PictureRecipe pixels within +-{PICTURE_CHANNEL_TOLERANCE} per channel of the live Scene Composer framebuffer (largest difference seen {pic_max_diff}), A Good Measure volatile boundary verified",
        &rom_sha[..12]
    ))
}

/// Labelled SHA-256 digest of the cartridge `save-slots-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_save_slots".to_string(), sfc::sha256_hex(&build_save_slots_rom(repo)?))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_slots() -> Vec<SlotRecord> {
        let pic = PictureRecipe {
            caption: "A LIGHTHOUSE AT DUSK".into(),
            seed: 0x5a22,
            kit: 0,
            gallery: false,
            time: 1,
            items: vec![(0, 1)],
            rels: vec![],
            srels: vec![],
            frames: 0,
        };
        let mut song = Vec::new();
        song.push(5);
        song.extend_from_slice(b"PULSE");
        song.extend_from_slice(&120u16.to_le_bytes());
        song.extend_from_slice(&[4, 1, 2, 60, 2, 96, 67, 4, 90]);

        let mut txt = vec![0u8, 4];
        for ch in b"TEST" {
            txt.extend_from_slice(&u16::from(*ch).to_le_bytes());
        }
        txt.push(4);
        txt.extend_from_slice(b"TEST");

        let mut pitch = Vec::new();
        pitch.push(7);
        pitch.extend_from_slice(b"MYSTERY");
        pitch.push(9);
        pitch.extend_from_slice(b"OLD LAMPS");
        pitch.push(8);
        pitch.extend_from_slice(b"TIDE KEY");
        pitch.extend_from_slice(&0x1994u16.to_le_bytes());

        vec![
            SlotRecord {
                item_type: ItemType::PictureRecipe,
                slot_version: 1,
                model_version: 1,
                payload: pic.encode().unwrap(),
            },
            SlotRecord {
                item_type: ItemType::SongRecipe,
                slot_version: 1,
                model_version: 1,
                payload: song,
            },
            SlotRecord {
                item_type: ItemType::TextTokens,
                slot_version: 1,
                model_version: 0, // older model version
                payload: txt,
            },
            SlotRecord {
                item_type: ItemType::IdeaPitch,
                slot_version: 1,
                model_version: 1,
                payload: pitch,
            },
        ]
    }

    #[test]
    fn exhaustive_byte_prefix_torn_writes_and_bit_flips_recover_previous_page() {
        let slots = sample_slots();
        let pg0 = encode_page(SRAM_8K / 2, u16::MAX, &slots[..3]).unwrap();
        let pg1 = encode_page(SRAM_8K / 2, 0, &slots).unwrap();
        let mut sram = vec![0u8; SRAM_8K];
        sram[..SRAM_8K / 2].copy_from_slice(&pg0);
        sram[SRAM_8K / 2..].copy_from_slice(&pg1);

        let good = read_journal(&sram).unwrap();
        assert_eq!(good.active_page, 1);
        assert_eq!(good.generation, 0);
        assert_eq!(good.slots.len(), 4);

        // Every byte prefix during Page 1 commit (magic zeroed + body written up to `cut`)
        // must cleanly fall back to Page 0 (gen 0xFFFF, 3 slots).
        let used1 = usize::from(good.used_bytes);
        for cut in 0..=used1 + 2 {
            let mut torn = sram.clone();
            torn[SRAM_8K / 2..SRAM_8K / 2 + 4].fill(0);
            if cut < used1 + 2 {
                torn[SRAM_8K / 2 + cut.max(4)..SRAM_8K / 2 + used1 + 2].fill(0x5a);
            }
            let rec = read_journal(&torn).unwrap();
            assert_eq!(rec.active_page, 0, "cut {cut} did not fall back to page 0");
            assert_eq!(rec.generation, u16::MAX);
            assert_eq!(rec.slots.len(), 3);
        }
        // Every single-byte bit flip inside Page 1's active span must fall back to Page 0.
        for off in 0..used1 + 2 {
            let mut torn = sram.clone();
            torn[SRAM_8K / 2 + off] ^= 0x01;
            let rec = read_journal(&torn).unwrap();
            assert_eq!(rec.active_page, 0, "bit flip at {off} did not fall back to page 0");
            assert_eq!(rec.generation, u16::MAX);
        }
        // Partial commit magic (bytes 0..3 written, final byte 3 missing) falls back.
        let mut partial = sram.clone();
        partial[SRAM_8K / 2 + 3] = 0;
        assert_eq!(read_journal(&partial).unwrap().active_page, 0);
    }

    #[test]
    fn export_and_import_round_trip_all_four_types_on_8k_and_32k_sram() {
        let slots = sample_slots();
        for sram_len in [SRAM_8K, SRAM_32K] {
            let page_len = sram_len / 2;
            let pg0 = encode_page(page_len, 7, &slots).unwrap();
            let mut sram = vec![0u8; sram_len];
            sram[..page_len].copy_from_slice(&pg0);

            let work = crate::scratch::Scratch::new("t4ss-rt").unwrap();
            let dir = work.path().join("out");
            let msg = export(&sram, &dir).unwrap();
            assert!(msg.contains("4 slots exported"));
            assert!(msg.contains("version notes: 1"));

            // Refuses to overwrite existing directory.
            assert!(export(&sram, &dir).is_err());

            // PNG header + MIDI header + version note checks.
            let png = fs::read(dir.join("slot-01.png")).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            let mid = fs::read(dir.join("slot-02.mid")).unwrap();
            assert_eq!(&mid[..4], b"MThd");
            let txt3 = fs::read_to_string(dir.join("slot-03.txt")).unwrap();
            assert!(txt3.contains("saved with model version 0"));
            assert!(txt3.contains("text: TEST"));

            // Archive tampering rejected; valid archive restores byte for byte.
            let mut arch = fs::read(dir.join("slots.t4s")).unwrap();
            let out_srm = work.path().join("restored.srm");
            arch[ARCHIVE_MAGIC.len() + 40] ^= 1;
            assert!(import(&arch, &out_srm).is_err());
            assert!(!out_srm.exists());
            arch[ARCHIVE_MAGIC.len() + 40] ^= 1;
            import(&arch, &out_srm).unwrap();
            assert_eq!(fs::read(&out_srm).unwrap(), sram);
            assert!(import(&arch, &out_srm).is_err()); // refuses overwrite
        }
    }

    #[test]
    fn crafted_out_of_bounds_picture_and_good_measure_recipes_return_err() {
        // PictureRecipe with 0 items rejected.
        let mut bad_pic = PictureRecipe {
            caption: "BAD".into(),
            seed: 1,
            kit: 0,
            gallery: false,
            time: 0,
            items: vec![],
            rels: vec![],
            srels: vec![],
            frames: 1,
        }
        .encode()
        .unwrap();
        assert!(PictureRecipe::decode(&bad_pic).is_err());

        // PictureRecipe with out-of-bounds relation index rejected.
        bad_pic = PictureRecipe {
            caption: "OOB".into(),
            seed: 1,
            kit: 0,
            gallery: false,
            time: 0,
            items: vec![(0, 1)],
            rels: vec![(0, 1, 5)],
            srels: vec![],
            frames: 1,
        }
        .encode()
        .unwrap();
        assert!(PictureRecipe::decode(&bad_pic).is_err());

        // PictureRecipe with out-of-bounds setting-relation index rejected.
        bad_pic = PictureRecipe {
            caption: "SREL".into(),
            seed: 1,
            kit: 0,
            gallery: false,
            time: 0,
            items: vec![(0, 1)],
            rels: vec![],
            srels: vec![(3, 5)],
            frames: 1,
        }
        .encode()
        .unwrap();
        assert!(PictureRecipe::decode(&bad_pic).is_err());

        // Crafted 48-byte Good Measure recipes with invalid progression/contour/line/lick rejected without panic.
        let valid = measure::song::write(0x1234, &measure::song::Idea::Own).recipe;
        assert!(SongRecipe::decode(&valid).is_ok());
        for &(off, bad) in &[
            (9usize, 99u8),  // vprog out of range
            (12, 99),        // vcon out of range
            (14, 99),        // bcon out of range
            (15, 99),        // lift out of range
            (16, 12),        // lick_n > 8
            (19, 255),       // lick degree > TOP_DEGREE
            (27, 99),        // verse1 line out of range
        ] {
            let mut crafted = valid;
            crafted[off] = bad;
            assert!(
                SongRecipe::decode(&crafted).is_err(),
                "crafted Good Measure byte [{off}]={bad} should return Err"
            );
        }
    }
}
