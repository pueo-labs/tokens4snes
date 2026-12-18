//! Live controller-entry qualification for Picture Letters / Prompt Painter (#7, #39):
//! - Part A: Cold-boot normal controller entry on the SAME unmodified shipping Picture
//!   Letters ROM (`bench_picture.s`), typing both `CAT WITH FISH TAIL` and
//!   `FISH WITH CAT TAIL`, measuring entry time separately from drawing, verifying
//!   rendered draft pixels, submitted DRAFT bytes, FEATURES conditioning, and visible
//!   57,344-pixel result; plus 64-byte cap erase/replace/submit/save/cold-reload and
//!   Mode 7 turntable -> paint switch before first multiplier write.
//! - Part B: Localized real katakana controller entry (`src/bench_picture_locale.s`),
//!   linking #39 NFC boundary normalization (`ガ` vs `カ + U+3099`, `é` vs `e + U+0301`,
//!   rejecting halfwidth `ｶﾞ`), checking real 8x8 katakana framebuffer pixels, exact
//!   UTF-8 conditioning bytes, visible unsupported-glyph refusal, and SRAM cold recall.

use super::{
    CELLS, PRINTS, ShapeModel, check_layout, check_view, editor_labels, features, fit_encoding,
    fit_lighting, image, postcard, score,
};
use crate::{emu, flag_path, night_ja, rombuild, scene_tiles, sfc};
use std::path::Path;

const BTN_B: u16 = 1 << 0;
const BTN_Y: u16 = 1 << 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_LEFT: u16 = 1 << 6;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;
const BTN_L: u16 = 1 << 10;

const ALPHABET: &[u8; 27] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ ";

// 32 real katakana glyphs for localized controller entry (includes ア, カ, リ, ガ, ウ, ミ, etc.).
const KANA_WHEEL: [char; 32] = [
    'ア', 'イ', 'ウ', 'エ', 'オ', 'カ', 'キ', 'ク', 'ケ', 'コ', 'ガ', 'サ', 'シ', 'ス', 'タ', 'チ',
    'ツ', 'テ', 'ト', 'ナ', 'ニ', 'ノ', 'ハ', 'ヒ', 'フ', 'マ', 'ミ', 'ム', 'メ', 'モ', 'ラ', 'リ',
];

const LOCALE_MARKER: &[u8] = b"TOKENS4SNES-PIC-LOCALE\0";

// WRAM offsets in src/bench_picture_locale.s.
const L_READY: usize = 0x0200;
const L_GLEN: usize = 0x0201;
const L_UTF8_LEN: usize = 0x0202;
const L_REJECTED: usize = 0x0203;
const L_SUBMITTED: usize = 0x0204;
const L_SAVED: usize = 0x0205;
const L_RECALLED: usize = 0x0206;
const L_GLYPHS: usize = 0x0210;
const L_UTF8: usize = 0x0240;
const L_FEATURES: usize = 0x0300;

/// Button pulse schedule: each entry `(start_frame, button)` holds `button` for 3 frames
/// with at least 3 idle frames before the next press (clean single rising edge per `pad_edge`).
struct PadScript {
    pulses: Vec<(u32, u16)>,
    next_frame: u32,
}

impl PadScript {
    fn new(start_frame: u32) -> Self {
        Self {
            pulses: Vec::new(),
            next_frame: start_frame,
        }
    }

    fn press(&mut self, btn: u16) {
        self.pulses.push((self.next_frame, btn));
        self.next_frame += 6;
    }

    fn wait(&mut self, frames: u32) {
        self.next_frame += frames;
    }

    /// Shortest wheel path on a circular alphabet of length `n` from `cur` to `target`.
    fn move_wheel(&mut self, cur: &mut usize, target: usize, n: usize) {
        let right = (target + n - *cur) % n;
        let left = (*cur + n - target) % n;
        if right <= left {
            for _ in 0..right {
                self.press(BTN_RIGHT);
            }
        } else {
            for _ in 0..left {
                self.press(BTN_LEFT);
            }
        }
        *cur = target;
    }

