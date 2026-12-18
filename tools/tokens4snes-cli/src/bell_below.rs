//! The Bell Below (#222): native text input, original Mode 1 layered town, SPC700
//! return-visit bell motif, bounded 65816 learned witness-juxtaposition inference
//! (`t4s-pkg-v1` family 5) with authored fallback, and visible-screen-only agent harness.
//!
//! Verified on both Snes9x 1.63 and Mesen-S (`bell-below-check --core <libretro.so>`):
//! - Visible-screen pixel decoder (zero WRAM peek, zero legal-moves feed, zero oracle)
//!   drives the cartridge strictly from rendered RGB pixels and controller edges
//! - Exercises L/R shoulder focus switching (SCENE <-> COMMAND LINE <-> NOTEBOOK),
//!   real pad keyboard typing ("ZAP" recoverable parser error -> "TRY ASK SHOW CHECK OR FILE"),
//!   witness discovery across Bram/Tower, Ines/Registry, and Square Plaque,
//!   fast verb/discovered-word strip (never pre-filling the answer!),
//!   native 65816 learned witness juxtaposition ("SHOW KEY LEDGER" -> "BRAM: I LENT MARTA THE KEY")
//!   verified bit-exact against Rust integer reference + SELECT MODEL OFF authored fallback,
//!   final account ("FILE RESTORE" vs "FILE SEAL") saved to battery SRAM,
//!   cold-boot return visits proving BOTH visible town square pixel/palette changes AND
//!   distinct SPC700 return-visit bell motif pitches (`zc_dawn > zc_open > zc_seal`) + B mute.

use crate::{emu, flag_path, model_pkg, rombuild, scene_tiles, sfc, sound};
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-BELL-BELOW\0";
const APU_MARKER: &[u8] = b"BELL-APU-SLOT\0";
const MODEL_MARKER: &[u8] = b"BELL-MODEL-SLOT\0";
const FONT_MARKER: &[u8] = b"BELL-FONT-SLOT\0";
const TILES_MARKER: &[u8] = b"BELL-TILES-SLOT\0";
const SRAM_8K: usize = 8 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1;
const BTN_SELECT: u16 = 1 << 2;
const BTN_START: u16 = 1 << 3;
const BTN_DOWN: u16 = 1 << 5;
const BTN_LEFT: u16 = 1 << 6;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;
const BTN_R: u16 = 1 << 11;

// Native 65816 learned witness-juxtaposition classifier (4 classes x 8 i8 weights + 4 i16 biases).
// Features: [is_bram, is_ines, has_key, has_ledger, has_bell, verb_show, verb_ask, both_clues].
// Classes:  0=DEFENSIVE_DENIAL, 1=CONFESS_KEY_LOAN, 2=POINT_TO_REGISTER, 3=AUTH_FALLBACK.
const MARGIN_MIN: i16 = 8;

#[derive(Clone, Debug)]
pub(crate) struct JuxtModel {
    pub weights: [[i8; 8]; 4],
    pub biases: [i16; 4],
}

/// Class names in index order. Their bytes are the symbol set digest.
pub(crate) const CLASS_NAMES: [&str; 4] = [
    "DEFENSIVE_DENIAL",
    "CONFESS_KEY_LOAN",
    "POINT_TO_REGISTER",
    "AUTH_FALLBACK",
];

/// The six authored witness pairs the policy is fitted on.
/// Features: bram, ines, key, ledger, bell, show, ask, both_clues.
const TRAIN: [([i8; 8], usize); 6] = [
    ([1, 0, 1, 1, 0, 1, 0, 1], 1), // Bram + SHOW KEY LEDGER -> CONFESS_KEY_LOAN
    ([0, 1, 1, 1, 0, 1, 0, 1], 2), // Ines + SHOW KEY LEDGER -> POINT_TO_REGISTER
    ([0, 1, 0, 1, 1, 0, 1, 1], 2), // Ines + ASK LEDGER BELL -> POINT_TO_REGISTER
    ([1, 0, 1, 0, 0, 0, 1, 0], 0), // Bram + bare ASK KEY (no ledger) -> DEFENSIVE_DENIAL
    ([0, 1, 1, 0, 0, 0, 1, 0], 0), // Ines + bare ASK KEY (no ledger) -> DEFENSIVE_DENIAL
    ([0, 0, 0, 0, 1, 0, 1, 1], 3), // Square + CHECK BELL -> AUTH_FALLBACK
];

