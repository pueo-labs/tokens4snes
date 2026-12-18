//! Idea Machine (#69) & Pitch Coherence Model (#79):
//! - Builds a compact 116-byte integer coherence critic (`t4s-pkg-v1` family 3
//!   `Critic`) in pure Rust `std` from original project-owned authored coherence
//!   pair tables (Apache-2.0, zero external weights). The weights are written
//!   from those tables. Nothing is fitted to data and there is no held-out split.
//! - Builds `examples/idea_machine/idea.s` (32 KiB SlowROM LoROM + 8 KiB
//!   `T4S Slot v1` battery SRAM with `ItemType::IdeaPitch = 4`).
//! - Runs the bounded 65816 3-stage loop (`PLAN -> CRITIQUE -> REVISE`, with
//!   live `B`-cancel) on 32 probe seeds and reports two separate things: an
//!   objective check (the greedy search raises the critic's own score, which
//!   is circular and says nothing about pitch quality) and a structural check
//!   the critic does not score (legality, exact hand-off round trip, distinct
//!   pitches, hook text surviving the game-maker scaffold). No independent
//!   quality measure exists here: that needs human or sealed labels.
//! - Decodes the console-drawn `21x21` hand-off matrix strictly from rendered
//!   RGB pixels (verifying all three `5x5` finder patterns and CRC-16 CCITT),
//!   matches it byte for byte against the exported `T4S Slot v1` `.srm` record,
//!   and feeds the decoded pitch directly into `game-maker new --from-idea`
//!   + `game-maker verify` on both Snes9x 1.63 and Mesen-S.

use crate::model_pkg::{
    CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
    SealedBinding, TensorFormat, TensorSpec, check_package, sha256_hex,
};
use crate::ref_model::crc16_ccitt;
use crate::{emu, flag_path, maker, rombuild, save_slots, scratch::Scratch, sfc};
use std::fs;
use std::path::Path;

const MARKER: &[u8] = b"TOKENS4SNES-IDEA-MACHINE\0";
const MODEL_MARKER: &[u8] = b"IDEA-MODEL-SLOT\0";
const CANARY_VAL: u16 = 0xac35;
const SRAM_8K: usize = 8 * 1024;

// Libretro joypad bits
const BTN_B: u16 = 1 << 0;
const BTN_Y: u16 = 1 << 1;
const BTN_A: u16 = 1 << 8;
const BTN_X: u16 = 1 << 9;

// WRAM offsets matching examples/idea_machine/idea.s
const W_CANARY: usize = 0x01b0;
const W_READY: usize = 0x0200;
const W_STAGE: usize = 0x0201;
const W_ROUNDS: usize = 0x0206;
const W_WEAK: usize = 0x0207;
const W_SEED: usize = 0x0208;
const W_SCORE_INIT: usize = 0x020c;
const W_SCORE_FIN: usize = 0x020e;
const W_CYCLE_IDX: usize = 0x0210;
const W_CYCLE_CNT: usize = 0x0211;
const W_SAVED_OK: usize = 0x0212;
const W_BOOT_SLOTS: usize = 0x0213;
const W_CANCEL_CNT: usize = 0x0214;
const W_CODE_BYTES: usize = 0x0220;

pub(crate) const GENRES: [&str; 4] = [
    "SIGNAL-WATCH",
    "NOTICE-BOARD",
    "HARBOR-MYSTERY",
    "TOWER-CHRONICLE",
];

pub(crate) const HOOKS: [&str; 8] = [
    "FOGHORN STOPPED AT DAWN",
    "COPPER KEY ON THE LEDGE",
    "TIDE LOG MISSING PAGE 4",
    "LAMP SHONE GREEN AT DUSK",
    "BELL RANG WITHOUT ROPE",
    "POSTMARK FROM OLD PIER",
    "BAROMETER FELL AT NOON",
    "STRANGER LEFT A KETTLE",
];

pub(crate) const TWISTS: [&str; 8] = [
    "KEEPER HID THE SECOND LOG",
    "WATCHER CHANGED THE GLASS",
    "MIRA FOUND IT AT SUNRISE",
    "FERRY CREW SWAPPED TAGS",
    "BELL CLAPPER HELD A NOTE",
    "STORM MASKED THE SIGNAL",
    "CLOCK STOPPED ONE HOUR",
    "TWO COPIES OF ONE RECORD",
];

pub(crate) const FEATURES: [&str; 4] = [
    "WAIT-COMPANION",
    "FACT-CARDS-146",
    "SPC700-MOTIF",
    "T4S-SLOT-SAVE",
];

pub(crate) const CYCLE_SEEDS: [u16; 10] = [
    0x0101, 0x0215, 0x0329, 0x043d, 0x0551, 0x0665, 0x0779, 0x088d, 0x09a1, 0x0ab5,
];