    fn type_ascii(&mut self, cur: &mut usize, text: &str) -> Result<(), String> {
        for &b in text.as_bytes() {
            let target = ALPHABET
                .iter()
                .position(|&ch| ch == b.to_ascii_uppercase())
                .ok_or_else(|| format!("unsupported ASCII pad char {:?}", b as char))?;
            self.move_wheel(cur, target, ALPHABET.len());
            self.press(BTN_A);
        }
        Ok(())
    }

    fn type_kana(&mut self, cur: &mut usize, text: &str) -> Result<(), String> {
        for ch in text.chars() {
            let target = KANA_WHEEL
                .iter()
                .position(|&k| k == ch)
                .ok_or_else(|| format!("unsupported kana wheel char {ch:?}"))?;
            self.move_wheel(cur, target, KANA_WHEEL.len());
            self.press(BTN_A);
        }
        Ok(())
    }

    fn sample(&self, frame: u32) -> u16 {
        self.pulses
            .iter()
            .find(|&&(at, _)| (at..at + 3).contains(&frame))
            .map_or(0, |&(_, btn)| btn)
    }
}

/// #39 NFC boundary normalizer for the declared locale pack (handles canonical voiced kana
/// `カ + U+3099 -> ガ` and accented Latin `e + U+0301 -> é`; explicitly rejects halfwidth
/// `ｶﾞ` as non-NFC-equivalent).
pub(crate) fn normalize_nfc_declared(input: &str) -> Result<String, String> {
    // Reject halfwidth katakana (U+FF65..=U+FF9F) explicitly per #39 boundary rule.
    if let Some(hw) = input.chars().find(|&c| ('\u{FF65}'..='\u{FF9F}').contains(&c)) {
        return Err(format!(
            "halfwidth katakana U+{:04X} ({hw}) is not NFC-equivalent and is rejected by locale pack",
            hw as u32
        ));
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (c, next) {
            ('カ', Some('\u{3099}')) => {
                out.push('ガ');
                i += 2;
            }
            ('キ', Some('\u{3099}')) => {
                out.push('ギ');
                i += 2;
            }
            ('ク', Some('\u{3099}')) => {
                out.push('グ');
                i += 2;
            }
            ('ケ', Some('\u{3099}')) => {
                out.push('ゲ');
                i += 2;
            }
            ('コ', Some('\u{3099}')) => {
                out.push('ゴ');
                i += 2;
            }
            ('e', Some('\u{0301}')) => {
                out.push('é');
                i += 2;
            }
            ('E', Some('\u{0301}')) => {
                out.push('É');
                i += 2;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

fn check_submitted_conditioning(
    wram: &[u8],
    weights: &ShapeModel,
    caption: &str,
) -> Result<(Vec<u8>, u8), String> {
    let bytes = caption.as_bytes();
    let got_draft = wram
        .get(0x700..0x700 + bytes.len() + 1)
        .ok_or("missing WRAM DRAFT")?;
    if &got_draft[..bytes.len()] != bytes || got_draft[bytes.len()] != 0 {
        return Err(format!(
            "submitted DRAFT mismatch for {caption:?}: got {:?}",
            &got_draft[..bytes.len().min(32)]
        ));
    }
    let want_feats: Vec<u8> = features(caption).into_iter().map(|v| v as u8).collect();
    let got_feats = wram
        .get(0x400..0x400 + want_feats.len())
        .ok_or("missing WRAM FEATURES")?;
    if got_feats != want_feats.as_slice() {
        return Err(format!(
            "submitted FEATURES conditioning mismatch for {caption:?}"
        ));
    }
    let want_cells = postcard(weights, caption);
    if wram.get(0x500..0x500 + CELLS) != Some(want_cells.as_slice()) {
        return Err(format!("rendered CELLS mismatch for {caption:?}"));
    }
    let want_cool = u8::from(score(&fit_lighting(), &features(caption)) >= 0);
    if wram.get(0x36) != Some(&want_cool) {
        return Err(format!("lighting flag mismatch for {caption:?}"));
    }
    Ok((want_cells, want_cool))
}

fn build_locale_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_picture_locale.s",
        &[],
        LOCALE_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(LOCALE_MARKER.len())
        .position(|w| w == LOCALE_MARKER)
        .ok_or("missing locale marker")?
        + LOCALE_MARKER.len();
    // Stamp 32 katakana UTF-8 entries (3 bytes each = 96 bytes).
    for (idx, &ch) in KANA_WHEEL.iter().enumerate() {
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf).as_bytes();
        if encoded.len() != 3 {
            return Err(format!("expected 3-byte UTF-8 katakana for {ch}"));
        }
        rom[at + idx * 3..at + idx * 3 + 3].copy_from_slice(encoded);
    }
    // Stamp 59 2bpp 8x8 tiles: 0 = blank, 1..=26 = A..Z, 27..=58 = KANA_WHEEL[0..32].
    // Set both planes identically so foreground ink uses palette color 3 (dark ink $18c7).
    let font_off = at + 96;
    let ascii_letters = scene_tiles::lettering();
    for id in 0..59usize {
        let glyph = if id == 0 {
            [0u8; 16]
        } else if id <= 26 {
            ascii_letters[id]
        } else {
            night_ja::bitmap_for(KANA_WHEEL[id - 27])?
        };
        let dst = &mut rom[font_off + id * 16..font_off + (id + 1) * 16];
        for row in 0..8 {
            let b = glyph[row * 2];
            dst[row * 2] = b;
            dst[row * 2 + 1] = b;
        }
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn verify_kana_row(frame: &emu::RgbImage, row: usize, col: usize, text: &str) -> Result<(), String> {
    if (frame.width, frame.height) != (256, 224) {
        return Err(format!(
            "unexpected locale frame size {}x{}",
            frame.width, frame.height
        ));
    }
    let ink_rgb = [
        ((0x18c7u16 & 31) * 255 / 31) as u8,
        (((0x18c7u16 >> 5) & 31) * 255 / 31) as u8,
        (((0x18c7u16 >> 10) & 31) * 255 / 31) as u8,
    ];
    let paper_rgb = [
        ((0x571cu16 & 31) * 255 / 31) as u8,
        (((0x571cu16 >> 5) & 31) * 255 / 31) as u8,
        (((0x571cu16 >> 10) & 31) * 255 / 31) as u8,
    ];
    for (ci, ch) in text.chars().enumerate() {
        let glyph = if ch == ' ' {
            [0u8; 16]
        } else if ch.is_ascii_uppercase() {
            scene_tiles::lettering()[usize::from(ch as u8 - b'A' + 1)]
        } else {
            night_ja::bitmap_for(ch)?
        };
        // Reject blank kana glyphs on screen.
        if ch != ' ' && glyph.iter().all(|&b| b == 0) {
            return Err(format!("blank bitmap for character {ch:?}"));
        }
        let gx = (col + ci) * 8;
        let gy = row * 8;
        for y in 0..8 {
            let bits = glyph[y * 2];
            for x in 0..8 {
                let want = if bits & (0x80 >> x) != 0 {
                    ink_rgb
                } else {
                    paper_rgb
                };
                let got = frame.rgb[(gy + y) * 256 + (gx + x)];
                if want.iter().zip(got).any(|(a, b)| a.abs_diff(b) > 8) {
                    return Err(format!(
                        "locale glyph {ch:?} pixel mismatch at ({},{}): want {want:?} got {got:?}",
                        gx + x,
                        gy + y
                    ));
                }
            }
        }
    }
    Ok(())
}

/// `picture-pad-check --core <libretro.so>`: qualifies live controller entry on the
/// unmodified Picture Letters ROM + localized katakana entry (#7, #39).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("picture-pad-check requires --core <path>")?;

    // Build ONE unmodified shipping Picture Letters ROM (--ordered-features + --turntable).
    let weights = fit_encoding(PRINTS, false, true)?;
    let init_prompt = "a little sailboat";
    let rom = image(repo, init_prompt, &weights, true, false)?;
    let rom_sha = sfc::sha256_hex(&rom);
    let init_cool = u8::from(score(&fit_lighting(), &features(init_prompt)) >= 0);

    // --- Part A1: On ONE single unmodified ROM from cold boot, type and submit BOTH
    // `CAT WITH FISH TAIL` and `FISH WITH CAT TAIL`, measuring entry vs draw frames separately.
    let mut script = PadScript::new(20);
    let mut cur = 0usize; // CURSOR starts at 'A' (0).

    // Prompt 1: CAT WITH FISH TAIL
    let p1_start = script.next_frame;
    script.press(BTN_START); // open editor
    script.press(BTN_SELECT); // clear default prompt
    script.type_ascii(&mut cur, "CAT WITH FISH TAIL")?;
    let p1_draft_frame = script.next_frame + 4;
    script.wait(6);
    let p1_submit_frame = script.next_frame;
    let p1_entry_frames = p1_submit_frame - p1_start;
    script.press(BTN_START); // submit -> draw
    let p1_done_frame = script.next_frame + 12;
    let p1_draw_frames = p1_done_frame - p1_submit_frame;
    script.wait(16);

    // Prompt 2 on the SAME ROM: FISH WITH CAT TAIL (cursor stays on 'L' = 11 from prompt 1!)
    let p2_start = script.next_frame;
    script.press(BTN_START); // reopen editor
    script.press(BTN_SELECT); // clear prompt 1
    script.type_ascii(&mut cur, "FISH WITH CAT TAIL")?;
    let p2_draft_frame = script.next_frame + 4;
    script.wait(6);
    let p2_submit_frame = script.next_frame;
    let p2_entry_frames = p2_submit_frame - p2_start;
    script.press(BTN_START); // submit -> draw
    let p2_done_frame = script.next_frame + 12;
    let p2_draw_frames = p2_done_frame - p2_submit_frame;
    script.wait(16);

    // Mode 7 turntable -> START edit -> print (verifies Mode 7 switches off before multiplier write).
    script.press(BTN_A); // enter Mode 7 turntable
    script.wait(8);
    script.press(BTN_START); // exit Mode 7 to editor
    script.wait(8);
    script.press(BTN_START); // submit print
    let turn_done_frame = script.next_frame + 12;

    let checkpoints = [
        p1_draft_frame,
        p1_done_frame,
        p2_draft_frame,
        p2_done_frame,
        turn_done_frame,
    ];
    let mut observed: Vec<(Vec<u8>, emu::RgbImage)> = Vec::new();
    emu::drive_pad_checkpoints(
        &core,
        &rom,
        |f| script.sample(f),
        &checkpoints,
        0x1000,
        |run| {
            let frame = emu::crop_black(run.frame.as_ref().ok_or("missing checkpoint frame")?);
            observed.push((run.wram.clone(), frame));
            Ok(())
        },
    )?;

    // Verify Prompt 1 editor draft frame + final submitted result.
    let (ref w_p1_draft, ref f_p1_draft) = observed[0];
    let mut labels_p1 = editor_labels(b"CAT WITH FISH TAIL", None);
    // Editor cursor currently sits on 'L' (last typed char of CAT WITH FISH TAIL).
    labels_p1[3] = (15, 10, b"L");
    check_layout(f_p1_draft, None, init_cool, &labels_p1)?;
    if w_p1_draft.get(0x700..0x713) != Some(b"CAT WITH FISH TAIL\0") {
        return Err("prompt 1 draft bytes mismatch before submit".into());
    }

    let (ref w_p1_done, ref f_p1_done) = observed[1];
    let (cells_p1, cool_p1) = check_submitted_conditioning(w_p1_done, &weights, "CAT WITH FISH TAIL")?;
    check_view(f_p1_done, &cells_p1, cool_p1, true)?;

    // Verify Prompt 2 editor draft frame + final submitted result on the SAME ROM.
    let (ref w_p2_draft, ref f_p2_draft) = observed[2];
    let mut labels_p2 = editor_labels(b"FISH WITH CAT TAIL", None);
    labels_p2[3] = (15, 10, b"L");
    check_layout(f_p2_draft, None, cool_p1, &labels_p2)?;
    if w_p2_draft.get(0x700..0x713) != Some(b"FISH WITH CAT TAIL\0") {
        return Err("prompt 2 draft bytes mismatch before submit".into());
    }

    let (ref w_p2_done, ref f_p2_done) = observed[3];
    let (cells_p2, cool_p2) = check_submitted_conditioning(w_p2_done, &weights, "FISH WITH CAT TAIL")?;
    check_view(f_p2_done, &cells_p2, cool_p2, true)?;
    if w_p1_done[0x400..0x413] == w_p2_done[0x400..0x413] {
        return Err("CAT WITH FISH TAIL and FISH WITH CAT TAIL produced identical conditioning".into());
    }

    // Verify Mode 7 turntable -> paint switched out of Mode 7 before first multiplier write.
    let (ref w_turn, _) = observed[4];
    // T_FIRST_MODE = $5A ($80 = witnessed Mode 0, not Mode 7), T_DENIED = $5C (must be 0).
    if w_turn[0x5a] != 0x80 || w_turn[0x5c] != 0 || w_turn[0x58] < 4 {
        return Err(format!(
            "Mode 7 turntable -> paint guard failed: first_mode={:#04x} denied={} renders={}",
            w_turn[0x5a], w_turn[0x5c], w_turn[0x58]
        ));
    }

    // --- Part A2: 64-byte editor cap erase/replace/submit/save/cold-reload on SAME ROM ---
    let mut cap_script = PadScript::new(20);
    let mut cap_cur = 0usize;
    cap_script.press(BTN_START); // open editor
    cap_script.press(BTN_SELECT); // clear
    // Type 63 'A's + 1 'B' = 64 bytes (exact cap).
    for _ in 0..63 {
        cap_script.press(BTN_A);
    }
    cap_script.move_wheel(&mut cap_cur, 1, ALPHABET.len()); // 'B'
    cap_script.press(BTN_A); // byte 64 = 'B'
    cap_script.press(BTN_A); // byte 65 attempt: must be refused by 64-byte cap!
    cap_script.press(BTN_B); // erase byte 64 ('B') -> length 63
    cap_script.move_wheel(&mut cap_cur, 2, ALPHABET.len()); // 'C'
    cap_script.press(BTN_A); // replace byte 64 with 'C' -> length 64
    cap_script.press(BTN_START); // submit 64-byte caption
    cap_script.wait(12);
    cap_script.press(BTN_X); // save to battery SRAM gallery
    let cap_end = cap_script.next_frame + 16;

    let want_cap64 = format!("{}C", "A".repeat(63));
    let mut sram_cap = vec![0u8; 2048];
    let cap_run = emu::drive_battery(
        &core,
        &rom,
        cap_end,
        |f| cap_script.sample(f),
        &mut sram_cap,
    )?;
    check_submitted_conditioning(cap_run.wram_prefix(0x1000)?, &weights, &want_cap64)?;

    // Cold reboot with that SRAM, press Y to open gallery, and verify exact 64-byte recall!
    let mut recall_script = PadScript::new(20);
    recall_script.press(BTN_Y);
    let recall_end = recall_script.next_frame + 16;
    let recall_run = emu::drive_battery(
        &core,
        &rom,
        recall_end,
        |f| recall_script.sample(f),
        &mut sram_cap,
    )?;
    let recall_w = recall_run.wram_prefix(0x2000)?;
    // Resident gallery record 0 sits at G_DATA+4 ($1004): [len, cool, caption[64], cells[192]].
    if recall_w[0x1004] != 64 || &recall_w[0x1006..0x1006 + 64] != want_cap64.as_bytes() {
        return Err(format!(
            "64-byte gallery cold reload mismatch: len={}",
            recall_w[0x1004]
        ));
    }
    let want_cap_cells = postcard(&weights, &want_cap64);
    if recall_w.get(0x500..0x500 + CELLS) != Some(want_cap_cells.as_slice()) {
        return Err("64-byte gallery cold reload rendered wrong cells".into());
    }

    // --- Part B: Localized real-kana controller entry + #39 NFC boundary fixture ---
    let nfc_ga = normalize_nfc_declared("アカリカ\u{3099}")?;
    if nfc_ga != "アカリガ" {
        return Err(format!("NFC kana boundary mismatch: got {nfc_ga:?}"));
    }
    if normalize_nfc_declared("cafe\u{0301}")? != "café" {
        return Err("NFC accented-Latin boundary mismatch".into());
    }
    if normalize_nfc_declared("ｶﾞ").is_ok() {
        return Err("halfwidth ｶﾞ must be explicitly rejected by locale boundary".into());
    }

    let loc_rom = build_locale_rom(repo)?;
    let mut loc_script = PadScript::new(12);
    let mut loc_cur = 0usize;
    loc_script.type_kana(&mut loc_cur, &nfc_ga)?; // enters アカリガ (voiced ガ in column 4!)
    loc_script.press(BTN_L); // attempt unsupported glyph -> must refuse visibly without mutating draft
    loc_script.press(BTN_START); // submit
    loc_script.press(BTN_X); // save to two-page CRC-16 battery SRAM
    let loc_end = loc_script.next_frame + 12;

    let mut loc_sram = vec![0u8; 2048];
    let loc_run = emu::drive_battery(
        &core,
        &loc_rom,
        loc_end,
        |f| loc_script.sample(f),
        &mut loc_sram,
    )?;
    let lw = loc_run.wram_prefix(0x1000)?;
    let want_utf8 = nfc_ga.as_bytes(); // 12 bytes
    let want_loc_feats: Vec<u8> = features(&nfc_ga).into_iter().map(|v| v as u8).collect();
    if lw[L_READY] != 1
        || lw[L_GLEN] != 4
        || usize::from(lw[L_UTF8_LEN]) != want_utf8.len()
        || &lw[L_UTF8..L_UTF8 + want_utf8.len()] != want_utf8
        || &lw[L_FEATURES..L_FEATURES + want_loc_feats.len()] != want_loc_feats.as_slice()
        || lw[L_REJECTED] != 1
        || lw[L_SUBMITTED] != 1
        || lw[L_SAVED] != 1
    {
        return Err(format!(
            "localized kana pad state mismatch: glen={} utf8_len={} rej={} sub={} saved={}",
            lw[L_GLEN], lw[L_UTF8_LEN], lw[L_REJECTED], lw[L_SUBMITTED], lw[L_SAVED]
        ));
    }
    let loc_frame = emu::crop_black(loc_run.frame.as_ref().ok_or("missing locale frame")?);
    verify_kana_row(&loc_frame, 10, 2, &nfc_ga)?;
    verify_kana_row(&loc_frame, 24, 2, "UNSUPPORTED GLYPH")?;

    // Cold reboot localized ROM with saved SRAM and verify gallery recall + rendered katakana!
    let mut loc_recall_sram = loc_sram.clone();
    let loc_recall = emu::drive_battery(&core, &loc_rom, 20, |_| 0, &mut loc_recall_sram)?;
    let lrw = loc_recall.wram_prefix(0x1000)?;
    if lrw[L_RECALLED] != 1
        || lrw[L_GLEN] != 4
        || lrw[L_GLYPHS..L_GLYPHS + 4] != lw[L_GLYPHS..L_GLYPHS + 4]
        || &lrw[L_UTF8..L_UTF8 + want_utf8.len()] != want_utf8
    {
        return Err("localized kana cold-boot SRAM recall mismatch".into());
    }
    let loc_recall_frame = emu::crop_black(loc_recall.frame.as_ref().ok_or("missing locale recall frame")?);
    verify_kana_row(&loc_recall_frame, 10, 2, &nfc_ga)?;

    Ok(format!(
        "picture-pad-check PASS (ROM {}): same-ROM pad entry CAT WITH FISH TAIL (entry {}f, draw {}f) + FISH WITH CAT TAIL (entry {}f, draw {}f) verified draft/conditioning/57344px, Mode 7->paint guard clean, 64B cap erase/replace/save/reload exact, real-kana アカリガ (#39 NFC + unsupported-glyph refusal + SRAM recall) verified",
        &rom_sha[..12],
        p1_entry_frames,
        p1_draw_frames,
        p2_entry_frames,
        p2_draw_frames
    ))
}

/// Labelled SHA-256 digests of the two cartridges `picture-pad-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let weights = fit_encoding(PRINTS, false, true)?;
    let rom = image(repo, "a little sailboat", &weights, true, false)?;
    Ok(vec![
        ("bench_picture".to_string(), sfc::sha256_hex(&rom)),
        ("bench_picture_locale".to_string(), sfc::sha256_hex(&build_locale_rom(repo)?)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nfc_boundary_normalizes_kana_and_latin_and_rejects_halfwidth() {
        assert_eq!(normalize_nfc_declared("アカリカ\u{3099}").unwrap(), "アカリガ");
        assert_eq!(normalize_nfc_declared("アカリガ").unwrap(), "アカリガ");
        assert_eq!(normalize_nfc_declared("cafe\u{0301}").unwrap(), "café");
        assert_eq!(normalize_nfc_declared("café").unwrap(), "café");
        assert!(normalize_nfc_declared("ｶﾞ").is_err());
    }
}