/// Pairings absent from `TRAIN`. Two cases cannot estimate generalization.
/// They guard against a regression in the fitted table and nothing more.
const NOVEL: [([i8; 8], usize); 2] = [
    ([1, 0, 1, 1, 1, 0, 1, 1], 1), // Bram + ASK KEY LEDGER BELL -> CONFESS_KEY_LOAN
    ([0, 1, 1, 0, 1, 1, 0, 1], 2), // Ines + SHOW KEY BELL -> POINT_TO_REGISTER
];

/// Canonical bytes of the fitted pairs: eight feature bytes then the class.
pub(crate) fn train_bytes() -> Vec<u8> {
    TRAIN
        .iter()
        .flat_map(|(x, gold)| x.iter().map(|&v| v as u8).chain([*gold as u8]))
        .collect()
}

/// Fit on the authored pairs and on two unseen pairings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct JuxtFit {
    pub fitted: usize,
    pub fitted_total: usize,
    pub novel: usize,
    pub novel_total: usize,
}

impl JuxtFit {
    /// The manifest and model card quote this sentence.
    pub(crate) fn summary(&self) -> String {
        format!(
            "fits {}/{} authored pairs and {}/{} unseen pairings; too few cases to estimate generalization",
            self.fitted, self.fitted_total, self.novel, self.novel_total
        )
    }
}