/// Compact 116-byte integer pitch coherence critic (#79, t4s-pkg-v1 family 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PitchCritic {
    pub w_gh: [[i8; 8]; 4],
    pub w_ht: [[i8; 8]; 8],
    pub w_gf: [[i8; 4]; 4],
    pub b_g: [i8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PitchCode {
    pub genre: u8,
    pub hook: u8,
    pub twist: u8,
    pub feature: u8,
    pub rounds: u8,
    pub seed: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AgentTrace {
    pub init: (u8, u8, u8, u8),
    pub score_init: i16,
    pub final_code: PitchCode,
    pub score_final: i16,
    pub last_weak: u8,
}

impl PitchCode {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.genre as usize >= GENRES.len() {
            return Err(format!("illegal pitch genre id {}", self.genre));
        }
        if self.hook as usize >= HOOKS.len() {
            return Err(format!("illegal pitch hook id {}", self.hook));
        }
        if self.twist as usize >= TWISTS.len() {
            return Err(format!("illegal pitch twist id {}", self.twist));
        }
        if self.feature as usize >= FEATURES.len() {
            return Err(format!("illegal pitch feature id {}", self.feature));
        }
        if self.rounds > 2 {
            return Err(format!("illegal pitch revision rounds {}", self.rounds));
        }
        Ok(())
    }

    pub(crate) fn to_bytes(self) -> [u8; 12] {
        let mut b = [0u8; 12];
        b[0] = b'I';
        b[1] = b'P';
        b[2] = 1;
        b[3] = self.genre;
        b[4] = self.hook;
        b[5] = self.twist;
        b[6] = self.feature;
        b[7] = self.rounds;
        let sb = self.seed.to_le_bytes();
        b[8] = sb[0];
        b[9] = sb[1];
        let crc = crc16_ccitt(&b[..10], 0xffff).to_le_bytes();
        b[10] = crc[0];
        b[11] = crc[1];
        b
    }

    pub(crate) fn from_bytes(b: &[u8]) -> Result<Self, String> {
        if b.len() != 12 {
            return Err(format!("pitch code needs 12 bytes, got {}", b.len()));
        }
        if b[0] != b'I' || b[1] != b'P' || b[2] != 1 {
            return Err(format!(
                "invalid pitch code header {:02x} {:02x} v{}",
                b[0], b[1], b[2]
            ));
        }
        let want = crc16_ccitt(&b[..10], 0xffff);
        let got = u16::from_le_bytes([b[10], b[11]]);
        if want != got {
            return Err(format!(
                "pitch code CRC mismatch: got ${got:04x}, expected ${want:04x}"
            ));
        }
        let code = Self {
            genre: b[3],
            hook: b[4],
            twist: b[5],
            feature: b[6],
            rounds: b[7],
            seed: u16::from_le_bytes([b[8], b[9]]),
        };
        code.validate()?;
        Ok(code)
    }

    pub(crate) fn encode_handoff(&self) -> String {
        let mut s = String::from("IP1-");
        for byte in self.to_bytes() {
            use std::fmt::Write as _;
            let _ = write!(s, "{byte:02x}");
        }
        s
    }

    pub(crate) fn decode_handoff(text: &str) -> Result<Self, String> {
        let hex = text
            .trim()
            .strip_prefix("IP1-")
            .or_else(|| text.trim().strip_prefix("ip1-"))
            .ok_or_else(|| format!("expected IP1-<24 hex chars>, got {text:?}"))?;
        if hex.len() != 24 {
            return Err(format!(
                "IP1 code must have 24 hex characters, got {}",
                hex.len()
            ));
        }
        let mut bytes = [0u8; 12];
        for i in 0..12 {
            bytes[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)
                .map_err(|_| format!("invalid hex byte in IP1 code at offset {i}"))?;
        }
        Self::from_bytes(&bytes)
    }

    pub(crate) fn maker_genre(&self) -> &'static str {
        match self.genre {
            0 | 2 => "signal-watch",
            _ => "notice-board",
        }
    }

    pub(crate) fn genre_str(&self) -> &'static str {
        GENRES[self.genre as usize]
    }

    pub(crate) fn hook_str(&self) -> &'static str {
        HOOKS[self.hook as usize]
    }

    pub(crate) fn twist_str(&self) -> &'static str {
        TWISTS[self.twist as usize]
    }

    pub(crate) fn feature_str(&self) -> &'static str {
        FEATURES[self.feature as usize]
    }
}

/// One authored coherence table: the pairs the project author judged coherent, the
/// weight for a listed pair, the weight for an unlisted pair, and a small index
/// tie-break `(row * a + col * b) % m` that keeps equal-scoring options distinct.
pub(crate) struct CoherenceTable {
    pub tag: &'static str,
    pub pairs: &'static [(usize, usize)],
    pub hit: i8,
    pub miss: i8,
    pub tie_break: (usize, usize, usize),
}

/// Genre to hook.
pub(crate) const COHERENT_GH: CoherenceTable = CoherenceTable {
    tag: "genre-hook",
    pairs: &[
        (0, 0), (0, 2), (0, 6),         // SIGNAL-WATCH: foghorn, tide log, barometer
        (1, 1), (1, 5), (1, 7),         // NOTICE-BOARD: copper key, postmark, kettle
        (2, 0), (2, 2), (2, 5), (2, 6), // HARBOR-MYSTERY: foghorn, tide log, postmark, barometer
        (3, 1), (3, 3), (3, 4),         // TOWER-CHRONICLE: copper key, green lamp, bell
    ],
    hit: 28,
    miss: -14,
    tie_break: (3, 5, 5),
};

/// Hook to twist.
pub(crate) const COHERENT_HT: CoherenceTable = CoherenceTable {
    tag: "hook-twist",
    pairs: &[
        (0, 5), (0, 6), // foghorn -> storm masked signal / clock stopped
        (1, 0), (1, 7), // copper key -> keeper hid log / two copies
        (2, 0), (2, 7), // tide log -> keeper hid second log / two copies
        (3, 1), (3, 5), // green lamp -> watcher changed glass / storm masked signal
        (4, 4), (4, 6), // bell rang -> bell clapper held note / clock stopped
        (5, 3), (5, 7), // postmark -> ferry crew swapped tags / two copies
        (6, 5), (6, 1), // barometer -> storm masked signal / watcher changed glass
        (7, 2), (7, 3), // kettle -> Mira found it / ferry crew swapped tags
    ],
    hit: 30,
    miss: -16,
    tie_break: (7, 3, 5),
};

/// Genre to feature.
pub(crate) const COHERENT_GF: CoherenceTable = CoherenceTable {
    tag: "genre-feature",
    pairs: &[
        (0, 0), (0, 2), // SIGNAL-WATCH -> WAIT-COMPANION, SPC700-MOTIF
        (1, 1), (1, 3), // NOTICE-BOARD -> FACT-CARDS-146, T4S-SLOT-SAVE
        (2, 0), (2, 3), // HARBOR-MYSTERY -> WAIT-COMPANION, T4S-SLOT-SAVE
        (3, 2), (3, 3), // TOWER-CHRONICLE -> SPC700-MOTIF, T4S-SLOT-SAVE
    ],
    hit: 26,
    miss: -12,
    tie_break: (2, 3, 4),
};

/// Authored per-genre bias.
pub(crate) const GENRE_BIAS: [i8; 4] = [4, 6, 5, 3];

pub(crate) const IDEA_SEALED_PATH: &str = "test/sealed/decisions-eval-v1.tsv";
const IDEA_SEALED_SHA256: &str = "3d632effabe9120137fe2ceaa636ff2be663949af1f8125d76935acf15746456";

impl CoherenceTable {
    fn weights<const R: usize, const C: usize>(&self) -> [[i8; C]; R] {
        let mut w = [[self.miss; C]; R];
        for &(r, c) in self.pairs {
            w[r][c] = self.hit;
        }
        let (a, b, m) = self.tie_break;
        for (r, row) in w.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = v.saturating_add(((r * a + c * b) % m) as i8);
            }
        }
        w
    }

    fn canonical(&self, out: &mut String) {
        use std::fmt::Write as _;
        let (a, b, m) = self.tie_break;
        let _ = writeln!(
            out,
            "table\t{}\thit={}\tmiss={}\ttie=(r*{a}+c*{b})%{m}",
            self.tag, self.hit, self.miss
        );
        for &(r, c) in self.pairs {
            let _ = writeln!(out, "pair\t{}\t{r}\t{c}", self.tag);
        }
    }
}

/// Canonical bytes of the pitch vocabulary: one `field<TAB>index<TAB>text<LF>` line per
/// symbol, fields in genre, hook, twist, feature order and symbols in index order.
pub(crate) fn pitch_symbol_set_bytes() -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let fields: [(&str, &[&str]); 4] = [
        ("genre", &GENRES),
        ("hook", &HOOKS),
        ("twist", &TWISTS),
        ("feature", &FEATURES),
    ];
    for (field, names) in fields {
        for (i, name) in names.iter().enumerate() {
            let _ = writeln!(out, "{field}\t{i}\t{name}");
        }
    }
    out.into_bytes()
}

pub(crate) fn pitch_symbol_set_sha256() -> String {
    sha256_hex(&pitch_symbol_set_bytes())
}

/// Canonical bytes of the authored rubric the weights are written from: the three
/// coherence tables in order, then the genre bias. This is the critic's whole "corpus".
pub(crate) fn pitch_rubric_bytes() -> Vec<u8> {
    rubric_bytes_of(&[&COHERENT_GH, &COHERENT_HT, &COHERENT_GF], &GENRE_BIAS)
}

fn rubric_bytes_of(tables: &[&CoherenceTable], bias: &[i8; 4]) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::new();
    for table in tables {
        table.canonical(&mut out);
    }
    let _ = writeln!(
        out,
        "bias\tgenre\t{}\t{}\t{}\t{}",
        bias[0], bias[1], bias[2], bias[3]
    );
    out.into_bytes()
}

pub(crate) fn pitch_rubric_sha256() -> String {
    sha256_hex(&pitch_rubric_bytes())
}

/// Build the deterministic 116-byte integer pitch coherence critic from the authored
/// project-owned coherence tables above (Apache-2.0). The name is historical: this
/// writes weights from authored tables and fits nothing to data.
/// - Coastal watch genres (`SIGNAL-WATCH`, `HARBOR-MYSTERY`) cohere with foghorn,
///   tide log, barometer, storm/watcher/keeper twists, and wait-companion / SPC700.
/// - Town notice / tower genres (`NOTICE-BOARD`, `TOWER-CHRONICLE`) cohere with
///   copper key, green lamp, bell, postmark, kettle, Mira/bell/clock twists, and
///   fact cards / T4S save slots.
pub(crate) fn train_pitch_critic() -> PitchCritic {
    PitchCritic {
        w_gh: COHERENT_GH.weights(),
        w_ht: COHERENT_HT.weights(),
        w_gf: COHERENT_GF.weights(),
        b_g: GENRE_BIAS,
    }
}

impl PitchCritic {
    /// A critic with no preferences. Used only as a planted control: the search has
    /// nothing to climb, so it must leave every draft unchanged.
    pub(crate) fn flat() -> Self {
        Self {
            w_gh: [[0; 8]; 4],
            w_ht: [[0; 8]; 8],
            w_gf: [[0; 4]; 4],
            b_g: [0; 4],
        }
    }

    pub(crate) fn pack(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(116);
        for row in &self.w_gh {
            for &v in row {
                out.push(v as u8);
            }
        }
        for row in &self.w_ht {
            for &v in row {
                out.push(v as u8);
            }
        }
        for row in &self.w_gf {
            for &v in row {
                out.push(v as u8);
            }
        }
        for &v in &self.b_g {
            out.push(v as u8);
        }
        out
    }

    pub(crate) fn score_terms(&self, g: u8, h: u8, t: u8, f: u8) -> (i16, i16, i16, i16) {
        let s_gh = i16::from(self.w_gh[g as usize][h as usize]);
        let s_ht = i16::from(self.w_ht[h as usize][t as usize]);
        let s_gf = i16::from(self.w_gf[g as usize][f as usize]);
        let total = i16::from(self.b_g[g as usize]) + s_gh + s_ht + s_gf;
        (s_gh, s_ht, s_gf, total)
    }

    fn revise_once(&self, g: u8, h: &mut u8, t: &mut u8, f: &mut u8) -> u8 {
        let (s_gh, s_ht, s_gf, total) = self.score_terms(g, *h, *t, *f);
        let mut weak = 0u8;
        let mut min_v = s_gh;
        if s_ht < min_v {
            min_v = s_ht;
            weak = 1;
        }
        if s_gf < min_v {
            weak = 2;
        }
        let mut best_sc = total;
        match weak {
            0 => {
                let mut best_id = *h;
                for cand in 0..8u8 {
                    let (_, _, _, sc) = self.score_terms(g, cand, *t, *f);
                    if sc > best_sc {
                        best_sc = sc;
                        best_id = cand;
                    }
                }
                *h = best_id;
            }
            1 => {
                let mut best_id = *t;
                for cand in 0..8u8 {
                    let (_, _, _, sc) = self.score_terms(g, *h, cand, *f);
                    if sc > best_sc {
                        best_sc = sc;
                        best_id = cand;
                    }
                }
                *t = best_id;
            }
            _ => {
                let mut best_id = *f;
                for cand in 0..4u8 {
                    let (_, _, _, sc) = self.score_terms(g, *h, *t, cand);
                    if sc > best_sc {
                        best_sc = sc;
                        best_id = cand;
                    }
                }
                *f = best_id;
            }
        }
        weak
    }

    /// Bit-exact Rust reference for `generate_pitch` in `examples/idea_machine/idea.s`.
    pub(crate) fn run_agent(&self, seed: u16, cancel_round2: bool) -> AgentTrace {
        let mut lfsr = if seed == 0 { 0xace1 } else { seed };
        let mut step = || -> u16 {
            if lfsr == 0 {
                lfsr = 0xace1;
            }
            let lsb = lfsr & 1;
            lfsr >>= 1;
            if lsb != 0 {
                lfsr ^= 0xb400;
            }
            lfsr
        };
        let g = (step() & 3) as u8;
        let mut h = (step() & 7) as u8;
        let mut t = (step() & 7) as u8;
        let mut f = (step() & 3) as u8;
        let init = (g, h, t, f);
        let (_, _, _, score_init) = self.score_terms(g, h, t, f);

        let mut last_weak = self.revise_once(g, &mut h, &mut t, &mut f);
        let rounds = if cancel_round2 {
            1
        } else {
            last_weak = self.revise_once(g, &mut h, &mut t, &mut f);
            2
        };
        let (_, _, _, score_final) = self.score_terms(g, h, t, f);
        AgentTrace {
            init,
            score_init,
            final_code: PitchCode {
                genre: g,
                hook: h,
                twist: t,
                feature: f,
                rounds,
                seed,
            },
            score_final,
            last_weak,
        }
    }