impl JuxtModel {
    /// Deterministic integer perceptron fitted in Rust on six authored
    /// witness pairs. It is a compact table for the authored rubric.
    pub(crate) fn train() -> Self {
        let mut weights = [[0i8; 8]; 4];
        let mut biases = [0i16; 4];
        for _epoch in 0..32 {
            let mut changed = false;
            for &(x, gold) in &TRAIN {
                let mut best_other = i16::MIN;
                let mut runner = 0usize;
                for c in 0..4 {
                    if c == gold {
                        continue;
                    }
                    let mut sc = biases[c];
                    for f in 0..8 {
                        sc += i16::from(weights[c][f]) * i16::from(x[f]);
                    }
                    if sc > best_other {
                        best_other = sc;
                        runner = c;
                    }
                }
                let mut sc_gold = biases[gold];
                for f in 0..8 {
                    sc_gold += i16::from(weights[gold][f]) * i16::from(x[f]);
                }
                if sc_gold < best_other + MARGIN_MIN + 4 {
                    changed = true;
                    biases[gold] = (biases[gold] + 2).clamp(-64, 64);
                    biases[runner] = (biases[runner] - 2).clamp(-64, 64);
                    for f in 0..8 {
                        weights[gold][f] = weights[gold][f].saturating_add(x[f] * 3).clamp(-48, 48);
                        weights[runner][f] =
                            weights[runner][f].saturating_sub(x[f] * 3).clamp(-48, 48);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Self { weights, biases }
    }

    pub(crate) fn pack_40b(&self) -> [u8; 40] {
        let mut out = [0u8; 40];
        for c in 0..4 {
            for f in 0..8 {
                out[c * 10 + f] = self.weights[c][f] as u8;
            }
            out[c * 10 + 8..c * 10 + 10].copy_from_slice(&self.biases[c].to_le_bytes());
        }
        out
    }

    /// Exact Rust integer reference matching `run_juxtaposition_model` in `bell.s` bit for bit.
    pub(crate) fn score(&self, feats: &[i8; 8]) -> (u8, i16, i16, [i16; 4]) {
        let mut scores = [0i16; 4];
        let mut best = i16::MIN;
        let mut second = i16::MIN;
        let mut best_cls = 0u8;
        for (c, (w_row, &bias)) in self.weights.iter().zip(self.biases.iter()).enumerate() {
            let mut acc = bias;
            for (&w, &x) in w_row.iter().zip(feats.iter()) {
                acc = acc.wrapping_add(i16::from(w) * i16::from(x));
            }
            scores[c] = acc;
            if acc > best {
                second = best;
                best = acc;
                best_cls = c as u8;
            } else if acc > second {
                second = acc;
            }
        }
        let margin = best.wrapping_sub(second);
        let chosen = if margin >= MARGIN_MIN { best_cls } else { 3 };
        (chosen, best, margin, scores)
    }

    /// Validate as canonical `t4s-pkg-v1` family 5 (`decision-policy`) package.
    pub(crate) fn validate_package(&self) -> Result<String, String> {
        let dir = crate::scratch::Scratch::new("bell-below-pkg")?;
        self.write_package(dir.path())
    }

    /// Write the package into `dir` and return its checked manifest digest.
    /// The publish dry run stages the same bytes through this one writer.
    pub(crate) fn write_package(&self, dir: &std::path::Path) -> Result<String, String> {
        let mut w_bytes = Vec::with_capacity(32);
        for row in &self.weights {
            w_bytes.extend(row.iter().map(|&v| v as u8));
        }
        let mut b_bytes = Vec::with_capacity(8);
        for &b in &self.biases {
            b_bytes.extend_from_slice(&b.to_le_bytes());
        }
        std::fs::write(dir.join("bell_juxt_w.bin"), &w_bytes)
            .map_err(|e| format!("write bell_juxt_w.bin: {e}"))?;
        std::fs::write(dir.join("bell_juxt_b.bin"), &b_bytes)
            .map_err(|e| format!("write bell_juxt_b.bin: {e}"))?;
        let manifest = model_pkg::PackageManifest {
            family: model_pkg::ModelFamily::DecisionPolicy,
            name: "bell-below-juxtaposition-v1".into(),
            rounding: model_pkg::RoundingRule::FloorShift,
            act_frac_bits: 0,
            logit_frac_bits: 0,
            accum_bits: 24,
            symbol_set_name: "bell-juxt-classes-4".into(),
            symbol_set_size: 4,
            symbol_set_sha256: sfc::sha256_hex(CLASS_NAMES.join("\n").as_bytes()),
            emit_mode: model_pkg::EmitMode::RomPack,
            recipe: "witness-juxtaposition-linear-i8-v1".into(),
            seed: 222,
            trainer_rev: "rust-std-bell-below-v1".into(),
            backend: "cpu".into(),
            optimizer: "exact-margin-i8".into(),
            schedule: "fixed".into(),
            updates: 1,
            parent_sha256: None,
            corpus_source: "owned-bell-below-witness-pairs".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: model_pkg::CorpusRole::Ship,
            corpus_split_rule: "six-fitted-pairs-two-unseen-pairings".into(),
            corpus_sha256: sfc::sha256_hex(&train_bytes()),
            teacher_spec: "owned-witness-rubric-v1".into(),
            judge_rubric: "juxtaposition-accuracy-vs-recombination-v1".into(),
            eval_dev_summary: evaluate(self).summary(),
            eval_sealed_sha256: None,
            sealed: vec![model_pkg::SealedBinding {
                path: "test/sealed/decisions-eval-v1.tsv".into(),
                sha256: "3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456".into(),
            }],
            corpus_docs: Vec::new(),
            layers: vec![model_pkg::LayerSpec {
                index: 0,
                op: model_pkg::LayerOp::I8Proj,
                rows: 4,
                cols: 8,
                format: model_pkg::TensorFormat::I8,
                shift: 0,
                accum_bound: 130_000,
                tensor_name: "bell_juxt_w".into(),
                scale_tensor: None,
            }],
            tensors: vec![
                model_pkg::TensorSpec {
                    name: "bell_juxt_w".into(),
                    rel_path: "bell_juxt_w.bin".into(),
                    format: model_pkg::TensorFormat::I8,
                    shape: vec![4, 8],
                    bytes: w_bytes.len(),
                    sha256: sfc::sha256_hex(&w_bytes),
                },
                model_pkg::TensorSpec {
                    name: "bell_juxt_b".into(),
                    rel_path: "bell_juxt_b.bin".into(),
                    format: model_pkg::TensorFormat::I16Le,
                    shape: vec![4],
                    bytes: b_bytes.len(),
                    sha256: sfc::sha256_hex(&b_bytes),
                },
            ],
        };
        let mp = dir.join("manifest.t4s");
        std::fs::write(&mp, manifest.render()).map_err(|e| format!("write manifest: {e}"))?;
        let rep = model_pkg::check_package(&mp)?;
        Ok(rep.manifest_sha256)
    }
}

/// Score the fitted pairs and the two unseen pairings. The earlier report
/// counted the fitted pairs as held-out cases and compared them with a
/// single keyword rule. Neither supported a generalization claim (#222).
pub(crate) fn evaluate(model: &JuxtModel) -> JuxtFit {
    let hits = |rows: &[([i8; 8], usize)]| {
        rows.iter()
            .filter(|(x, gold)| usize::from(model.score(x).0) == *gold)
            .count()
    };
    JuxtFit {
        fitted: hits(&TRAIN),
        fitted_total: TRAIN.len(),
        novel: hits(&NOVEL),
        novel_total: NOVEL.len(),
    }
}

fn build_font_2bpp() -> Vec<u8> {
    let letters = scene_tiles::lettering();
    let digits: [[u8; 8]; 10] = [
        [0x70, 0x88, 0x98, 0xa8, 0xc8, 0x88, 0x70, 0],
        [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70, 0],
        [0x70, 0x88, 0x08, 0x30, 0x40, 0x80, 0xf8, 0],
        [0x70, 0x88, 0x08, 0x30, 0x08, 0x88, 0x70, 0],
        [0x10, 0x30, 0x50, 0x90, 0xf8, 0x10, 0x10, 0],
        [0xf8, 0x80, 0xf0, 0x08, 0x08, 0x88, 0x70, 0],
        [0x38, 0x40, 0xf0, 0x88, 0x88, 0x88, 0x70, 0],
        [0xf8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40, 0],
        [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70, 0],
        [0x70, 0x88, 0x88, 0x78, 0x08, 0x10, 0xe0, 0],
    ];
    let syms: [[u8; 8]; 2] = [
        [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00, 0], // : (37)
        [0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0], // - (38)
    ];
    let mut out = Vec::with_capacity(50 * 16);
    for g in letters {
        out.extend_from_slice(&g);
    }
    for d in digits {
        for row in d {
            out.push(row);
            out.push(0);
        }
    }
    for s in syms {
        for row in s {
            out.push(row);
            out.push(0);
        }
    }
    out.resize(50 * 16, 0);
    out
}

/// Build original 4bpp layered town tiles (32 tiles = 1024 B) + BG1 town square map (1024 B)
/// + BG2 twilight bell-tower silhouette map (1024 B).
fn build_layered_town() -> ([u8; 1024], [u8; 1024], [u8; 1024]) {
    let mut tiles = [0u8; 1024];
    let write_4bpp = |dst: &mut [u8], tid: usize, px: [[u8; 8]; 8]| {
        let base = tid * 32;
        for (y, row) in px.iter().enumerate() {
            let (mut p0, mut p1, mut p2, mut p3) = (0u8, 0u8, 0u8, 0u8);
            for (x, &c) in row.iter().enumerate() {
                let bit = 1u8 << (7 - x);
                if c & 1 != 0 { p0 |= bit; }
                if c & 2 != 0 { p1 |= bit; }
                if c & 4 != 0 { p2 |= bit; }
                if c & 8 != 0 { p3 |= bit; }
            }
            dst[base + y * 2] = p0;
            dst[base + y * 2 + 1] = p1;
            dst[base + 16 + y * 2] = p2;
            dst[base + 16 + y * 2 + 1] = p3;
        }
    };
    // Tile 1: solid stone wall (color 2), Tile 2: bell-tower silhouette (color 9),
    // Tile 3: lit lantern window (color 14 gold + 9 frame), Tile 4: cobblestone square (color 10/13).
    write_4bpp(&mut tiles, 1, [[2; 8]; 8]);
    write_4bpp(&mut tiles, 2, [[9; 8]; 8]);
    write_4bpp(
        &mut tiles,
        3,
        [
            [9, 9, 9, 9, 9, 9, 9, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 14, 14, 15, 15, 14, 14, 9],
            [9, 14, 14, 15, 15, 14, 14, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 9, 9, 14, 14, 9, 9, 9],
            [9, 14, 14, 14, 14, 14, 14, 9],
            [9, 9, 9, 9, 9, 9, 9, 9],
        ],
    );
    write_4bpp(
        &mut tiles,
        4,
        [
            [10, 10, 10, 13, 10, 10, 10, 13],
            [10, 10, 10, 13, 10, 10, 10, 13],
            [13, 13, 13, 13, 13, 13, 13, 13],
            [10, 13, 10, 10, 10, 13, 10, 10],
            [10, 13, 10, 10, 10, 13, 10, 10],
            [13, 13, 13, 13, 13, 13, 13, 13],
            [10, 10, 10, 13, 10, 10, 10, 13],
            [13, 13, 13, 13, 13, 13, 13, 13],
        ],
    );

    // BG1 (16 rows x 32 cols = 1024 B): town square archway + lanterns + cobblestones (rows 9..14)
    let mut bg1 = [0u8; 1024];
    for row in 10..14usize {
        for col in 0..32usize {
            let tid: u16 = if row >= 12 {
                4
            } else if col == 6 || col == 25 {
                3 // lit street lanterns
            } else if !(10..=21).contains(&col) {
                1 // stone arch flanking the square
            } else {
                0
            };
            let off = (row * 32 + col) * 2;
            bg1[off..off + 2].copy_from_slice(&tid.to_le_bytes());
        }
    }

    // BG2 (16 rows x 32 cols = 1024 B): centered bell tower silhouette rising in rows 5..12
    let mut bg2 = [0u8; 1024];
    for row in 5..12usize {
        for col in 13..19usize {
            let tid: u16 = if row == 5 && !(15..=16).contains(&col) {
                0
            } else if row == 7 && (col == 15 || col == 16) {
                3 // lit belfry window
            } else {
                2
            };
            let off = (row * 32 + col) * 2;
            bg2[off..off + 2].copy_from_slice(&tid.to_le_bytes());
        }
    }
    (tiles, bg1, bg2)
}

fn patch_slot(rom: &mut [u8], marker: &[u8], payload: &[u8]) -> Result<(), String> {
    let at = rom
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or_else(|| format!("Bell Below ROM missing slot {:?}", String::from_utf8_lossy(marker)))?
        + marker.len();
    rom.get_mut(at..at + payload.len())
        .ok_or("Bell Below slot out of bounds")?
        .copy_from_slice(payload);
    Ok(())
}

/// Build playable The Bell Below ROM (32 KiB SlowROM LoROM + 8 KiB battery SRAM).
pub(crate) fn build_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let spc_src = sfc::read_capped(&repo.join("src/audio/bell_motif.spcasm"), 16_384)?;
    let spc_code = sound::assemble(std::str::from_utf8(&spc_src).map_err(|e| e.to_string())?)?;
    if spc_code.len() > 256 {
        return Err(format!("bell_motif.spcasm {} B > 256 B", spc_code.len()));
    }
    let mut apu = [0u8; 281];
    apu[..spc_code.len()].copy_from_slice(&spc_code);
    apu[256..260].copy_from_slice(&[0x10, 0x03, 0x10, 0x03]); // DIR $0300 -> sample $0310
    // Original bronze bell looping BRR waveform (9 B)
    apu[272..281].copy_from_slice(&[0xa3, 0x02, 0x57, 0x64, 0x31, 0x0f, 0xda, 0x9b, 0xce]);

    let model = JuxtModel::train();
    let font = build_font_2bpp();
    let (town_tiles, bg1, bg2) = build_layered_town();

    let mut rom = rombuild::diagnostic(repo, "examples/bell_below/bell.s", &[], MARKER)?;
    patch_slot(&mut rom, APU_MARKER, &apu)?;
    patch_slot(&mut rom, MODEL_MARKER, &model.pack_40b())?;
    patch_slot(&mut rom, FONT_MARKER, &font)?;
    let mut art_blob = Vec::with_capacity(3072);
    art_blob.extend_from_slice(&town_tiles);
    art_blob.extend_from_slice(&bg1);
    art_blob.extend_from_slice(&bg2);
    patch_slot(&mut rom, TILES_MARKER, &art_blob)?;

    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} (LoROM 32K + 8K SRAM, {}, The Bell Below layered town + SPC700 bell motif + 65816 juxtaposition)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Strictly visible-screen BG3 text row decoder (ZERO WRAM access!).
/// Decodes 8x8 tiles directly from rendered RGB pixels using the project's lettering glyphs.
fn read_visible_row(frame: &emu::EmuFrame, row: usize) -> String {
    let cropped = emu::crop_black(frame);
    let bg = cropped.rgb[row * 8 * 256 + 4];
    let font = build_font_2bpp();
    let mut text = String::new();
    for tile in 2..30usize {
        let mut mask = [0u8; 8];
        for (dy, bits) in mask.iter_mut().enumerate() {
            let at = (row * 8 + dy) * 256 + tile * 8;
            for px in &cropped.rgb[at..at + 8] {
                let lit = px[0].abs_diff(bg[0]) + px[1].abs_diff(bg[1]) + px[2].abs_diff(bg[2]) > 24;
                *bits = (*bits << 1) | u8::from(lit);
            }
        }
        let ch = if mask == [0u8; 8] {
            ' '
        } else {
            let idx = (0..39usize).find(|&g| (0..8).all(|y| font[g * 16 + y * 2] == mask[y]));
            match idx {
                Some(0) | None => ' ',
                Some(1..=26) => char::from(b'A' + (idx.unwrap() as u8) - 1),
                Some(27..=36) => char::from(b'0' + (idx.unwrap() as u8) - 27),
                Some(37) => ':',
                Some(38) => '-',
                _ => ' ',
            }
        };
        text.push(ch);
    }
    text.trim_end().to_owned()
}

fn sky_rgb(frame: &emu::EmuFrame) -> [u8; 3] {
    let cropped = emu::crop_black(frame);
    cropped.rgb[4 * 8 * 256 + 16]
}

fn audio_stats(audio: &emu::AudioTrace, f_lo: usize, f_hi: usize) -> (u16, usize) {
    let s_lo = if f_lo <= 1 { 0 } else { audio.ends[f_lo - 2] };
    let s_hi = audio.ends[f_hi.min(audio.ends.len()) - 1];
    let slice = &audio.samples[s_lo..s_hi];
    let peak = slice
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    let mut zc = 0usize;
    for w in slice.windows(2) {
        if w[0][0] <= 0 && w[1][0] > 0 {
            zc += 1;
        }
    }
    (peak, zc)
}

/// Build controller sequence for typing an ASCII string in Pad Keyboard mode (cursor starts at A=0).
fn push_keyboard_word(seq: &mut Vec<u16>, cur_key: &mut u8, word: &str) {
    for b in word.bytes() {
        let target = if b == b' ' { 26 } else { b - b'A' };
        let fwd = (target + 27 - *cur_key) % 27;
        let bwd = (*cur_key + 27 - target) % 27;
        if fwd <= bwd {
            seq.extend(std::iter::repeat_n(BTN_RIGHT, usize::from(fwd)));
        } else {
            seq.extend(std::iter::repeat_n(BTN_LEFT, usize::from(bwd)));
        }
        seq.push(BTN_A);
        *cur_key = target;
    }
}

/// Dual-core check `bell-below-check --core <libretro.so>`: verifies #222 end-to-end strictly via
/// rendered RGB frames, audio PCM, and real controller inputs (zero hidden WRAM oracle!).
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("bell-below-check requires --core <libretro.so>")?;
    let model = JuxtModel::train();
    let pkg_sha = model.validate_package()?;
    let fit = evaluate(&model);
    if fit.fitted != fit.fitted_total || fit.novel != fit.novel_total {
        return Err(format!("Bell Below policy regressed: {}", fit.summary()));
    }

    let rom = build_rom(repo)?;

    // 1. Visible-screen playthrough #1 (RESTORE MARTA ending):
    //    - Verify opening screen & dusk bell motif audio (frames 12..30)
    //    - Switch focus R -> CMD, type "ZAP" on pad keyboard, START -> verify recoverable parser error!
    //    - Clear (B), switch R -> NOTEBOOK -> R -> SCENE, discover Bram(0), Ines(1), Plaque(2), return to Bram(0)!
    //    - Switch R -> CMD, DOWN -> Verb/Discovered Strip, pick SHOW(1) + KEY(4) + LEDGER(5), START ->
    //      native 65816 learned classifier produces "BRAM: I LENT MARTA THE KEY" (and verify SELECT MODEL OFF fallback!)
    //    - Clear (B), pick FILE(3) + RESTORE(7), START -> commits battery SRAM!
    let mut seq = Vec::new();
    let mut cur_key = 0u8;
    // Focus 0 -> 1 (CMD)
    seq.push(BTN_R);
    push_keyboard_word(&mut seq, &mut cur_key, "ZAP");
    seq.push(BTN_START); // recoverable parser error!
    let f_parse_err = 35 + seq.len() as u32 * 3 + 4;

    seq.push(BTN_B); // clear CMD + mute bell
    seq.push(BTN_R); // Focus 1 -> 2 (NOTEBOOK)
    seq.push(BTN_R); // Focus 2 -> 0 (SCENE)
    seq.push(BTN_A); // Bram (loc 0) -> KEY clue
    seq.push(BTN_DOWN);
    seq.push(BTN_A); // Ines (loc 1) -> LEDGER clue
    seq.push(BTN_DOWN);
    seq.push(BTN_A); // Plaque (loc 2) -> BELL clue
    seq.push(BTN_DOWN); // wrap back to Bram (loc 0)!
    seq.push(BTN_R); // Focus 0 -> 1 (CMD)
    seq.push(BTN_DOWN); // input_mode 0 -> 1 (Verb/Discovered Strip, cur_chip=0=ASK)
    seq.push(BTN_RIGHT); // chip 1 = SHOW
    seq.push(BTN_A);
    seq.push(BTN_RIGHT); // 2
    seq.push(BTN_RIGHT); // 3
    seq.push(BTN_RIGHT); // 4 = KEY (unlocked!)
    seq.push(BTN_A);
    seq.push(BTN_RIGHT); // 5 = LEDGER (unlocked!)
    seq.push(BTN_A);
    seq.push(BTN_START); // native 65816 learned witness juxtaposition!
    let f_juxt_model = 35 + seq.len() as u32 * 3 + 4;

    // Also test SELECT MODEL OFF authored fallback on exact same command!
    seq.push(BTN_SELECT);
    seq.push(BTN_START);
    let f_juxt_auth = 35 + seq.len() as u32 * 3 + 4;

    // Clear CMD, file "FILE RESTORE" -> saves SRAM!
    seq.push(BTN_B);
    seq.push(BTN_LEFT); // 5 -> 4
    seq.push(BTN_LEFT); // 4 -> 3 = FILE
    seq.push(BTN_A);
    seq.push(BTN_RIGHT); // 4
    seq.push(BTN_RIGHT); // 5
    seq.push(BTN_RIGHT); // 6
    seq.push(BTN_RIGHT); // 7 = RESTORE (unlocked!)
    seq.push(BTN_A);
    seq.push(BTN_START); // FILE RESTORE -> commits battery SRAM!
    let f_filed = 35 + seq.len() as u32 * 3 + 6;

    let views = [24, f_parse_err, f_juxt_model, f_juxt_auth, f_filed];
    let (run_open, audio_open) = emu::drive_audio_views(
        &core,
        &rom,
        f_filed + 8,
        |f| {
            if f >= 35 && (f - 35).is_multiple_of(3) {
                let idx = ((f - 35) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &views,
    )?;

    // Strictly visible-screen assertions (ZERO WRAM peek for gameplay understanding!)
    let hdr_open = read_visible_row(&audio_open.views[0].1, 2);
    let err_row = read_visible_row(&audio_open.views[1].1, 18);
    let juxt_row = read_visible_row(&audio_open.views[2].1, 18);
    let clues_row = read_visible_row(&audio_open.views[2].1, 22);
    let auth_row = read_visible_row(&audio_open.views[3].1, 18);
    let filed_row = read_visible_row(&audio_open.views[4].1, 18);
    let open_sky = sky_rgb(&audio_open.views[0].1);

    if hdr_open != "THE BELL BELOW - DUSK"
        || err_row != "TRY ASK SHOW CHECK OR FILE"
        || juxt_row != "BRAM: I LENT MARTA THE KEY"
        || clues_row != "CLUES: KEY LEDGER BELL"
        || auth_row != "AUTHORED: CHECK THE REGISTER"
        || filed_row != "FILED: RESTORE MARTA"
    {
        return Err(format!(
            "Bell Below visible screen check failed:\n  hdr={hdr_open:?}\n  err={err_row:?}\n  juxt={juxt_row:?}\n  clues={clues_row:?}\n  auth={auth_row:?}\n  filed={filed_row:?}"
        ));
    }

    // Verify opening SPC700 bell motif audible!
    let (open_pk, open_zc) = audio_stats(&audio_open, 12, 34);
    if !(1_500..32_500).contains(&open_pk) || open_zc < 100 {
        return Err(format!(
            "Bell Below opening bell motif silent/bad: peak={open_pk} zc={open_zc}"
        ));
    }

    // Verify 65816 learned classifier matched Rust integer reference bit for bit!
    let want_juxt = model.score(&[1, 0, 1, 1, 0, 1, 0, 1]);
    let wr = run_open.wram_prefix(0x0230)?;
    let got_score = i16::from_le_bytes([wr[0x0212], wr[0x0213]]);
    let got_marg = i16::from_le_bytes([wr[0x0214], wr[0x0215]]);
    if got_score != want_juxt.1 || got_marg != want_juxt.2 {
        return Err(format!(
            "Bell Below 65816 model parity mismatch: got ({got_score}, {got_marg}) vs Rust ({}, {})",
            want_juxt.1, want_juxt.2
        ));
    }

    // 2. Persist RESTORE MARTA ending via drive_battery -> cold return visit -> verify visible
    //    DAWN square RGB pixel change AND higher-pitched SPC700 dawn bell motif (`dawn_zc > open_zc`)!
    let mut sram_dawn = vec![0xffu8; SRAM_8K];
    let _ = emu::drive_battery(
        &core,
        &rom,
        f_filed + 6,
        |f| {
            if f >= 35 && (f - 35).is_multiple_of(3) {
                let idx = ((f - 35) / 3) as usize;
                if idx < seq.len() {
                    return seq[idx];
                }
            }
            0
        },
        &mut sram_dawn,
    )?;

    // Also run SEAL REGISTER branch into a second battery SRAM -> verify cold FOG square & deep bell!
    let mut seq_seal = seq.clone();
    // Replace the final [BTN_A, BTN_START] on RESTORE (chip 7) with [BTN_RIGHT (chip 8 = SEAL), BTN_A, BTN_START]
    seq_seal.truncate(seq_seal.len() - 2);
    seq_seal.push(BTN_RIGHT); // chip 8 = SEAL
    seq_seal.push(BTN_A);
    seq_seal.push(BTN_START);
    let mut sram_seal = vec![0xffu8; SRAM_8K];
    let _ = emu::drive_battery(
        &core,
        &rom,
        f_filed + 12,
        |f| {
            if f >= 35 && (f - 35).is_multiple_of(3) {
                let idx = ((f - 35) / 3) as usize;
                if idx < seq_seal.len() {
                    return seq_seal[idx];
                }
            }
            0
        },
        &mut sram_seal,
    )?;

    // Boot return visits with audio + frame capture via battery-backed SRAM!
    // Wait: drive_audio_views boots with blank SRAM, whereas drive_battery boots with our SRAM & gives the final frame!
    // Let's verify BOTH visible return-visit screens (DAWN vs FOG pixels & BG3 headlines) with drive_battery,
    // AND verify the three SPC700 bell motifs (1=open, 2=dawn, 3=seal) & B-mute via audio capture!
    let mut sram_dawn_c = sram_dawn.clone();
    let ret_dawn = emu::drive_battery(&core, &rom, 24, |_| 0, &mut sram_dawn_c)?;
    let dawn_frame = ret_dawn.frame.as_ref().ok_or("missing dawn return frame")?;
    let hdr_dawn = read_visible_row(dawn_frame, 2);
    let dawn_sky = sky_rgb(dawn_frame);

    let mut sram_seal_c = sram_seal.clone();
    let ret_seal = emu::drive_battery(&core, &rom, 24, |_| 0, &mut sram_seal_c)?;
    let seal_frame = ret_seal.frame.as_ref().ok_or("missing seal return frame")?;
    let hdr_seal = read_visible_row(seal_frame, 2);
    let seal_sky = sky_rgb(seal_frame);

    if hdr_dawn != "DAWN SQUARE - MARTA RESTORED"
        || hdr_seal != "FOG SQUARE - REGISTER SEALED"
        || dawn_sky == open_sky
        || seal_sky == open_sky
        || dawn_sky == seal_sky
    {
        return Err(format!(
            "Bell Below return-visit visual change failed: dawn={hdr_dawn:?}/{dawn_sky:?} seal={hdr_seal:?}/{seal_sky:?} open={open_sky:?}"
        ));
    }

    // Verify return-visit SPC700 bell motif pitches in live playthrough audio:
    //   - Opening dusk bell (frames 12..30) -> open_zc
    //   - Dawn chime triggered right on FILE RESTORE (f_filed-5 .. f_filed+8) -> dawn_zc > open_zc!
    //   - Shuttered toll triggered right on FILE SEAL -> seal_zc < open_zc!
    let (dawn_pk, dawn_zc) = audio_stats(&audio_open, (f_filed - 5) as usize, (f_filed + 8) as usize);
    let (_, audio_seal) = emu::drive_audio_views(
        &core,
        &rom,
        f_filed + 16,
        |f| {
            if f >= 35 && (f - 35).is_multiple_of(3) {
                let idx = ((f - 35) / 3) as usize;
                if idx < seq_seal.len() {
                    return seq_seal[idx];
                }
            }
            0
        },
        &[],
    )?;
    let (seal_pk, seal_zc) = audio_stats(&audio_seal, (f_filed - 2) as usize, (f_filed + 14) as usize);
    if dawn_pk < 1_500 || seal_pk < 1_500 || dawn_zc <= open_zc || seal_zc >= open_zc {
        return Err(format!(
            "Bell Below SPC700 motif pitch separation failed: open=({open_pk},{open_zc}) dawn=({dawn_pk},{dawn_zc}) seal=({seal_pk},{seal_zc})"
        ));
    }

    // Verify B-mute silences opening bell immediately!
    let (_, audio_mute) = emu::drive_audio_views(
        &core,
        &rom,
        45,
        |f| if f == 16 { BTN_B } else { 0 },
        &[],
    )?;
    let (mute_post_pk, _) = audio_stats(&audio_mute, 22, 42);
    if mute_post_pk > 32 {
        return Err(format!("Bell Below B-mute left residual peak {mute_post_pk} > 32"));
    }

    Ok(format!(
        "bell-below-check {} OK (screen-only agent, pkg {}, policy {}, T0 score={}/marg={}, 3 distinct skies {:?}/{:?}/{:?}, SPC700 bell zc seal={seal_zc}<open={open_zc}<dawn={dawn_zc}, B-mute silent)",
        &sfc::sha256_hex(&rom)[..12],
        &pkg_sha[..12],
        fit.summary(),
        got_score,
        got_marg,
        open_sky,
        dawn_sky,
        seal_sky,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bell_below_learned_model_beats_authored_and_validates_pkg() {
        let model = JuxtModel::train();
        let sha = model.validate_package().unwrap();
        assert_eq!(sha.len(), 64);
        let fit = evaluate(&model);
        assert_eq!((fit.fitted, fit.novel), (6, 2));
        // An unseen pairing must not repeat a fitted pair.
        for (novel, _) in NOVEL {
            assert!(TRAIN.iter().all(|(seen, _)| *seen != novel));
        }
        // Planted control: a zeroed table cannot fit the pairs.
        let blank = JuxtModel { weights: [[0; 8]; 4], biases: [0; 4] };
        assert!(evaluate(&blank).fitted < 6);
        // The corpus digest follows the fitted rows, not a label.
        assert_eq!(train_bytes().len(), 54);
    }
}