    /// Validate canonical `t4s-pkg-v1` family 3 (`Critic`) package contract.
    pub(crate) fn validate_package(&self) -> Result<String, String> {
        let scratch = Scratch::new("idea-critic-pkg")?;
        self.write_package(scratch.path(), IDEA_SEALED_SHA256)
    }

    /// Write the canonical `t4s-pkg-v1` package into `dir` and return its verified
    /// manifest SHA-256. This is the single source of the manifest, so any other
    /// stager should call it instead of keeping a second copy.
    pub(crate) fn write_package(&self, dir: &Path, sealed_sha256: &str) -> Result<String, String> {
        let mut w_gh_bytes = Vec::with_capacity(32);
        for row in &self.w_gh {
            w_gh_bytes.extend(row.iter().map(|&v| v as u8));
        }
        let mut w_ht_bytes = Vec::with_capacity(64);
        for row in &self.w_ht {
            w_ht_bytes.extend(row.iter().map(|&v| v as u8));
        }
        let mut w_gf_bytes = Vec::with_capacity(16);
        for row in &self.w_gf {
            w_gf_bytes.extend(row.iter().map(|&v| v as u8));
        }
        let b_g_bytes: Vec<u8> = self.b_g.iter().map(|&v| v as u8).collect();

        fs::write(dir.join("w_gh.bin"), &w_gh_bytes).map_err(|e| e.to_string())?;
        fs::write(dir.join("w_ht.bin"), &w_ht_bytes).map_err(|e| e.to_string())?;
        fs::write(dir.join("w_gf.bin"), &w_gf_bytes).map_err(|e| e.to_string())?;
        fs::write(dir.join("b_g.bin"), &b_g_bytes).map_err(|e| e.to_string())?;

        let manifest = PackageManifest {
            family: ModelFamily::Critic,
            name: "idea-machine-pitch-critic-v1".into(),
            rounding: RoundingRule::FloorShift,
            act_frac_bits: 0,
            logit_frac_bits: 0,
            accum_bits: 24,
            symbol_set_name: "idea-pitch-vocab-4x8x8x4".into(),
            symbol_set_size: GENRES.len() + HOOKS.len() + TWISTS.len() + FEATURES.len(),
            symbol_set_sha256: pitch_symbol_set_sha256(),
            emit_mode: EmitMode::RomPack,
            recipe: "bilinear-coherence-critic-i8-v1".into(),
            seed: 0x0101,
            trainer_rev: "rust-std-idea-critic-v1".into(),
            backend: "cpu".into(),
            optimizer: "none-authored-table".into(),
            schedule: "fixed".into(),
            updates: 0,
            parent_sha256: None,
            corpus_source: "owned-pitch-coherence-pair-tables".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: CorpusRole::Ship,
            corpus_split_rule: "no-split-weights-authored-not-fitted".into(),
            corpus_sha256: pitch_rubric_sha256(),
            teacher_spec: "owned-pitch-coherence-rubric-v1".into(),
            judge_rubric: "own-score-objective-check-plus-structural-check-v1".into(),
            eval_dev_summary: evaluate_probe_seeds(self).summary(),
            eval_sealed_sha256: None,
            sealed: vec![SealedBinding {
                path: IDEA_SEALED_PATH.into(),
                sha256: sealed_sha256.into(),
            }],
            corpus_docs: Vec::new(),
            layers: vec![
                LayerSpec {
                    index: 0,
                    op: LayerOp::I8Proj,
                    rows: 4,
                    cols: 8,
                    format: TensorFormat::I8,
                    shift: 0,
                    accum_bound: 130_000,
                    tensor_name: "w_gh".into(),
                    scale_tensor: None,
                },
                LayerSpec {
                    index: 1,
                    op: LayerOp::I8Proj,
                    rows: 8,
                    cols: 8,
                    format: TensorFormat::I8,
                    shift: 0,
                    accum_bound: 130_000,
                    tensor_name: "w_ht".into(),
                    scale_tensor: None,
                },
                LayerSpec {
                    index: 2,
                    op: LayerOp::I8Proj,
                    rows: 4,
                    cols: 4,
                    format: TensorFormat::I8,
                    shift: 0,
                    accum_bound: 130_000,
                    tensor_name: "w_gf".into(),
                    scale_tensor: None,
                },
            ],
            tensors: vec![
                TensorSpec {
                    name: "w_gh".into(),
                    rel_path: "w_gh.bin".into(),
                    format: TensorFormat::I8,
                    shape: vec![4, 8],
                    bytes: w_gh_bytes.len(),
                    sha256: sha256_hex(&w_gh_bytes),
                },
                TensorSpec {
                    name: "w_ht".into(),
                    rel_path: "w_ht.bin".into(),
                    format: TensorFormat::I8,
                    shape: vec![8, 8],
                    bytes: w_ht_bytes.len(),
                    sha256: sha256_hex(&w_ht_bytes),
                },
                TensorSpec {
                    name: "w_gf".into(),
                    rel_path: "w_gf.bin".into(),
                    format: TensorFormat::I8,
                    shape: vec![4, 4],
                    bytes: w_gf_bytes.len(),
                    sha256: sha256_hex(&w_gf_bytes),
                },
                TensorSpec {
                    name: "b_g".into(),
                    rel_path: "b_g.bin".into(),
                    format: TensorFormat::I8,
                    shape: vec![4],
                    bytes: b_g_bytes.len(),
                    sha256: sha256_hex(&b_g_bytes),
                },
            ],
        };
        let manifest_path = dir.join("manifest.t4s");
        fs::write(&manifest_path, manifest.render()).map_err(|e| e.to_string())?;
        let summary = check_package(&manifest_path)?;
        Ok(summary.manifest_sha256)
    }
}

/// Build the 32 KiB SlowROM LoROM + 8 KiB SRAM Idea Machine cartridge.
pub(crate) fn build_rom(repo: &Path) -> Result<Vec<u8>, String> {
    let critic = train_pitch_critic();
    let table = critic.pack();
    let mut rom = rombuild::diagnostic(repo, "examples/idea_machine/idea.s", &[], MARKER)?;
    let at = rom
        .windows(MODEL_MARKER.len())
        .position(|w| w == MODEL_MARKER)
        .ok_or("Idea Machine ROM missing IDEA-MODEL-SLOT marker")?
        + MODEL_MARKER.len();
    if at + table.len() > rom.len() {
        return Err("Idea Machine model slot exceeds ROM bounds".into());
    }
    rom[at..at + table.len()].copy_from_slice(&table);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_target(repo: &Path, args: &[String], out: &Path) -> Result<String, String> {
    let force = args.iter().any(|a| a == "--force");
    let rom = build_rom(repo)?;
    rombuild::publish_file(out, &rom, force)?;
    Ok(format!(
        "built {} (LoROM 32K + 8K T4S Slot v1 SRAM, {}, Idea Machine #69/#79)",
        out.display(),
        &sfc::sha256_hex(&rom)[..12]
    ))
}

/// Decode the console-drawn 21x21 hand-off matrix strictly from rendered RGB
/// pixels (zero WRAM access!). Verifies all three 5x5 finder corners and
/// CRC-16 CCITT before returning the decoded `PitchCode`.
pub(crate) fn decode_matrix_from_frame(frame: &emu::EmuFrame) -> Result<PitchCode, String> {
    let img = emu::crop_black(frame);
    if img.width != 256 || img.height < 224 {
        return Err(format!(
            "Idea Machine matrix decode expects 256x224, got {}x{}",
            img.width, img.height
        ));
    }
    let sample_dark = |r: usize, c: usize| -> Result<bool, String> {
        let tx = 9 + c;
        let ty = 2 + r;
        let px = img.rgb[(ty * 8 + 4) * 256 + (tx * 8 + 4)];
        let lum = u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]);
        // Bone paper ($6B7B) has lum ~640; charcoal ink ($1084) has lum ~96.
        if (220..=450).contains(&lum) {
            return Err(format!(
                "ambiguous matrix module brightness at ({r},{c}): rgb={px:?}"
            ));
        }
        Ok(lum < 220)
    };

    // 1. Verify all three 5x5 finder patterns at (0,0), (0,16), (16,0).
    let finder: [u8; 5] = [0b11111, 0b10001, 0b10101, 0b10001, 0b11111];
    for &(r0, c0) in &[(0usize, 0usize), (0, 16), (16, 0)] {
        for (dr, &row_bits) in finder.iter().enumerate() {
            for dc in 0..5 {
                let want = ((row_bits >> (4 - dc)) & 1) != 0;
                let got = sample_dark(r0 + dr, c0 + dc)?;
                if got != want {
                    return Err(format!(
                        "21x21 finder mismatch at corner ({r0},{c0})+{dr},{dc}: got {got}, expected {want}"
                    ));
                }
            }
        }
    }

    // 2. Read 12 bytes (96 bits, MSB-first) across matrix rows 6..11, cols 2..17.
    let mut bytes = [0u8; 12];
    let mut b_idx = 0usize;
    for r in 6..12 {
        for half in 0..2 {
            let mut val = 0u8;
            for bit in 0..8 {
                let dark = sample_dark(r, 2 + half * 8 + bit)?;
                val = (val << 1) | u8::from(dark);
            }
            bytes[b_idx] = val;
            b_idx += 1;
        }
    }
    PitchCode::from_bytes(&bytes)
}

/// Notice Board expects a 27-char uppercase A-Z/space/period fact string. Any other
/// character becomes a space and anything past 26 characters is cut.
fn notice_fact(hook: &str) -> String {
    let mut fact: String = hook
        .chars()
        .map(|c| {
            if c.is_ascii_uppercase() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .collect();
    while fact.len() < 26 {
        fact.push(' ');
    }
    fact.truncate(26);
    fact.push('.');
    fact
}

/// Whether `scaffold_from_idea` carries the hook text into the project unaltered.
/// Signal Watch pastes the hook verbatim. Notice Board goes through `notice_fact`,
/// which is lossy for digits, punctuation and hooks longer than 26 characters.
pub(crate) fn hook_survives_scaffold(genre: u8, hook: u8) -> bool {
    let code = PitchCode {
        genre,
        hook,
        twist: 0,
        feature: 0,
        rounds: 0,
        seed: 0,
    };
    if code.maker_genre() == "signal-watch" {
        return true;
    }
    let fact = notice_fact(code.hook_str());
    fact.trim_end_matches('.').trim_end() == code.hook_str()
}

/// Number of probe seeds. They are LFSR seeds, not a held-out data split: the critic is
/// not fitted, so there is nothing to hold out from.
pub(crate) const PROBE_SEEDS: u16 = 32;

pub(crate) fn probe_seed(i: u16) -> u16 {
    0x1021u16.wrapping_add(i.wrapping_mul(0x019d))
}

/// Probe-seed measurements, in two groups that must not be merged.
///
/// Objective check (circular, not a quality measure): `own_score_raised`, `sum_init`,
/// `sum_final`. The search maximizes the critic's score, so these only show that the
/// search and the critic agree.
///
/// Structural check (not scored by the critic): `legal_roundtrip`, the distinct
/// counts and the scaffold counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbeEval {
    pub seeds: usize,
    pub own_score_raised: usize,
    pub sum_init: i64,
    pub sum_final: i64,
    /// Revised pitches that are legal, survive the `IP1` code round trip exactly, and
    /// keep the drafted genre and the seed.
    pub legal_roundtrip: usize,
    /// Distinct `(genre, hook, twist, feature)` drafts before revision.
    pub distinct_drafts: usize,
    /// Distinct `(genre, hook, twist, feature)` pitches after revision.
    pub distinct_revised: usize,
    /// Drafts whose hook text reaches the game-maker scaffold unaltered.
    pub scaffold_ok_drafts: usize,
    /// Revised pitches whose hook text reaches the game-maker scaffold unaltered.
    pub scaffold_ok_revised: usize,
}

impl ProbeEval {
    /// One-line measured summary used by the verb output and the package manifest.
    pub(crate) fn summary(&self) -> String {
        let n = self.seeds;
        format!(
            "objective check, not an independent quality measure: search raises the critic's own score on {}/{n} probe seeds (own-score mean {:.1}->{:.1}); structural check, not scored by the critic: {}/{n} revised pitches legal with exact IP1 round trip, {}/{n} distinct revised pitches from {}/{n} distinct drafts, hook text survives the game-maker scaffold on {}/{n} revised vs {}/{n} drafts",
            self.own_score_raised,
            self.sum_init as f64 / n as f64,
            self.sum_final as f64 / n as f64,
            self.legal_roundtrip,
            self.distinct_revised,
            self.distinct_drafts,
            self.scaffold_ok_revised,
            self.scaffold_ok_drafts
        )
    }
}

/// Run the Rust reference loop on the probe seeds.
pub(crate) fn evaluate_probe_seeds(critic: &PitchCritic) -> ProbeEval {
    let mut eval = ProbeEval {
        seeds: usize::from(PROBE_SEEDS),
        own_score_raised: 0,
        sum_init: 0,
        sum_final: 0,
        legal_roundtrip: 0,
        distinct_drafts: 0,
        distinct_revised: 0,
        scaffold_ok_drafts: 0,
        scaffold_ok_revised: 0,
    };
    let mut drafts = std::collections::BTreeSet::new();
    let mut revised = std::collections::BTreeSet::new();
    for i in 0..PROBE_SEEDS {
        let seed = probe_seed(i);
        let tr = critic.run_agent(seed, false);
        let code = tr.final_code;
        eval.sum_init += i64::from(tr.score_init);
        eval.sum_final += i64::from(tr.score_final);
        eval.own_score_raised += usize::from(tr.score_final > tr.score_init);
        let roundtrip = PitchCode::decode_handoff(&code.encode_handoff()) == Ok(code);
        if code.validate().is_ok() && roundtrip && code.genre == tr.init.0 && code.seed == seed {
            eval.legal_roundtrip += 1;
        }
        drafts.insert(tr.init);
        revised.insert((code.genre, code.hook, code.twist, code.feature));
        eval.scaffold_ok_drafts += usize::from(hook_survives_scaffold(tr.init.0, tr.init.1));
        eval.scaffold_ok_revised += usize::from(hook_survives_scaffold(code.genre, code.hook));
    }
    eval.distinct_drafts = drafts.len();
    eval.distinct_revised = revised.len();
    eval
}

/// Scaffold a standalone buildable `#20` Game Maker project directly from an
/// `IP1-...` hand-off code decoded from the Idea Machine console matrix.
pub(crate) fn scaffold_from_idea(code_text: &str, project: &Path) -> Result<String, String> {
    let code = PitchCode::decode_handoff(code_text)?;
    let genre = code.maker_genre();
    maker::scaffold_genre(project, false, genre)?;

    if genre == "signal-watch" {
        let src_path = project.join("examples/signal_watch/watch.s");
        let orig = fs::read_to_string(&src_path).map_err(|e| e.to_string())?;
        let replaced = orig.replace("BAROMETER DROPPED FAST", code.hook_str());
        if replaced == orig {
            return Err("could not patch Signal Watch barometer fact from IdeaPitch".into());
        }
        rombuild::publish_file(&src_path, replaced.as_bytes(), true)?;
    } else {
        let fact = notice_fact(code.hook_str());
        for rel in ["examples/notice_board/notice.s", "test/notice/captions.txt"] {
            let p = project.join(rel);
            let orig = fs::read_to_string(&p).map_err(|e| e.to_string())?;
            let replaced = orig.replace("A COPPER HANDLE BY THE LAMP", &fact);
            if replaced == orig {
                return Err(format!("could not patch {rel} from IdeaPitch"));
            }
            rombuild::publish_file(&p, replaced.as_bytes(), true)?;
        }
    }

    let manifest = format!(
        "code={}\ngenre={}\nmaker_genre={}\nhook={}\ntwist={}\nfeature={}\nseed=0x{:04x}\n",
        code.encode_handoff(),
        code.genre_str(),
        genre,
        code.hook_str(),
        code.twist_str(),
        code.feature_str(),
        code.seed
    );
    rombuild::publish_file(&project.join("idea-pitch.txt"), manifest.as_bytes(), false)?;
    Ok(format!(
        "Created {genre} project from IdeaPitch {} ({}: {} / {}) in {}",
        code.encode_handoff(),
        code.genre_str(),
        code.hook_str(),
        code.twist_str(),
        project.display()
    ))
}

fn pulse(f: u32, start: u32, mask: u16) -> u16 {
    if (start..start + 4).contains(&f) {
        mask
    } else {
        0
    }
}

/// Dual-core CI gate (`idea-machine-check --core <libretro.so>`):
/// 1. Validates `t4s-pkg-v1` family 3 (`Critic`) package contract.
/// 2. Runs 32 probe seeds through the Rust reference loop and reports an objective
///    check (the search raises the critic's own score: circular, not a quality
///    measure) apart from a structural check the critic does not score.
/// 3. Runs `examples/idea_machine/idea.s` on the libretro core across cold boot,
///    10-pitch `Y` cycle browsing, `X` `T4S Slot v1` battery SRAM save + cold reboot,
///    and live `B`-cancel between rounds 1 and 2, verifying T0 bit-exact parity.
/// 4. Decodes the console-drawn `21x21` hand-off matrix strictly from rendered RGB
///    pixels, checks byte-for-byte agreement with `T4S Slot v1` `.srm` `IdeaPitch`,
///    and feeds the decoded code through `game-maker new --from-idea` + `game-maker verify`!
pub(crate) fn check(repo: &Path, core: &Path) -> Result<String, String> {
    let critic = train_pitch_critic();
    let pkg_sha = critic.validate_package()?;

    // Probe seeds. Every gate below is a regression guard, not a quality claim: the
    // greedy search cannot lower the score it maximizes, so a raised own score only
    // shows the search and the critic still agree with each other.
    let eval = evaluate_probe_seeds(&critic);
    if eval.own_score_raised < 24
        || eval.sum_final <= eval.sum_init
        || eval.distinct_revised < 4
        || eval.legal_roundtrip != eval.seeds
    {
        return Err(format!("pitch critic probe regressed: {}", eval.summary()));
    }
    // Planted control: a critic with no preferences must raise nothing, so the
    // objective count above cannot be produced by the harness alone.
    let flat = evaluate_probe_seeds(&PitchCritic::flat());
    if flat.own_score_raised != 0 || flat.sum_final != flat.sum_init {
        return Err(format!(
            "planted flat critic raised its own score: {}",
            flat.summary()
        ));
    }

    // Reject malformed hand-off codes fail-closed.
    if PitchCode::decode_handoff("IP1-000000000000000000000000").is_ok() {
        return Err("PitchCode accepted zeroed bad-CRC handoff code".into());
    }

    let rom = build_rom(repo)?;
    let rom_hash = sfc::sha256_hex(&rom)[..12].to_owned();
    let snap = emu::CoreSnapshot::new(core)?;

    // Session 1: boot pitch #0, cycle 3 times via Y (seeds 0x0101 -> 0x0215 -> 0x0329 -> 0x043d),
    // save pitch #3 to T4S Slot v1 SRAM via X, and read back both WRAM and 21x21 screen matrix!
    let mut sram = vec![0xffu8; SRAM_8K];
    let run1 = emu::drive_battery(
        &snap.path,
        &rom,
        140,
        |f| {
            pulse(f, 20, BTN_Y)
                | pulse(f, 45, BTN_Y)
                | pulse(f, 70, BTN_Y)
                | pulse(f, 100, BTN_X)
        },
        &mut sram,
    )?;
    let w1 = run1.wram_prefix(0x0240)?;
    let canary = u16::from_le_bytes([w1[W_CANARY], w1[W_CANARY + 1]]);
    if canary != CANARY_VAL || w1[W_READY] != 1 || w1[W_STAGE] != 4 {
        return Err(format!(
            "Idea Machine session 1 invalid state: canary=${canary:04x} ready={} stage={}",
            w1[W_READY], w1[W_STAGE]
        ));
    }
    let want_tr = critic.run_agent(CYCLE_SEEDS[3], false);
    let got_seed = u16::from_le_bytes([w1[W_SEED], w1[W_SEED + 1]]);
    let got_sc_init = i16::from_le_bytes([w1[W_SCORE_INIT], w1[W_SCORE_INIT + 1]]);
    let got_sc_fin = i16::from_le_bytes([w1[W_SCORE_FIN], w1[W_SCORE_FIN + 1]]);
    let got_code = PitchCode::from_bytes(&w1[W_CODE_BYTES..W_CODE_BYTES + 12])?;
    if got_seed != CYCLE_SEEDS[3]
        || got_code != want_tr.final_code
        || got_sc_init != want_tr.score_init
        || got_sc_fin != want_tr.score_final
        || w1[W_WEAK] != want_tr.last_weak
        || w1[W_CYCLE_IDX] != 3
        || w1[W_CYCLE_CNT] != 4
        || w1[W_SAVED_OK] != 1
    {
        return Err(format!(
            "Idea Machine 65816 T0 parity mismatch: got={got_code:?} sc={got_sc_init}->{got_sc_fin} weak={} saved={}, want={want_tr:?}",
            w1[W_WEAK], w1[W_SAVED_OK]
        ));
    }

    // Decode the console-drawn 21x21 hand-off matrix strictly from RGB pixels!
    let frame1 = run1.frame.as_ref().ok_or("missing Idea Machine framebuffer")?;
    let screen_code = decode_matrix_from_frame(frame1)?;
    if screen_code != want_tr.final_code {
        return Err(format!(
            "21x21 screen matrix mismatch: screen={screen_code:?}, want={:?}",
            want_tr.final_code
        ));
    }
    let handoff = screen_code.encode_handoff();

    // Decode the T4S Slot v1 `.srm` journal using the canonical #82 codec!
    let journal = save_slots::read_journal(&sram)
        .ok_or("Idea Machine SRAM did not contain a valid T4S Slot v1 journal")?;
    if journal.slots.len() != 1 || journal.slots[0].item_type != save_slots::ItemType::IdeaPitch {
        return Err(format!(
            "unexpected Idea Machine T4S Slot v1 record: {:?}",
            journal.slots
        ));
    }
    let sram_pitch = save_slots::IdeaPitch::decode(&journal.slots[0].payload)?;
    if sram_pitch.genre != screen_code.genre_str()
        || sram_pitch.hook != screen_code.hook_str()
        || sram_pitch.twist != screen_code.twist_str()
        || sram_pitch.seed != screen_code.seed
    {
        return Err(format!(
            "SRAM IdeaPitch mismatch vs 21x21 screen code: sram={sram_pitch:?}, screen={screen_code:?}"
        ));
    }

    // Session 2: cold reboot verifies T4S Slot v1 count reload + live B-cancel during A generation!
    let mut sram_cold = sram.clone();
    let run2 = emu::drive_battery(
        &snap.path,
        &rom,
        65,
        |f| {
            // Press A at f=20 to generate seed $0101 + $0137 = $0238, while holding B
            // at f=20..30 so round 2 cancels cleanly while keeping valid round 1!
            pulse(f, 20, BTN_A) | if (20..30).contains(&f) { BTN_B } else { 0 }
        },
        &mut sram_cold,
    )?;
    let w2 = run2.wram_prefix(0x0240)?;
    let cancel_want = critic.run_agent(0x0101u16.wrapping_add(0x0137), true);
    let cancel_code = PitchCode::from_bytes(&w2[W_CODE_BYTES..W_CODE_BYTES + 12])?;
    if w2[W_BOOT_SLOTS] != 1
        || w2[W_CANCEL_CNT] != 1
        || w2[W_ROUNDS] != 1
        || cancel_code != cancel_want.final_code
    {
        return Err(format!(
            "Idea Machine cold reload / B-cancel mismatch: boot_slots={} cancels={} rounds={} code={cancel_code:?} want={:?}",
            w2[W_BOOT_SLOTS], w2[W_CANCEL_CNT], w2[W_ROUNDS], cancel_want.final_code
        ));
    }

    // Session 3: End-to-end host round trip via `game-maker new --from-idea <code>` + `game-maker verify`!
    let temp = Scratch::new("idea-maker-roundtrip")?;
    let proj_dir = temp.path().join("from-idea-cart");
    let out_dir = temp.path().join("from-idea-receipt");
    let new_args = [
        "game-maker".to_owned(),
        "new".to_owned(),
        "--from-idea".to_owned(),
        handoff.clone(),
        "--project".to_owned(),
        proj_dir.to_str().ok_or("project path")?.to_owned(),
    ];
    let _ = maker::run(&new_args)?;
    let verify_args = [
        "game-maker".to_owned(),
        "verify".to_owned(),
        "--project".to_owned(),
        proj_dir.to_str().ok_or("project path")?.to_owned(),
        "--core".to_owned(),
        snap.path.to_str().ok_or("core path")?.to_owned(),
        "--out".to_owned(),
        out_dir.to_str().ok_or("out path")?.to_owned(),
    ];
    let _ = maker::run(&verify_args)?;

    Ok(format!(
        "idea-machine-check {rom_hash} OK (pkg {}, {}, 21x21 RGB matrix == T4S Slot v1 SRAM {}, B-cancel round 1 exact, game-maker new+verify {} passed)",
        &pkg_sha[..12],
        eval.summary(),
        handoff,
        screen_code.maker_genre()
    ))
}

/// CLI helper: `idea-machine-check --core <libretro.so>`.
pub(crate) fn run_check(args: &[String]) -> Result<String, String> {
    let repo = crate::repo_flag(args)?;
    let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
    check(&repo, &core)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_raises_own_score_on_cycle_seeds_and_handoff_roundtrips() {
        let critic = train_pitch_critic();
        let pkg = critic.validate_package().unwrap();
        assert_eq!(pkg.len(), 64);

        let mut improved = 0;
        for &seed in &CYCLE_SEEDS {
            let tr = critic.run_agent(seed, false);
            tr.final_code.validate().unwrap();
            assert!(tr.score_final >= tr.score_init);
            if tr.score_final > tr.score_init {
                improved += 1;
            }
            let code_str = tr.final_code.encode_handoff();
            assert_eq!(PitchCode::decode_handoff(&code_str).unwrap(), tr.final_code);
        }
        assert!(
            improved >= 7,
            "expected the search to raise the critic's own score on >=7/10 cycle seeds, got {improved}"
        );
    }

    #[test]
    fn rom_weight_table_is_unchanged_by_the_table_refactor() {
        // The 116 bytes patched into the cartridge, pinned from the pre-refactor tables.
        let packed = train_pitch_critic().pack();
        assert_eq!(packed.len(), 116);
        assert_eq!(
            sha256_hex(&packed),
            "2e5e74c90b51e8aa2bd2160c8a1607f4bdea12dd928c8cc33cf0ae8f91f6f2ff"
        );
    }

    #[test]
    fn manifest_digests_are_bound_to_the_real_vocabulary_and_rubric() {
        // Vocabulary: every symbol appears once, in field and index order.
        let text = String::from_utf8(pitch_symbol_set_bytes()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 24);
        assert_eq!(lines[0], "genre\t0\tSIGNAL-WATCH");
        assert_eq!(lines[4], "hook\t0\tFOGHORN STOPPED AT DAWN");
        assert_eq!(lines[12], "twist\t0\tKEEPER HID THE SECOND LOG");
        assert_eq!(lines[23], "feature\t3\tT4S-SLOT-SAVE");
        for name in GENRES.iter().chain(&HOOKS).chain(&TWISTS).chain(&FEATURES) {
            assert_eq!(lines.iter().filter(|l| l.ends_with(&format!("\t{name}"))).count(), 1);
        }
        // Neither digest is the hash of a label string or of the weights any more.
        assert_ne!(
            pitch_symbol_set_sha256(),
            sha256_hex(b"idea-pitch-vocab-4x8x8x4-v1")
        );
        assert_ne!(pitch_rubric_sha256(), sha256_hex(&train_pitch_critic().pack()));

        // Rubric: every authored pair and parameter is in the digested bytes, so the
        // digest moves when any of them does.
        let rubric = String::from_utf8(pitch_rubric_bytes()).unwrap();
        let mut pair_lines = 0;
        for table in [&COHERENT_GH, &COHERENT_HT, &COHERENT_GF] {
            assert!(rubric.contains(&format!(
                "table\t{}\thit={}\tmiss={}\t",
                table.tag, table.hit, table.miss
            )));
            for &(r, c) in table.pairs {
                assert!(rubric.contains(&format!("pair\t{}\t{r}\t{c}\n", table.tag)));
                pair_lines += 1;
            }
        }
        assert_eq!(rubric.lines().filter(|l| l.starts_with("pair\t")).count(), pair_lines);
        assert!(rubric.ends_with("bias\tgenre\t4\t6\t5\t3\n"));
        let digest = |tables: &[&CoherenceTable], bias: &[i8; 4]| {
            sha256_hex(&rubric_bytes_of(tables, bias))
        };
        let real = [&COHERENT_GH, &COHERENT_HT, &COHERENT_GF];
        assert_eq!(digest(&real, &GENRE_BIAS), pitch_rubric_sha256());
        let one_pair_moved = CoherenceTable {
            pairs: &[(0, 1)],
            ..COHERENT_GH
        };
        let one_weight_moved = CoherenceTable {
            hit: 27,
            ..COHERENT_GH
        };
        for changed in [&one_pair_moved, &one_weight_moved] {
            assert_ne!(
                digest(&[changed, &COHERENT_HT, &COHERENT_GF], &GENRE_BIAS),
                pitch_rubric_sha256()
            );
        }
        assert_ne!(digest(&real, &[4, 6, 5, 4]), pitch_rubric_sha256());

        // The package manifest digest follows the measured summary and the sealed binding.
        let critic = train_pitch_critic();
        let base = critic.validate_package().unwrap();
        let scratch = Scratch::new("idea-critic-digest-test").unwrap();
        let other = critic.write_package(scratch.path(), &"0".repeat(64)).unwrap();
        assert_ne!(base, other);
        assert_ne!(base, PitchCritic::flat().validate_package().unwrap());
    }

    #[test]
    fn probe_eval_separates_the_circular_objective_check_from_the_structural_check() {
        let eval = evaluate_probe_seeds(&train_pitch_critic());
        println!("idea probe: {}", eval.summary());
        println!(
            "idea digests: pkg {} symbols {} rubric {}",
            train_pitch_critic().validate_package().unwrap(),
            pitch_symbol_set_sha256(),
            pitch_rubric_sha256()
        );
        assert_eq!(eval.seeds, 32);
        // Regression guards, the same ones `idea-machine-check` applies.
        assert!(eval.own_score_raised >= 24);
        assert!(eval.sum_final > eval.sum_init);
        assert!(eval.distinct_revised >= 4);
        assert_eq!(eval.legal_roundtrip, 32);
        // The wording must not present the circular number as a quality result.
        let summary = eval.summary();
        assert!(summary.contains("not an independent quality measure"));
        assert!(!summary.contains("held-out"));
        assert!(!summary.contains('\t'));

        // Planted control: a critic with no preferences raises nothing, while the
        // structural check still runs and still reports legal pitches.
        let flat = evaluate_probe_seeds(&PitchCritic::flat());
        assert_eq!(flat.own_score_raised, 0);
        assert_eq!(flat.sum_final, flat.sum_init);
        assert_eq!(flat.legal_roundtrip, 32);
        assert_eq!(flat.distinct_revised, flat.distinct_drafts);
    }

    #[test]
    fn scaffold_check_uses_the_real_notice_board_conversion() {
        // Hook 2 ends in a digit, which the Notice Board fact string cannot carry.
        assert_eq!(HOOKS[2], "TIDE LOG MISSING PAGE 4");
        assert!(!hook_survives_scaffold(1, 2));
        assert!(!hook_survives_scaffold(3, 2));
        assert!(hook_survives_scaffold(0, 2));
        assert!(hook_survives_scaffold(1, 1));
        assert_eq!(notice_fact("COPPER KEY ON THE LEDGE"), "COPPER KEY ON THE LEDGE   .");
    }
}
