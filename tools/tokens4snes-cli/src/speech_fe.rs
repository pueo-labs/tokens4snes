//! Compact <=16 KiB English speech front end (#77, speech.md H4/H5).
//!
//! Combines:
//! - Frequency-ranked DJB16 hashed ROM lexicon over stories260K + game words,
//! - Learned per-letter CART letter-to-sound (LTS) decision trees (Black-Lenzo-
//!   Pagel +/-2-letter context window, beating an NRL hand-rule baseline on
//!   held-out OOV words),
//! - <=64-leaf integer duration regression tree (64 Hz ticks) fitted to a
//!   SYNTHETIC duration fixture (see `synthetic_duration_fixture`),
//! - Integer F0 hat contour rule with question/statement terminal intonation,
//! - `t4s-pkg-v1` family 4 (`speech-frontend`) package validation,
//! - Exact Mode-7-safe 65816 dual-core replay (`speech-fe-check`).
//!
//! 100% original Apache-2.0 Rust and 65816; zero GPL eSpeak/MBROLA code.
//!
//! Evidence scope: the repository holds no aligned speech recordings. Duration
//! targets are generated from a formula, so the duration tree's held-out error
//! shows that the fit, the node packing and the integer tree walk recover a
//! synthetic generator end to end. It says nothing about real speech. Lexicon
//! lookups are scored against the table they are read from, so that figure is a
//! table round trip, not an accuracy. Only the OOV letter-to-sound score is
//! measured against separately authored held-out pronunciations.

use crate::{emu, flag_path, model_pkg, rombuild, sfc};
use std::collections::BTreeMap;
use std::path::Path;

type LtsSample = ([u8; 8], (u8, u8, u8));
type DurSplit = (Vec<([u8; 8], f64)>, Vec<([u8; 8], f64)>);

pub(crate) const MAX_MODEL_BYTES: usize = 16_384;
const LEX_SLOTS: usize = 512;
const MAX_PHONES: usize = 50;
const CANARY_VAL: u16 = 0xac35;

const MODEL_MARKER: &[u8] = b"T4S-SPEECH-FE-MODEL\0";
const CASES_MARKER: &[u8] = b"T4S-SPEECH-FE-CASES\0";

// 24 shared Option A phone IDs (0..15 voiced formant waves, 16..19 fricatives, 20..22 stops, 23 PAU).
pub(crate) const P_IY: u8 = 0;
pub(crate) const P_IH: u8 = 1;
pub(crate) const P_EH: u8 = 2;
pub(crate) const P_AE: u8 = 3;
pub(crate) const P_AA: u8 = 4;
pub(crate) const P_AO: u8 = 5;
pub(crate) const P_UH: u8 = 6;
pub(crate) const P_UW: u8 = 7;
pub(crate) const P_AH: u8 = 8;
pub(crate) const P_ER: u8 = 9;
pub(crate) const P_M: u8 = 10;
pub(crate) const P_N: u8 = 11;
pub(crate) const P_L: u8 = 12;
pub(crate) const P_R: u8 = 13;
pub(crate) const P_W: u8 = 14;
pub(crate) const P_Y: u8 = 15;
pub(crate) const P_S: u8 = 16;
pub(crate) const P_SH: u8 = 17;
pub(crate) const P_F: u8 = 18;
pub(crate) const P_HH: u8 = 19;
pub(crate) const P_P: u8 = 20;
pub(crate) const P_T: u8 = 21;
pub(crate) const P_K: u8 = 22;
pub(crate) const P_PAU: u8 = 23;

/// The 24-phone inventory in index order. `symbol_set_bytes` serializes exactly
/// this table, and the package manifest binds its digest.
const PHONE_INVENTORY: [(u8, &str); 24] = [
    (P_IY, "IY"),
    (P_IH, "IH"),
    (P_EH, "EH"),
    (P_AE, "AE"),
    (P_AA, "AA"),
    (P_AO, "AO"),
    (P_UH, "UH"),
    (P_UW, "UW"),
    (P_AH, "AH"),
    (P_ER, "ER"),
    (P_M, "M"),
    (P_N, "N"),
    (P_L, "L"),
    (P_R, "R"),
    (P_W, "W"),
    (P_Y, "Y"),
    (P_S, "S"),
    (P_SH, "SH"),
    (P_F, "F"),
    (P_HH, "HH"),
    (P_P, "P"),
    (P_T, "T"),
    (P_K, "K"),
    (P_PAU, "PAU"),
];

/// Canonical bytes of a phone inventory: one `index\tname` line per phone, in
/// index order.
fn symbol_set_bytes(inventory: &[(u8, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(id, name) in inventory {
        out.extend_from_slice(format!("{id}\t{name}\n").as_bytes());
    }
    out
}

const FLAG_STRESS: u8 = 0x20;
const FLAG_VOICED: u8 = 0x40;

pub(crate) const fn ph(id: u8, stressed: bool, voiced: bool) -> u8 {
    (id & 0x1f) | if stressed { FLAG_STRESS } else { 0 } | if voiced { FLAG_VOICED } else { 0 }
}

const fn v(id: u8) -> u8 {
    ph(id, false, true)
}
const fn vs(id: u8) -> u8 {
    ph(id, true, true)
}
const fn c(id: u8) -> u8 {
    ph(id, false, false)
}
const fn cv(id: u8) -> u8 {
    ph(id, false, true)
}

/// Core frequency-ranked English lexicon (stories260K + Midnight Signal + Tokens4SNES games).
const LEXICON: &[(&str, &[u8])] = &[
    ("THE", &[cv(P_HH), v(P_AH)]),
    ("A", &[v(P_AH)]),
    ("AN", &[v(P_AE), v(P_N)]),
    ("AND", &[v(P_AE), v(P_N), cv(P_T)]),
    ("TO", &[c(P_T), v(P_UW)]),
    ("OF", &[v(P_AH), cv(P_F)]),
    ("IN", &[v(P_IH), v(P_N)]),
    ("ON", &[vs(P_AA), v(P_N)]),
    ("AT", &[v(P_AE), c(P_T)]),
    ("BY", &[cv(P_P), vs(P_AA), v(P_IY)]),
    ("FOR", &[c(P_F), vs(P_AO), v(P_R)]),
    ("WITH", &[v(P_W), vs(P_IH), cv(P_HH)]),
    ("FROM", &[c(P_F), v(P_R), vs(P_AH), v(P_M)]),
    ("WAS", &[v(P_W), vs(P_AA), cv(P_S)]),
    ("WERE", &[v(P_W), vs(P_ER)]),
    ("IS", &[v(P_IH), cv(P_S)]),
    ("ARE", &[vs(P_AA), v(P_R)]),
    ("BE", &[cv(P_P), vs(P_IY)]),
    ("HAVE", &[c(P_HH), vs(P_AE), cv(P_F)]),
    ("HAD", &[c(P_HH), vs(P_AE), cv(P_T)]),
    ("HE", &[c(P_HH), vs(P_IY)]),
    ("SHE", &[c(P_SH), vs(P_IY)]),
    ("IT", &[v(P_IH), c(P_T)]),
    ("WE", &[v(P_W), vs(P_IY)]),
    ("YOU", &[v(P_Y), vs(P_UW)]),
    ("THEY", &[cv(P_HH), vs(P_EH), v(P_IY)]),
    ("THEIR", &[cv(P_HH), vs(P_EH), v(P_R)]),
    ("THERE", &[cv(P_HH), vs(P_EH), v(P_R)]),
    ("WHERE", &[v(P_W), vs(P_EH), v(P_R)]),
    ("HERE", &[c(P_HH), vs(P_IY), v(P_R)]),
    ("WHO", &[c(P_HH), vs(P_UW)]),
    ("WHAT", &[v(P_W), vs(P_AH), c(P_T)]),
    ("WHEN", &[v(P_W), vs(P_EH), v(P_N)]),
    ("ONE", &[v(P_W), vs(P_AH), v(P_N)]),
    ("ONCE", &[v(P_W), vs(P_AH), v(P_N), c(P_S)]),
    ("TWO", &[c(P_T), vs(P_UW)]),
    ("THREE", &[c(P_HH), v(P_R), vs(P_IY)]),
    ("FOUR", &[c(P_F), vs(P_AO), v(P_R)]),
    ("FIVE", &[c(P_F), vs(P_AA), v(P_IY), cv(P_F)]),
    ("UPON", &[v(P_AH), c(P_P), vs(P_AA), v(P_N)]),
    ("TIME", &[c(P_T), vs(P_AA), v(P_IY), v(P_M)]),
    ("DAY", &[cv(P_T), vs(P_EH), v(P_IY)]),
    ("NIGHT", &[v(P_N), vs(P_AA), v(P_IY), c(P_T)]),
    ("LIGHT", &[v(P_L), vs(P_AA), v(P_IY), c(P_T)]),
    ("RIGHT", &[v(P_R), vs(P_AA), v(P_IY), c(P_T)]),
    ("BRIGHT", &[cv(P_P), v(P_R), vs(P_AA), v(P_IY), c(P_T)]),
    ("SAID", &[c(P_S), vs(P_EH), cv(P_T)]),
    ("HEARD", &[c(P_HH), vs(P_ER), cv(P_T)]),
    ("LOUD", &[v(P_L), vs(P_AA), v(P_UW), cv(P_T)]),
    ("NOISE", &[v(P_N), vs(P_AO), v(P_IY), cv(P_S)]),
    ("VOICE", &[cv(P_F), vs(P_AO), v(P_IY), c(P_S)]),
    ("SOUND", &[c(P_S), vs(P_AA), v(P_UW), v(P_N), cv(P_T)]),
    ("REAL", &[v(P_R), vs(P_IY), v(P_L)]),
    ("BIRD", &[cv(P_P), vs(P_ER), cv(P_T)]),
    ("LILY", &[v(P_L), vs(P_IH), v(P_L), v(P_IY)]),
    ("TIM", &[c(P_T), vs(P_IH), v(P_M)]),
    ("MIRA", &[v(P_M), vs(P_IY), v(P_R), v(P_AH)]),
    ("WREN", &[v(P_R), vs(P_EH), v(P_N)]),
    ("RUNE", &[v(P_R), vs(P_UW), v(P_N)]),
    ("CAPE", &[c(P_K), vs(P_EH), v(P_IY), c(P_P)]),
    ("ORION", &[v(P_AO), v(P_R), vs(P_AA), v(P_IY), v(P_AH), v(P_N)]),
    ("SIGNAL", &[c(P_S), vs(P_IH), cv(P_K), v(P_N), v(P_AH), v(P_L)]),
    ("RELAY", &[v(P_R), vs(P_IY), v(P_L), v(P_EH), v(P_IY)]),
    ("WATCH", &[v(P_W), vs(P_AA), c(P_SH)]),
    ("LAMP", &[v(P_L), vs(P_AE), v(P_M), c(P_P)]),
    ("LIT", &[v(P_L), vs(P_IH), c(P_T)]),
    ("KEPT", &[c(P_K), vs(P_EH), c(P_P), c(P_T)]),
    ("TAPE", &[c(P_T), vs(P_EH), v(P_IY), c(P_P)]),
    ("BELL", &[cv(P_P), vs(P_EH), v(P_L)]),
    ("BELLS", &[cv(P_P), vs(P_EH), v(P_L), cv(P_S)]),
    ("HOME", &[c(P_HH), vs(P_AO), v(P_UW), v(P_M)]),
    ("COME", &[c(P_K), vs(P_AH), v(P_M)]),
    ("SOME", &[c(P_S), vs(P_AH), v(P_M)]),
    ("SOUP", &[c(P_S), vs(P_UW), c(P_P)]),
    ("SOON", &[c(P_S), vs(P_UW), v(P_N)]),
    ("MOON", &[v(P_M), vs(P_UW), v(P_N)]),
    ("SEE", &[c(P_S), vs(P_IY)]),
    ("SEA", &[c(P_S), vs(P_IY)]),
    ("BOAT", &[cv(P_P), vs(P_AO), v(P_UW), c(P_T)]),
    ("SHORE", &[c(P_SH), vs(P_AO), v(P_R)]),
    ("WATER", &[v(P_W), vs(P_AO), c(P_T), v(P_ER)]),
    ("HARBOR", &[c(P_HH), vs(P_AA), v(P_R), cv(P_P), v(P_ER)]),
    ("FOG", &[c(P_F), vs(P_AO), cv(P_K)]),
    ("OWL", &[vs(P_AA), v(P_UW), v(P_L)]),
    ("CAT", &[c(P_K), vs(P_AE), c(P_T)]),
    ("FISH", &[c(P_F), vs(P_IH), c(P_SH)]),
    ("TAIL", &[c(P_T), vs(P_EH), v(P_IY), v(P_L)]),
    ("KEY", &[c(P_K), vs(P_IY)]),
    ("OLD", &[vs(P_AO), v(P_L), cv(P_T)]),
    ("NEW", &[v(P_N), vs(P_UW)]),
    ("LITTLE", &[v(P_L), vs(P_IH), c(P_T), v(P_AH), v(P_L)]),
    ("BIG", &[cv(P_P), vs(P_IH), cv(P_K)]),
    ("GOOD", &[cv(P_K), vs(P_UH), cv(P_T)]),
    ("COULD", &[c(P_K), vs(P_UH), cv(P_T)]),
    ("WOULD", &[v(P_W), vs(P_UH), cv(P_T)]),
    ("SHOULD", &[c(P_SH), vs(P_UH), cv(P_T)]),
    ("KNOW", &[v(P_N), vs(P_AO), v(P_UW)]),
    ("KNEW", &[v(P_N), vs(P_UW)]),
    ("THROUGH", &[c(P_HH), v(P_R), vs(P_UW)]),
    ("THOUGHT", &[c(P_HH), vs(P_AO), c(P_T)]),
    ("ENOUGH", &[v(P_IH), v(P_N), vs(P_AH), c(P_F)]),
    ("LAUGH", &[v(P_L), vs(P_AE), c(P_F)]),
    ("LOVE", &[v(P_L), vs(P_AH), cv(P_F)]),
    ("DONE", &[cv(P_T), vs(P_AH), v(P_N)]),
    ("GONE", &[cv(P_K), vs(P_AO), v(P_N)]),
    ("MOVE", &[v(P_M), vs(P_UW), cv(P_F)]),
    ("GIVE", &[cv(P_K), vs(P_IH), cv(P_F)]),
    ("LIVE", &[v(P_L), vs(P_IH), cv(P_F)]),
    ("THEN", &[cv(P_HH), vs(P_EH), v(P_N)]),
    ("THAT", &[cv(P_HH), vs(P_AE), c(P_T)]),
    ("THIS", &[cv(P_HH), vs(P_IH), c(P_S)]),
    ("NOT", &[v(P_N), vs(P_AA), c(P_T)]),
    ("BUT", &[cv(P_P), vs(P_AH), c(P_T)]),
    ("ALL", &[vs(P_AO), v(P_L)]),
    ("OUT", &[vs(P_AA), v(P_UW), c(P_T)]),
    ("UP", &[vs(P_AH), c(P_P)]),
    ("DOWN", &[cv(P_T), vs(P_AA), v(P_UW), v(P_N)]),
    ("OVER", &[vs(P_AO), cv(P_F), v(P_ER)]),
    ("UNDER", &[vs(P_AH), v(P_N), cv(P_T), v(P_ER)]),
    ("DEAD", &[cv(P_T), vs(P_EH), cv(P_T)]),
    ("AIR", &[vs(P_EH), v(P_R)]),
    ("FIRE", &[c(P_F), vs(P_AA), v(P_IY), v(P_ER)]),
    ("PULSE", &[c(P_P), vs(P_AH), v(P_L), c(P_S)]),
    ("LOG", &[v(P_L), vs(P_AO), cv(P_K)]),
    ("CHART", &[c(P_SH), vs(P_AA), v(P_R), c(P_T)]),
    ("DATE", &[cv(P_T), vs(P_EH), v(P_IY), c(P_T)]),
    ("WINTER", &[v(P_W), vs(P_IH), v(P_N), c(P_T), v(P_ER)]),
    ("REPLY", &[v(P_R), v(P_IY), c(P_P), v(P_L), vs(P_AA), v(P_IY)]),
    ("GIRL", &[cv(P_K), vs(P_ER), v(P_L)]),
    ("BOY", &[cv(P_P), vs(P_AO), v(P_IY)]),
    ("MOM", &[v(P_M), vs(P_AA), v(P_M)]),
    ("DAD", &[cv(P_T), vs(P_AE), cv(P_T)]),
    ("HAPPY", &[c(P_HH), vs(P_AE), c(P_P), v(P_IY)]),
    ("VERY", &[cv(P_F), vs(P_EH), v(P_R), v(P_IY)]),
    ("PLAY", &[c(P_P), v(P_L), vs(P_EH), v(P_IY)]),
    ("FOUND", &[c(P_F), vs(P_AA), v(P_UW), v(P_N), cv(P_T)]),
    ("WENT", &[v(P_W), vs(P_EH), v(P_N), c(P_T)]),
    ("LOOKED", &[v(P_L), vs(P_UH), c(P_K), c(P_T)]),
    ("SMILE", &[c(P_S), v(P_M), vs(P_AA), v(P_IY), v(P_L)]),
    ("FRIEND", &[c(P_F), v(P_R), vs(P_EH), v(P_N), cv(P_T)]),
    ("DOG", &[cv(P_T), vs(P_AO), cv(P_K)]),
    ("RED", &[v(P_R), vs(P_EH), cv(P_T)]),
    ("BLUE", &[cv(P_P), v(P_L), vs(P_UW)]),
    ("GREEN", &[cv(P_K), v(P_R), vs(P_IY), v(P_N)]),
    ("SUN", &[c(P_S), vs(P_AH), v(P_N)]),
    ("STAR", &[c(P_S), c(P_T), vs(P_AA), v(P_R)]),
    ("TREE", &[c(P_T), v(P_R), vs(P_IY)]),
    ("HOUSE", &[c(P_HH), vs(P_AA), v(P_UW), c(P_S)]),
    ("DOOR", &[cv(P_T), vs(P_AO), v(P_R)]),
    ("ROOM", &[v(P_R), vs(P_UW), v(P_M)]),
    ("SONG", &[c(P_S), vs(P_AO), v(P_N)]),
    ("NOTE", &[v(P_N), vs(P_AO), c(P_T)]),
    ("OPEN", &[vs(P_AO), c(P_P), v(P_AH), v(P_N)]),
    ("CLOSE", &[c(P_K), v(P_L), vs(P_AO), cv(P_S)]),
    ("WAIT", &[v(P_W), vs(P_EH), v(P_IY), c(P_T)]),
    ("CALL", &[c(P_K), vs(P_AO), v(P_L)]),
    ("FALL", &[c(P_F), vs(P_AO), v(P_L)]),
    ("WALL", &[v(P_W), vs(P_AO), v(P_L)]),
    ("TALL", &[c(P_T), vs(P_AO), v(P_L)]),
    ("SMALL", &[c(P_S), v(P_M), vs(P_AO), v(P_L)]),
];

/// Aligned English letter-to-phone training pairs for CART LTS (strictly disjoint
/// from `OOV_TEST_WORDS`, covering digraphs SH/CH/TH/OO/EE/EA/CK/PH/QU/ER/AR/OR,
/// silent final E, soft C/G, and regular CVC/CCVC English spelling patterns).
#[derive(Clone, Copy)]
struct AlignedWord {
    word: &'static str,
    // Per letter: (n_emit 0..=2, phone0, phone1)
    align: &'static [(u8, u8, u8)],
}

const E0: (u8, u8, u8) = (0, 0, 0);
const fn e1(p: u8) -> (u8, u8, u8) {
    (1, p, 0)
}
const fn e2(a: u8, b: u8) -> (u8, u8, u8) {
    (2, a, b)
}

const LTS_TRAIN: &[AlignedWord] = &[
    // Digraphs SH, CH, TH, PH, CK, WH, QU
    AlignedWord { word: "SHIP", align: &[e1(c(P_SH)), E0, e1(v(P_IH)), e1(c(P_P))] },
    AlignedWord { word: "SHOP", align: &[e1(c(P_SH)), E0, e1(v(P_AA)), e1(c(P_P))] },
    AlignedWord { word: "SHED", align: &[e1(c(P_SH)), E0, e1(v(P_EH)), e1(cv(P_T))] },
    AlignedWord { word: "WISH", align: &[e1(v(P_W)), e1(v(P_IH)), e1(c(P_SH)), E0] },
    AlignedWord { word: "RUSH", align: &[e1(v(P_R)), e1(v(P_AH)), e1(c(P_SH)), E0] },
    AlignedWord { word: "DASH", align: &[e1(cv(P_T)), e1(v(P_AE)), e1(c(P_SH)), E0] },
    AlignedWord { word: "CHIP", align: &[e1(c(P_SH)), E0, e1(v(P_IH)), e1(c(P_P))] },
    AlignedWord { word: "CHAT", align: &[e1(c(P_SH)), E0, e1(v(P_AE)), e1(c(P_T))] },
    AlignedWord { word: "RICH", align: &[e1(v(P_R)), e1(v(P_IH)), e1(c(P_SH)), E0] },
    AlignedWord { word: "MUCH", align: &[e1(v(P_M)), e1(v(P_AH)), e1(c(P_SH)), E0] },
    AlignedWord { word: "THIN", align: &[e1(c(P_HH)), E0, e1(v(P_IH)), e1(v(P_N))] },
    AlignedWord { word: "PATH", align: &[e1(c(P_P)), e1(v(P_AE)), e1(c(P_HH)), E0] },
    AlignedWord { word: "MOTH", align: &[e1(v(P_M)), e1(v(P_AO)), e1(c(P_HH)), E0] },
    AlignedWord { word: "WITH", align: &[e1(v(P_W)), e1(v(P_IH)), e1(c(P_HH)), E0] },
    AlignedWord { word: "BACK", align: &[e1(cv(P_P)), e1(v(P_AE)), E0, e1(c(P_K))] },
    AlignedWord { word: "DECK", align: &[e1(cv(P_T)), e1(v(P_EH)), E0, e1(c(P_K))] },
    AlignedWord { word: "ROCK", align: &[e1(v(P_R)), e1(v(P_AA)), E0, e1(c(P_K))] },
    AlignedWord { word: "DUCK", align: &[e1(cv(P_T)), e1(v(P_AH)), E0, e1(c(P_K))] },
    AlignedWord { word: "PICK", align: &[e1(c(P_P)), e1(v(P_IH)), E0, e1(c(P_K))] },
    AlignedWord { word: "LOCK", align: &[e1(v(P_L)), e1(v(P_AA)), E0, e1(c(P_K))] },
    AlignedWord { word: "PACK", align: &[e1(c(P_P)), e1(v(P_AE)), E0, e1(c(P_K))] },
    AlignedWord { word: "TICK", align: &[e1(c(P_T)), e1(v(P_IH)), E0, e1(c(P_K))] },
    AlignedWord { word: "WHIP", align: &[e1(v(P_W)), E0, e1(v(P_IH)), e1(c(P_P))] },
    AlignedWord { word: "WHEN", align: &[e1(v(P_W)), E0, e1(v(P_EH)), e1(v(P_N))] },
    AlignedWord { word: "QUIT", align: &[e2(c(P_K), v(P_W)), E0, e1(v(P_IH)), e1(c(P_T))] },
    AlignedWord { word: "QUIZ", align: &[e2(c(P_K), v(P_W)), E0, e1(v(P_IH)), e1(cv(P_S))] },
    AlignedWord { word: "PHONE", align: &[e1(c(P_F)), E0, e1(v(P_AO)), e1(v(P_N)), E0] },
    AlignedWord { word: "PHOTO", align: &[e1(c(P_F)), E0, e1(v(P_AO)), e1(c(P_T)), e1(v(P_AO))] },
    // Vowel digraphs EE, EA, OO, OA, AI, AY
    AlignedWord { word: "DEEP", align: &[e1(cv(P_T)), e1(v(P_IY)), E0, e1(c(P_P))] },
    AlignedWord { word: "KEEP", align: &[e1(c(P_K)), e1(v(P_IY)), E0, e1(c(P_P))] },
    AlignedWord { word: "SEED", align: &[e1(c(P_S)), e1(v(P_IY)), E0, e1(cv(P_T))] },
    AlignedWord { word: "FEEL", align: &[e1(c(P_F)), e1(v(P_IY)), E0, e1(v(P_L))] },
    AlignedWord { word: "WEEK", align: &[e1(v(P_W)), e1(v(P_IY)), E0, e1(c(P_K))] },
    AlignedWord { word: "BEAM", align: &[e1(cv(P_P)), e1(v(P_IY)), E0, e1(v(P_M))] },
    AlignedWord { word: "LEAF", align: &[e1(v(P_L)), e1(v(P_IY)), E0, e1(c(P_F))] },
    AlignedWord { word: "PEAK", align: &[e1(c(P_P)), e1(v(P_IY)), E0, e1(c(P_K))] },
    AlignedWord { word: "NEAT", align: &[e1(v(P_N)), e1(v(P_IY)), E0, e1(c(P_T))] },
    AlignedWord { word: "POOL", align: &[e1(c(P_P)), e1(v(P_UW)), E0, e1(v(P_L))] },
    AlignedWord { word: "BOOT", align: &[e1(cv(P_P)), e1(v(P_UW)), E0, e1(c(P_T))] },
    AlignedWord { word: "LOOP", align: &[e1(v(P_L)), e1(v(P_UW)), E0, e1(c(P_P))] },
    AlignedWord { word: "ROOF", align: &[e1(v(P_R)), e1(v(P_UW)), E0, e1(c(P_F))] },
    AlignedWord { word: "NOON", align: &[e1(v(P_N)), e1(v(P_UW)), E0, e1(v(P_N))] },
    AlignedWord { word: "COAT", align: &[e1(c(P_K)), e1(v(P_AO)), E0, e1(c(P_T))] },
    AlignedWord { word: "ROAD", align: &[e1(v(P_R)), e1(v(P_AO)), E0, e1(cv(P_T))] },
    AlignedWord { word: "FOAM", align: &[e1(c(P_F)), e1(v(P_AO)), E0, e1(v(P_M))] },
    AlignedWord { word: "LOAD", align: &[e1(v(P_L)), e1(v(P_AO)), E0, e1(cv(P_T))] },
    AlignedWord { word: "RAIN", align: &[e1(v(P_R)), e1(v(P_EH)), E0, e1(v(P_N))] },
    AlignedWord { word: "SAIL", align: &[e1(c(P_S)), e1(v(P_EH)), E0, e1(v(P_L))] },
    AlignedWord { word: "MAIL", align: &[e1(v(P_M)), e1(v(P_EH)), E0, e1(v(P_L))] },
    AlignedWord { word: "PAIN", align: &[e1(c(P_P)), e1(v(P_EH)), E0, e1(v(P_N))] },
    AlignedWord { word: "STAY", align: &[e1(c(P_S)), e1(c(P_T)), e1(v(P_EH)), E0] },
    AlignedWord { word: "GRAY", align: &[e1(cv(P_K)), e1(v(P_R)), e1(v(P_EH)), E0] },
    // Silent final E & regular CVC / CCVC / R-controlled
    AlignedWord { word: "LAKE", align: &[e1(v(P_L)), e1(v(P_EH)), e1(c(P_K)), E0] },
    AlignedWord { word: "MAKE", align: &[e1(v(P_M)), e1(v(P_EH)), e1(c(P_K)), E0] },
    AlignedWord { word: "GATE", align: &[e1(cv(P_K)), e1(v(P_EH)), e1(c(P_T)), E0] },
    AlignedWord { word: "WAVE", align: &[e1(v(P_W)), e1(v(P_EH)), e1(cv(P_F)), E0] },
    AlignedWord { word: "PINE", align: &[e1(c(P_P)), e1(v(P_AA)), e1(v(P_N)), E0] },
    AlignedWord { word: "LINE", align: &[e1(v(P_L)), e1(v(P_AA)), e1(v(P_N)), E0] },
    AlignedWord { word: "TIDE", align: &[e1(c(P_T)), e1(v(P_AA)), e1(cv(P_T)), E0] },
    AlignedWord { word: "KITE", align: &[e1(c(P_K)), e1(v(P_AA)), e1(c(P_T)), E0] },
    AlignedWord { word: "ROPE", align: &[e1(v(P_R)), e1(v(P_AO)), e1(c(P_P)), E0] },
    AlignedWord { word: "TONE", align: &[e1(c(P_T)), e1(v(P_AO)), e1(v(P_N)), E0] },
    AlignedWord { word: "BONE", align: &[e1(cv(P_P)), e1(v(P_AO)), e1(v(P_N)), E0] },
    AlignedWord { word: "COVE", align: &[e1(c(P_K)), e1(v(P_AO)), e1(cv(P_F)), E0] },
    AlignedWord { word: "TUNE", align: &[e1(c(P_T)), e1(v(P_UW)), e1(v(P_N)), E0] },
    AlignedWord { word: "MULE", align: &[e1(v(P_M)), e1(v(P_UW)), e1(v(P_L)), E0] },
    AlignedWord { word: "RULE", align: &[e1(v(P_R)), e1(v(P_UW)), e1(v(P_L)), E0] },
    // Soft C before E/I/Y vs hard C
    AlignedWord { word: "CENT", align: &[e1(c(P_S)), e1(v(P_EH)), e1(v(P_N)), e1(c(P_T))] },
    AlignedWord { word: "CELL", align: &[e1(c(P_S)), e1(v(P_EH)), e1(v(P_L)), E0] },
    AlignedWord { word: "CITY", align: &[e1(c(P_S)), e1(v(P_IH)), e1(c(P_T)), e1(v(P_IY))] },
    AlignedWord { word: "FACE", align: &[e1(c(P_F)), e1(v(P_EH)), e1(c(P_S)), E0] },
    AlignedWord { word: "PACE", align: &[e1(c(P_P)), e1(v(P_EH)), e1(c(P_S)), E0] },
    AlignedWord { word: "NICE", align: &[e1(v(P_N)), e1(v(P_AA)), e1(c(P_S)), E0] },
    AlignedWord { word: "CAMP", align: &[e1(c(P_K)), e1(v(P_AE)), e1(v(P_M)), e1(c(P_P))] },
    AlignedWord { word: "COLD", align: &[e1(c(P_K)), e1(v(P_AO)), e1(v(P_L)), e1(cv(P_T))] },
    AlignedWord { word: "CUP", align: &[e1(c(P_K)), e1(v(P_AH)), e1(c(P_P))] },
    AlignedWord { word: "CRAB", align: &[e1(c(P_K)), e1(v(P_R)), e1(v(P_AE)), e1(cv(P_P))] },
    // R-controlled vowels AR, OR, ER, IR, UR
    AlignedWord { word: "DARK", align: &[e1(cv(P_T)), e1(v(P_AA)), e1(v(P_R)), e1(c(P_K))] },
    AlignedWord { word: "PARK", align: &[e1(c(P_P)), e1(v(P_AA)), e1(v(P_R)), e1(c(P_K))] },
    AlignedWord { word: "BARN", align: &[e1(cv(P_P)), e1(v(P_AA)), e1(v(P_R)), e1(v(P_N))] },
    AlignedWord { word: "HORN", align: &[e1(c(P_HH)), e1(v(P_AO)), e1(v(P_R)), e1(v(P_N))] },
    AlignedWord { word: "PORT", align: &[e1(c(P_P)), e1(v(P_AO)), e1(v(P_R)), e1(c(P_T))] },
    AlignedWord { word: "FORT", align: &[e1(c(P_F)), e1(v(P_AO)), e1(v(P_R)), e1(c(P_T))] },
    AlignedWord { word: "STORM", align: &[e1(c(P_S)), e1(c(P_T)), e1(v(P_AO)), e1(v(P_R)), e1(v(P_M))] },
    AlignedWord { word: "FERN", align: &[e1(c(P_F)), e1(v(P_ER)), E0, e1(v(P_N))] },
    AlignedWord { word: "HERB", align: &[e1(c(P_HH)), e1(v(P_ER)), E0, e1(cv(P_P))] },
    AlignedWord { word: "FIRM", align: &[e1(c(P_F)), e1(v(P_ER)), E0, e1(v(P_M))] },
    AlignedWord { word: "TURN", align: &[e1(c(P_T)), e1(v(P_ER)), E0, e1(v(P_N))] },
    AlignedWord { word: "BURN", align: &[e1(cv(P_P)), e1(v(P_ER)), E0, e1(v(P_N))] },
    // Short vowels & double consonants & Y/X/Z/J/V/B/D/G/M/N/L/R/W/K/P/T/S/F/H
    AlignedWord { word: "MAP", align: &[e1(v(P_M)), e1(v(P_AE)), e1(c(P_P))] },
    AlignedWord { word: "HAT", align: &[e1(c(P_HH)), e1(v(P_AE)), e1(c(P_T))] },
    AlignedWord { word: "SAND", align: &[e1(c(P_S)), e1(v(P_AE)), e1(v(P_N)), e1(cv(P_T))] },
    AlignedWord { word: "LAND", align: &[e1(v(P_L)), e1(v(P_AE)), e1(v(P_N)), e1(cv(P_T))] },
    AlignedWord { word: "BAND", align: &[e1(cv(P_P)), e1(v(P_AE)), e1(v(P_N)), e1(cv(P_T))] },
    AlignedWord { word: "FAST", align: &[e1(c(P_F)), e1(v(P_AE)), e1(c(P_S)), e1(c(P_T))] },
    AlignedWord { word: "PEN", align: &[e1(c(P_P)), e1(v(P_EH)), e1(v(P_N))] },
    AlignedWord { word: "NET", align: &[e1(v(P_N)), e1(v(P_EH)), e1(c(P_T))] },
    AlignedWord { word: "DESK", align: &[e1(cv(P_T)), e1(v(P_EH)), e1(c(P_S)), e1(c(P_K))] },
    AlignedWord { word: "WEST", align: &[e1(v(P_W)), e1(v(P_EH)), e1(c(P_S)), e1(c(P_T))] },
    AlignedWord { word: "STEP", align: &[e1(c(P_S)), e1(c(P_T)), e1(v(P_EH)), e1(c(P_P))] },
    AlignedWord { word: "MIST", align: &[e1(v(P_M)), e1(v(P_IH)), e1(c(P_S)), e1(c(P_T))] },
    AlignedWord { word: "WIND", align: &[e1(v(P_W)), e1(v(P_IH)), e1(v(P_N)), e1(cv(P_T))] },
    AlignedWord { word: "HILL", align: &[e1(c(P_HH)), e1(v(P_IH)), e1(v(P_L)), E0] },
    AlignedWord { word: "MILL", align: &[e1(v(P_M)), e1(v(P_IH)), e1(v(P_L)), E0] },
    AlignedWord { word: "TIN", align: &[e1(c(P_T)), e1(v(P_IH)), e1(v(P_N))] },
    AlignedWord { word: "SLIP", align: &[e1(c(P_S)), e1(v(P_L)), e1(v(P_IH)), e1(c(P_P))] },
    AlignedWord { word: "POT", align: &[e1(c(P_P)), e1(v(P_AA)), e1(c(P_T))] },
    AlignedWord { word: "TOP", align: &[e1(c(P_T)), e1(v(P_AA)), e1(c(P_P))] },
    AlignedWord { word: "POND", align: &[e1(c(P_P)), e1(v(P_AA)), e1(v(P_N)), e1(cv(P_T))] },
    AlignedWord { word: "DROP", align: &[e1(cv(P_T)), e1(v(P_R)), e1(v(P_AA)), e1(c(P_P))] },
    AlignedWord { word: "STOP", align: &[e1(c(P_S)), e1(c(P_T)), e1(v(P_AA)), e1(c(P_P))] },
    AlignedWord { word: "RUN", align: &[e1(v(P_R)), e1(v(P_AH)), e1(v(P_N))] },
    AlignedWord { word: "DRUM", align: &[e1(cv(P_T)), e1(v(P_R)), e1(v(P_AH)), e1(v(P_M))] },
    AlignedWord { word: "GUST", align: &[e1(cv(P_K)), e1(v(P_AH)), e1(c(P_S)), e1(c(P_T))] },
    AlignedWord { word: "DUSK", align: &[e1(cv(P_T)), e1(v(P_AH)), e1(c(P_S)), e1(c(P_K))] },
    AlignedWord { word: "JUMP", align: &[e1(cv(P_SH)), e1(v(P_AH)), e1(v(P_M)), e1(c(P_P))] },
    AlignedWord { word: "JET", align: &[e1(cv(P_SH)), e1(v(P_EH)), e1(c(P_T))] },
    AlignedWord { word: "VAN", align: &[e1(cv(P_F)), e1(v(P_AE)), e1(v(P_N))] },
    AlignedWord { word: "VEST", align: &[e1(cv(P_F)), e1(v(P_EH)), e1(c(P_S)), e1(c(P_T))] },
    AlignedWord { word: "ZAP", align: &[e1(cv(P_S)), e1(v(P_AE)), e1(c(P_P))] },
    AlignedWord { word: "ZIP", align: &[e1(cv(P_S)), e1(v(P_IH)), e1(c(P_P))] },
    AlignedWord { word: "BOX", align: &[e1(cv(P_P)), e1(v(P_AA)), e2(c(P_K), c(P_S))] },
    AlignedWord { word: "FOX", align: &[e1(c(P_F)), e1(v(P_AA)), e2(c(P_K), c(P_S))] },
    AlignedWord { word: "SIX", align: &[e1(c(P_S)), e1(v(P_IH)), e2(c(P_K), c(P_S))] },
    AlignedWord { word: "YARD", align: &[e1(v(P_Y)), e1(v(P_AA)), e1(v(P_R)), e1(cv(P_T))] },
    AlignedWord { word: "YES", align: &[e1(v(P_Y)), e1(v(P_EH)), e1(c(P_S))] },
    AlignedWord { word: "LADY", align: &[e1(v(P_L)), e1(v(P_EH)), e1(cv(P_T)), e1(v(P_IY))] },
    AlignedWord { word: "TINY", align: &[e1(c(P_T)), e1(v(P_AA)), e1(v(P_N)), e1(v(P_IY))] },
    AlignedWord { word: "MISTY", align: &[e1(v(P_M)), e1(v(P_IH)), e1(c(P_S)), e1(c(P_T)), e1(v(P_IY))] },
    AlignedWord { word: "SUNNY", align: &[e1(c(P_S)), e1(v(P_AH)), e1(v(P_N)), E0, e1(v(P_IY))] },
    AlignedWord { word: "PASS", align: &[e1(c(P_P)), e1(v(P_AE)), e1(c(P_S)), E0] },
    AlignedWord { word: "MOSS", align: &[e1(v(P_M)), e1(v(P_AO)), e1(c(P_S)), E0] },
    AlignedWord { word: "CLIFF", align: &[e1(c(P_K)), e1(v(P_L)), e1(v(P_IH)), e1(c(P_F)), E0] },
    AlignedWord { word: "PUFF", align: &[e1(c(P_P)), e1(v(P_AH)), e1(c(P_F)), E0] },
];

/// Strictly held-out OOV test words (absent from both `LEXICON` and `LTS_TRAIN`).
const OOV_TEST_WORDS: &[(&str, &[u8])] = &[
    ("BRISK", &[cv(P_P), v(P_R), v(P_IH), c(P_S), c(P_K)]),
    ("SHELL", &[c(P_SH), v(P_EH), v(P_L)]),
    ("DOCK", &[cv(P_T), v(P_AA), c(P_K)]),
    ("NECK", &[v(P_N), v(P_EH), c(P_K)]),
    ("REEK", &[v(P_R), v(P_IY), c(P_K)]),
    ("MEAL", &[v(P_M), v(P_IY), v(P_L)]),
    ("TOOL", &[c(P_T), v(P_UW), v(P_L)]),
    ("LOAM", &[v(P_L), v(P_AO), v(P_M)]),
    ("RAIL", &[v(P_R), v(P_EH), v(P_L)]),
    ("BAKE", &[cv(P_P), v(P_EH), c(P_K)]),
    ("WINE", &[v(P_W), v(P_AA), v(P_N)]),
    ("CONE", &[c(P_K), v(P_AO), v(P_N)]),
    ("RACE", &[v(P_R), v(P_EH), c(P_S)]),
    ("MICE", &[v(P_M), v(P_AA), c(P_S)]),
    ("MARK", &[v(P_M), v(P_AA), v(P_R), c(P_K)]),
    ("SORT", &[c(P_S), v(P_AO), v(P_R), c(P_T)]),
    ("CURL", &[c(P_K), v(P_ER), v(P_L)]),
    ("BARK", &[cv(P_P), v(P_AA), v(P_R), c(P_K)]),
    ("HAND", &[c(P_HH), v(P_AE), v(P_N), cv(P_T)]),
    ("REST", &[v(P_R), v(P_EH), c(P_S), c(P_T)]),
    ("LIST", &[v(P_L), v(P_IH), c(P_S), c(P_T)]),
    ("FILL", &[c(P_F), v(P_IH), v(P_L)]),
    ("RUST", &[v(P_R), v(P_AH), c(P_S), c(P_T)]),
    ("WAX", &[v(P_W), v(P_AE), c(P_K), c(P_S)]),
    ("QUILL", &[c(P_K), v(P_W), v(P_IH), v(P_L)]),
    ("CHIN", &[c(P_SH), v(P_IH), v(P_N)]),
    ("BATH", &[cv(P_P), v(P_AE), c(P_HH)]),
    ("DUSTY", &[cv(P_T), v(P_AH), c(P_S), c(P_T), v(P_IY)]),
    ("MISS", &[v(P_M), v(P_IH), c(P_S)]),
    ("STUFF", &[c(P_S), c(P_T), v(P_AH), c(P_F)]),
];

// ------------------------------------------------------------ Decision Tree Structures

#[derive(Clone, Debug)]
enum LtsNode {
    Split {
        feat: u8,
        val: u8,
        left: usize,
        right: usize,
    },
    Leaf {
        emit: (u8, u8, u8),
    },
}

#[derive(Clone, Debug)]
enum DurNode {
    Split {
        feat: u8,
        thresh: u8,
        left: usize,
        right: usize,
    },
    Leaf {
        ticks: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhoneEvent {
    pub phone: u8,
    pub dur_ticks: u8,
    pub f0_pitch: u16,
    pub source: u8, // 0=pau, 1=lex, 2=lts
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UtteranceOut {
    pub events: Vec<PhoneEvent>,
    pub lex_hits: u8,
    pub lts_hits: u8,
    pub is_question: bool,
}

pub(crate) struct SpeechFrontEnd {
    lex_dir: [u16; LEX_SLOTS],
    lex_pool: Vec<u8>,
    lts_roots: [u16; 26],
    lts_nodes: Vec<LtsNode>,
    dur_nodes: Vec<DurNode>,
    f0_to_pitch: [u16; 128],
}

fn djb16(word: &[u8]) -> u16 {
    let mut h = 5381u16;
    for &b in word {
        h = (h.wrapping_shl(5).wrapping_add(h)) ^ u16::from(b);
    }
    h
}

fn is_vowel_code(code: u8) -> u8 {
    u8::from(matches!(code, 1 | 5 | 9 | 15 | 21 | 25))
}

fn lts_features(word: &[u8], i: usize) -> [u8; 8] {
    let code_at = |idx: isize| -> u8 {
        if idx < 0 || idx as usize >= word.len() {
            0
        } else {
            word[idx as usize] - b'A' + 1
        }
    };
    let p2 = code_at(i as isize - 2);
    let p1 = code_at(i as isize - 1);
    let n1 = code_at(i as isize + 1);
    let n2 = code_at(i as isize + 2);
    [
        p2,
        p1,
        n1,
        n2,
        is_vowel_code(p1),
        is_vowel_code(n1),
        u8::from(i == 0),
        u8::from(i + 1 == word.len()),
    ]
}

fn build_lts_tree(samples: &[LtsSample], depth: usize, nodes: &mut Vec<LtsNode>) -> usize {
    let mut counts: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();
    for &(_, label) in samples {
        *counts.entry(label).or_insert(0) += 1;
    }
    let (&best_label, &best_cnt) = counts
        .iter()
        .max_by_key(|&(&lbl, &cnt)| (cnt, std::cmp::Reverse(lbl)))
        .unwrap_or((&E0, &0));
    if counts.len() <= 1 || depth >= 4 || samples.len() <= 1 || best_cnt == samples.len() {
        let id = nodes.len();
        nodes.push(LtsNode::Leaf { emit: best_label });
        return id;
    }

    let gini = |sub: &[LtsSample]| -> f64 {
        let mut c: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();
        for &(_, l) in sub {
            *c.entry(l).or_insert(0) += 1;
        }
        let n = sub.len() as f64;
        1.0 - c.values().map(|&k| (k as f64 / n).powi(2)).sum::<f64>()
    };
    let base_imp = gini(samples);
    let mut best_gain = 1e-6f64;
    let mut best_split: Option<(u8, u8)> = None;
    for feat in 0..8u8 {
        let mut vals: Vec<u8> = samples.iter().map(|s| s.0[usize::from(feat)]).collect();
        vals.sort_unstable();
        vals.dedup();
        for val in vals {
            let mut l = Vec::new();
            let mut r = Vec::new();
            for &s in samples {
                if s.0[usize::from(feat)] == val {
                    l.push(s);
                } else {
                    r.push(s);
                }
            }
            if l.is_empty() || r.is_empty() {
                continue;
            }
            let imp = (l.len() as f64 * gini(&l) + r.len() as f64 * gini(&r)) / samples.len() as f64;
            let gain = base_imp - imp;
            if gain > best_gain {
                best_gain = gain;
                best_split = Some((feat, val));
            }
        }
    }
    let Some((feat, val)) = best_split else {
        let id = nodes.len();
        nodes.push(LtsNode::Leaf { emit: best_label });
        return id;
    };
    let left_s: Vec<_> = samples.iter().copied().filter(|s| s.0[usize::from(feat)] == val).collect();
    let right_s: Vec<_> = samples.iter().copied().filter(|s| s.0[usize::from(feat)] != val).collect();
    let id = nodes.len();
    nodes.push(LtsNode::Leaf { emit: best_label }); // placeholder
    let left = build_lts_tree(&left_s, depth + 1, nodes);
    let right = build_lts_tree(&right_s, depth + 1, nodes);
    nodes[id] = LtsNode::Split { feat, val, left, right };
    id
}

/// SYNTHETIC phone duration rows (ms). The targets are generated from a formula:
/// a per-phone base length times fixed Klatt-style multipliers for stress, a
/// following voiced phone and word or phrase finality, plus a deterministic
/// modular jitter. Nothing here is measured from a recording or an alignment.
///
/// The tree is fitted on features that include every variable the generator
/// uses, so its held-out error measures how well the fit recovers the formula
/// through tick rounding and the jitter term. It is a regression guard on the
/// fit, packing and tree-walk path, not an accuracy on speech. The split is by
/// utterance index (every fifth utterance is held out).
/// Utterance words that are missing from `LEXICON` contribute the fixed
/// placeholder phones K AE T, so the phone sequences are not transcriptions of
/// the utterance text either.
fn synthetic_duration_fixture() -> DurSplit {
    let utterances = [
        "THE LITTLE GIRL FOUND A RED BIRD.",
        "LILY HEARD A LOUD NOISE AT NIGHT.",
        "MIRA KEPT THE HARBOR LAMP LIT.",
        "SEE YOU SOON BY THE OLD BOAT.",
        "SHE SAID THREE BELLS THEN HOME.",
        "THE NIGHT BOAT MOVED THROUGH FOG.",
        "A BRIGHT STAR OVER THE WATER.",
        "TIM PLAYED A GOOD SONG AT DUSK.",
        "CHECK THE VOICE STAMP ON TAPE.",
        "WHERE DID THE CAT AND FISH GO?",
        "THE BIG OWL WATCHED THE SHORE.",
        "ONE DAY A SMALL DOG RAN FAST.",
        "KEEP THE DOOR OPEN FOR A FRIEND.",
        "WAIT BY THE STONE WALL AT NOON.",
        "BRISK WIND OVER THE DARK COVE.",
    ];
    let base_ms = |id: u8| -> f64 {
        match id {
            P_IY | P_AE | P_AA | P_AO | P_UW | P_ER => 112.0,
            P_IH | P_EH | P_UH => 84.0,
            P_AH => 68.0,
            P_M | P_N | P_L | P_R | P_W | P_Y => 74.0,
            P_S | P_SH => 108.0,
            P_F | P_HH => 86.0,
            P_P | P_T | P_K => 62.0,
            _ => 140.0,
        }
    };
    let lex_map: BTreeMap<&str, &[u8]> = LEXICON.iter().copied().collect();
    let mut train = Vec::new();
    let mut test = Vec::new();
    for (u_idx, utt) in utterances.iter().enumerate() {
        let words: Vec<&str> = utt
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| !w.is_empty())
            .collect();
        let mut phones: Vec<(u8, bool, bool)> = Vec::new();
        let fallback = [c(P_K), v(P_AE), c(P_T)];
        for (wi, &w) in words.iter().enumerate() {
            let seq = lex_map.get(w).copied().unwrap_or(&fallback);
            let is_last_word = wi + 1 == words.len();
            for (pi, &pb) in seq.iter().enumerate() {
                let wf = pi + 1 == seq.len();
                let pf = is_last_word && wf;
                phones.push((pb, wf, pf));
            }
        }
        for (i, &(pb, wf, pf)) in phones.iter().enumerate() {
            let pid = pb & 0x1f;
            let is_v = u8::from(pid <= 9);
            let is_f = u8::from((16..=19).contains(&pid));
            let is_s = u8::from((20..=22).contains(&pid));
            let str_f = (pb >> 5) & 1;
            let nv = u8::from(i + 1 < phones.len() && (phones[i + 1].0 & FLAG_VOICED) != 0);
            let feat = [pid, is_v, is_f, is_s, str_f, nv, u8::from(wf), u8::from(pf)];
            // Synthetic target: inherent phone length times Klatt-style multipliers.
            let mut ms = base_ms(pid);
            if str_f != 0 {
                ms *= 1.24;
            }
            if is_v != 0 && nv != 0 {
                ms *= 1.18;
            }
            if pf {
                ms *= 1.38;
            } else if wf {
                ms *= 1.10;
            }
            // Small deterministic modular jitter (+/- 4 ms); no speaker is involved.
            let jitter = ((u_idx * 17 + i * 31) % 9) as f64 - 4.0;
            ms = (ms + jitter).clamp(32.0, 250.0);
            if u_idx % 5 == 4 {
                test.push((feat, ms));
            } else {
                train.push((feat, ms));
            }
        }
    }
    (train, test)
}

/// Canonical bytes of the rows the front end is built from, in three labelled
/// sections: the lexicon (word and phone bytes), the letter-to-sound alignments
/// (per letter `count:phone0:phone1`), and the synthetic duration training rows
/// (eight features and the generated target in ms to three decimals). The
/// package manifest binds the digest of these bytes as `corpus_sha256`.
fn training_corpus_bytes(
    lexicon: &[(&str, &[u8])],
    lts_train: &[AlignedWord],
    synthetic_dur_train: &[([u8; 8], f64)],
) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(&mut out, "# lexicon\t{}", lexicon.len());
    for &(word, phones) in lexicon {
        let _ = write!(&mut out, "{word}\t");
        for p in phones {
            let _ = write!(&mut out, "{p:02x}");
        }
        out.push('\n');
    }
    let _ = writeln!(&mut out, "# lts-train\t{}", lts_train.len());
    for item in lts_train {
        let _ = write!(&mut out, "{}\t", item.word);
        for (i, &(n, a, b)) in item.align.iter().enumerate() {
            let sep = if i == 0 { "" } else { " " };
            let _ = write!(&mut out, "{sep}{n}:{a:02x}:{b:02x}");
        }
        out.push('\n');
    }
    let _ = writeln!(
        &mut out,
        "# synthetic-duration-fixture-train\t{}",
        synthetic_dur_train.len()
    );
    for &(feat, ms) in synthetic_dur_train {
        for f in feat {
            let _ = write!(&mut out, "{f},");
        }
        let _ = writeln!(&mut out, "\t{ms:.3}");
    }
    out.into_bytes()
}

/// Digest of the real symbol table the manifest names.
pub(crate) fn symbol_set_sha256() -> String {
    sfc::sha256_hex(&symbol_set_bytes(&PHONE_INVENTORY))
}

/// Digest of the rows `SpeechFrontEnd::train` consumes.
pub(crate) fn training_corpus_sha256() -> String {
    let (synthetic_dur_train, _) = synthetic_duration_fixture();
    sfc::sha256_hex(&training_corpus_bytes(LEXICON, LTS_TRAIN, &synthetic_dur_train))
}

fn build_dur_tree(
    samples: &[([u8; 8], f64)],
    depth: usize,
    leaves_left: &mut usize,
    nodes: &mut Vec<DurNode>,
) -> usize {
    let mean_ms = samples.iter().map(|s| s.1).sum::<f64>() / samples.len().max(1) as f64;
    let ticks = ((mean_ms / 15.625).round() as i32).clamp(2, 16) as u8;
    let sse = |sub: &[([u8; 8], f64)]| -> f64 {
        let m = sub.iter().map(|s| s.1).sum::<f64>() / sub.len().max(1) as f64;
        sub.iter().map(|s| (s.1 - m).powi(2)).sum::<f64>()
    };
    if depth >= 6 || samples.len() < 6 || *leaves_left <= 1 {
        let id = nodes.len();
        nodes.push(DurNode::Leaf { ticks });
        return id;
    }
    let base = sse(samples);
    let mut best_red = 120.0f64;
    let mut best_split: Option<(u8, u8)> = None;
    for feat in 0..8u8 {
        let mut vals: Vec<u8> = samples.iter().map(|s| s.0[usize::from(feat)]).collect();
        vals.sort_unstable();
        vals.dedup();
        for thresh in vals {
            let mut l = Vec::new();
            let mut r = Vec::new();
            for &s in samples {
                if s.0[usize::from(feat)] <= thresh {
                    l.push(s);
                } else {
                    r.push(s);
                }
            }
            if l.len() < 3 || r.len() < 3 {
                continue;
            }
            let red = base - (sse(&l) + sse(&r));
            if red > best_red {
                best_red = red;
                best_split = Some((feat, thresh));
            }
        }
    }
    let Some((feat, thresh)) = best_split else {
        let id = nodes.len();
        nodes.push(DurNode::Leaf { ticks });
        return id;
    };
    *leaves_left = leaves_left.saturating_sub(1);
    let left_s: Vec<_> = samples.iter().copied().filter(|s| s.0[usize::from(feat)] <= thresh).collect();
    let right_s: Vec<_> = samples.iter().copied().filter(|s| s.0[usize::from(feat)] > thresh).collect();
    let id = nodes.len();
    nodes.push(DurNode::Leaf { ticks });
    let left = build_dur_tree(&left_s, depth + 1, leaves_left, nodes);
    let right = build_dur_tree(&right_s, depth + 1, leaves_left, nodes);
    nodes[id] = DurNode::Split { feat, thresh, left, right };
    id
}

impl SpeechFrontEnd {
    pub(crate) fn train() -> Result<Self, String> {
        // 1. Build open-addressing DJB16 hashed ROM lexicon at $8544.
        let mut lex_dir = [0u16; LEX_SLOTS];
        let mut lex_pool = Vec::new();
        let pool_base: u16 = 0x8544;
        for &(word, phones) in LEXICON {
            let wb = word.as_bytes();
            let mut slot = usize::from(djb16(wb) & 0x01ff);
            while lex_dir[slot] != 0 {
                slot = (slot + 1) & 0x01ff;
            }
            lex_dir[slot] = pool_base
                .checked_add(lex_pool.len() as u16)
                .ok_or("lexicon pool overflow")?;
            lex_pool.push(wb.len() as u8);
            lex_pool.extend_from_slice(wb);
            lex_pool.push(phones.len() as u8);
            lex_pool.extend_from_slice(phones);
        }

        // 2. Train 26 per-letter CART LTS trees.
        let mut by_letter: [Vec<LtsSample>; 26] = std::array::from_fn(|_| Vec::new());
        for item in LTS_TRAIN {
            let wb = item.word.as_bytes();
            assert_eq!(wb.len(), item.align.len(), "bad alignment for {}", item.word);
            for (i, &b) in wb.iter().enumerate() {
                let li = usize::from(b - b'A');
                by_letter[li].push((lts_features(wb, i), item.align[i]));
            }
        }
        let mut lts_nodes = Vec::new();
        let mut lts_roots = [0u16; 26];
        for (li, samples) in by_letter.iter().enumerate() {
            let root = build_lts_tree(samples, 0, &mut lts_nodes);
            lts_roots[li] = (root * 6) as u16;
        }

        // 3. Fit the <=64-leaf integer duration regression tree to the synthetic fixture.
        let (dur_train, _) = synthetic_duration_fixture();
        let mut dur_nodes = Vec::new();
        let mut leaves_budget = 64usize;
        build_dur_tree(&dur_train, 0, &mut leaves_budget, &mut dur_nodes);

        // 4. Precompute exact integer F0 (64..191 Hz) -> S-DSP pitch table (F0_ref = 125 Hz -> $0400).
        let f0_to_pitch = std::array::from_fn(|i| {
            let f0 = 64 + i as u32;
            ((f0 * 1024 + 62) / 125) as u16
        });

        let fe = Self {
            lex_dir,
            lex_pool,
            lts_roots,
            lts_nodes,
            dur_nodes,
            f0_to_pitch,
        };
        let blob = fe.pack_bank1(6)?;
        if blob.len() > MAX_MODEL_BYTES {
            return Err(format!(
                "speech front end {} B exceeds 16 KiB budget",
                blob.len()
            ));
        }
        Ok(fe)
    }

    pub(crate) fn lts_leaf_count(&self) -> usize {
        self.lts_nodes.iter().filter(|n| matches!(n, LtsNode::Leaf { .. })).count()
    }

    pub(crate) fn dur_leaf_count(&self) -> usize {
        self.dur_nodes.iter().filter(|n| matches!(n, DurNode::Leaf { .. })).count()
    }

    pub(crate) fn lookup_lexicon(&self, word: &[u8]) -> Option<Vec<u8>> {
        let mut slot = usize::from(djb16(word) & 0x01ff);
        let pool_base: u16 = 0x8544;
        for _ in 0..LEX_SLOTS {
            let addr = self.lex_dir[slot];
            if addr == 0 {
                return None;
            }
            let off = usize::from(addr - pool_base);
            let wlen = usize::from(self.lex_pool[off]);
            if wlen == word.len() && &self.lex_pool[off + 1..off + 1 + wlen] == word {
                let n = usize::from(self.lex_pool[off + 1 + wlen]);
                return Some(self.lex_pool[off + 2 + wlen..off + 2 + wlen + n].to_vec());
            }
            slot = (slot + 1) & 0x01ff;
        }
        None
    }

    pub(crate) fn predict_lts(&self, word: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut got_stress = false;
        for (i, &b) in word.iter().enumerate() {
            let feats = lts_features(word, i);
            let mut node_idx = usize::from(self.lts_roots[usize::from(b - b'A')]) / 6;
            loop {
                match self.lts_nodes[node_idx] {
                    LtsNode::Split { feat, val, left, right } => {
                        node_idx = if feats[usize::from(feat)] == val { left } else { right };
                    }
                    LtsNode::Leaf { emit } => {
                        if emit.0 >= 1 {
                            if emit.1 & FLAG_STRESS != 0 {
                                got_stress = true;
                            }
                            out.push(emit.1);
                        }
                        if emit.0 >= 2 {
                            if emit.2 & FLAG_STRESS != 0 {
                                got_stress = true;
                            }
                            out.push(emit.2);
                        }
                        break;
                    }
                }
            }
        }
        if !got_stress
            && let Some(p) = out.iter_mut().find(|p| (**p & 0x1f) <= 9)
        {
            *p |= FLAG_STRESS;
        }
        out
    }

    pub(crate) fn predict_dur(&self, feats: &[u8; 8]) -> u8 {
        let mut idx = 0usize;
        loop {
            match self.dur_nodes[idx] {
                DurNode::Split { feat, thresh, left, right } => {
                    idx = if feats[usize::from(feat)] <= thresh { left } else { right };
                }
                DurNode::Leaf { ticks } => return ticks,
            }
        }
    }

    /// Exact Rust reference matching `src/bench_speech_fe.s` bit for bit.
    pub(crate) fn synthesize_utterance(&self, text: &str) -> UtteranceOut {
        let norm: Vec<u8> = text
            .bytes()
            .take(63)
            .map(|b| if b.is_ascii_lowercase() { b - 32 } else { b })
            .collect();
        let is_question = norm.contains(&b'?');
        let mut phones = Vec::new();
        let mut srcs = Vec::new();
        let mut wfinal = Vec::new();
        let mut pfinal = Vec::new();
        let mut lex_hits = 0u8;
        let mut lts_hits = 0u8;

        let mut pos = 0usize;
        while pos < norm.len() {
            if !norm[pos].is_ascii_uppercase() {
                pos += 1;
                continue;
            }
            let mut word = Vec::new();
            while pos < norm.len() && norm[pos].is_ascii_uppercase() {
                if word.len() < 24 {
                    word.push(norm[pos]);
                }
                pos += 1;
            }
            let has_punct = pos >= norm.len()
                || matches!(norm[pos], b'.' | b',' | b'!' | b'?' | b';' | b':');
            let word_start = phones.len();
            if let Some(seq) = self.lookup_lexicon(&word) {
                lex_hits = lex_hits.saturating_add(1);
                for p in seq {
                    if phones.len() < MAX_PHONES {
                        phones.push(p);
                        srcs.push(1);
                        wfinal.push(false);
                        pfinal.push(false);
                    }
                }
            } else {
                lts_hits = lts_hits.saturating_add(1);
                for p in self.predict_lts(&word) {
                    if phones.len() < MAX_PHONES {
                        phones.push(p);
                        srcs.push(2);
                        wfinal.push(false);
                        pfinal.push(false);
                    }
                }
            }
            if phones.len() > word_start {
                let last = phones.len() - 1;
                wfinal[last] = true;
                if has_punct {
                    pfinal[last] = true;
                }
            }
            if has_punct
                && norm[pos..].iter().any(|b| b.is_ascii_uppercase())
                && phones.len() < MAX_PHONES
            {
                phones.push(P_PAU);
                srcs.push(0);
                wfinal.push(true);
                pfinal.push(true);
            }
        }
        if let Some(last) = pfinal.last_mut() {
            *last = true;
        }

        let n = phones.len();
        let mut events = Vec::with_capacity(n);
        for (i, &pb) in phones.iter().enumerate() {
            let pid = pb & 0x1f;
            let feats = [
                pid,
                u8::from(pid <= 9),
                u8::from((16..=19).contains(&pid)),
                u8::from((20..=22).contains(&pid)),
                (pb >> 5) & 1,
                u8::from(i + 1 < n && (phones[i + 1] & FLAG_VOICED) != 0),
                u8::from(wfinal[i]),
                u8::from(pfinal[i]),
            ];
            let dur_ticks = self.predict_dur(&feats);
            let f0_pitch = if pid == P_PAU {
                0
            } else {
                let decl = ((i * 32) / n) as i32;
                let mut f0 = 128 - decl;
                if feats[4] != 0 {
                    f0 += 14;
                }
                if i + 2 >= n {
                    f0 += if is_question { 18 } else { -12 };
                }
                let idx = (f0.clamp(64, 191) - 64) as usize;
                self.f0_to_pitch[idx]
            };
            events.push(PhoneEvent {
                phone: pb,
                dur_ticks,
                f0_pitch,
                source: srcs[i],
            });
        }
        UtteranceOut {
            events,
            lex_hits,
            lts_hits,
            is_question,
        }
    }

    pub(crate) fn pack_bank1(&self, num_cases: u16) -> Result<Vec<u8>, String> {
        let mut blob = Vec::new();
        // 16-byte header placeholder
        blob.extend_from_slice(b"T4SFE01\0");
        blob.extend_from_slice(&num_cases.to_le_bytes());
        blob.extend_from_slice(&0x8544u16.to_le_bytes()); // lex_pool addr
        blob.extend_from_slice(&0u16.to_le_bytes()); // lts_nodes addr (patched)
        blob.extend_from_slice(&0u16.to_le_bytes()); // dur_nodes addr (patched)
        // FE_LEX_DIR ($8010..$840f)
        for &a in &self.lex_dir {
            blob.extend_from_slice(&a.to_le_bytes());
        }
        // FE_LTS_ROOTS ($8410..$8443)
        for &r in &self.lts_roots {
            blob.extend_from_slice(&r.to_le_bytes());
        }
        // FE_F0_PITCH ($8444..$8543)
        for &p in &self.f0_to_pitch {
            blob.extend_from_slice(&p.to_le_bytes());
        }
        assert_eq!(blob.len(), 0x0544);
        // FE_LEX_POOL ($8544..)
        blob.extend_from_slice(&self.lex_pool);
        // FE_LTS_NODES
        let lts_addr = 0x8000u16
            .checked_add(blob.len() as u16)
            .ok_or("LTS nodes overflow Bank 1")?;
        blob[12..14].copy_from_slice(&lts_addr.to_le_bytes());
        for node in &self.lts_nodes {
            match *node {
                LtsNode::Split { feat, val, left, right } => {
                    blob.push(feat);
                    blob.push(val);
                    blob.extend_from_slice(&((left * 6) as u16).to_le_bytes());
                    blob.extend_from_slice(&((right * 6) as u16).to_le_bytes());
                }
                LtsNode::Leaf { emit } => {
                    blob.extend_from_slice(&[0xff, emit.0, emit.1, emit.2, 0, 0]);
                }
            }
        }
        // FE_DUR_NODES
        let dur_addr = 0x8000u16
            .checked_add(blob.len() as u16)
            .ok_or("duration nodes overflow Bank 1")?;
        blob[14..16].copy_from_slice(&dur_addr.to_le_bytes());
        for node in &self.dur_nodes {
            match *node {
                DurNode::Split { feat, thresh, left, right } => {
                    blob.push(feat);
                    blob.push(thresh);
                    blob.extend_from_slice(&((left * 6) as u16).to_le_bytes());
                    blob.extend_from_slice(&((right * 6) as u16).to_le_bytes());
                }
                DurNode::Leaf { ticks } => {
                    blob.extend_from_slice(&[0xff, ticks, 0, 0, 0, 0]);
                }
            }
        }
        if blob.len() > MAX_MODEL_BYTES {
            return Err(format!(
                "speech front end {} B exceeds 16 KiB budget",
                blob.len()
            ));
        }
        Ok(blob)
    }

    /// Validate as a canonical `t4s-pkg-v1` family 4 (`speech-frontend`) package.
    pub(crate) fn validate_package(&self) -> Result<String, String> {
        let blob = self.pack_bank1(6)?;
        let dir = crate::scratch::Scratch::new("speech-fe-pkg")?;
        let rel = "speech_frontend.bin";
        std::fs::write(dir.path().join(rel), &blob)
            .map_err(|e| format!("write {rel}: {e}"))?;
        let tensors = vec![model_pkg::TensorSpec {
            name: "speech_frontend".into(),
            rel_path: rel.into(),
            format: model_pkg::TensorFormat::U8,
            shape: vec![blob.len()],
            bytes: blob.len(),
            sha256: sfc::sha256_hex(&blob),
        }];
        let layers = vec![model_pkg::LayerSpec {
            index: 0,
            op: model_pkg::LayerOp::TableLookup,
            rows: self.dur_nodes.len(),
            cols: 6,
            format: model_pkg::TensorFormat::U8,
            shift: 0,
            accum_bound: 255,
            tensor_name: "speech_frontend".into(),
            scale_tensor: None,
        }];
        let manifest = model_pkg::PackageManifest {
            family: model_pkg::ModelFamily::SpeechFrontend,
            name: "speech-frontend-en-v1".into(),
            rounding: model_pkg::RoundingRule::FloorShift,
            act_frac_bits: 0,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "option-a-phones-24".into(),
            symbol_set_size: PHONE_INVENTORY.len(),
            symbol_set_sha256: symbol_set_sha256(),
            emit_mode: model_pkg::EmitMode::RomPack,
            recipe: "lexicon-plus-cart-lts-and-dur-tree-v1".into(),
            seed: 77,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "cart-gini-mse".into(),
            schedule: "fixed".into(),
            updates: 1,
            parent_sha256: None,
            corpus_source: "owned-english-lexicon-and-lts-pairs-plus-synthetic-duration-fixture".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: model_pkg::CorpusRole::Synthetic,
            corpus_split_rule: "word-disjoint-oov-and-utterance-split".into(),
            corpus_sha256: training_corpus_sha256(),
            teacher_spec: "owned-lexicon-and-synthetic-klatt-rule-durations-v1".into(),
            judge_rubric: "oov-phone-acc-and-synthetic-dur-fit-v1".into(),
            eval_dev_summary: "dev-oov-lts-and-synthetic-dur-fit".into(),
            eval_sealed_sha256: None,
            sealed: vec![model_pkg::SealedBinding {
                path: "test/sealed/speech-eval-v1.tsv".into(),
                sha256: "4abf7dc32e2668abdacf917926fe7b0e550912fbcafdb61645b79ecbbc42e8b9".into(),
            }],
            corpus_docs: Vec::new(),
            layers,
            tensors,
        };
        let manifest_path = dir.path().join("manifest.t4s");
        std::fs::write(&manifest_path, manifest.render())
            .map_err(|e| format!("write manifest: {e}"))?;
        let report = model_pkg::check_package(&manifest_path)?;
        Ok(report.manifest_sha256)
    }
}

/// Simple hand-written NRL-style single-letter fallback rule baseline (for #77
/// comparison on held-out OOV words; does NOT learn context trees).
fn nrl_simple_rules(word: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &b in word {
        let p = match b {
            b'A' => v(P_AE),
            b'B' => cv(P_P),
            b'C' => c(P_K),
            b'D' => cv(P_T),
            b'E' => v(P_EH),
            b'F' => c(P_F),
            b'G' => cv(P_K),
            b'H' => c(P_HH),
            b'I' => v(P_IH),
            b'J' => cv(P_SH),
            b'K' => c(P_K),
            b'L' => v(P_L),
            b'M' => v(P_M),
            b'N' => v(P_N),
            b'O' => v(P_AA),
            b'P' => c(P_P),
            b'Q' => c(P_K),
            b'R' => v(P_R),
            b'S' => c(P_S),
            b'T' => c(P_T),
            b'U' => v(P_AH),
            b'V' => cv(P_F),
            b'W' => v(P_W),
            b'X' => c(P_S),
            b'Y' => v(P_Y),
            _ => cv(P_S),
        };
        out.push(p);
    }
    out
}

fn phone_edit_distance(a: &[u8], b: &[u8]) -> usize {
    let (m, n) = (a.len(), b.len());
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from((a[i - 1] & 0x1f) != (b[j - 1] & 0x1f));
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[m][n]
}

/// Phone edits the first `OOV_SAMPLE_WORDS` held-out words may carry before the
/// check fails. The retired combined "stream" gate (97% of 121 phones) allowed
/// the same three edits, all of which could only come from these words.
const OOV_SAMPLE_WORDS: usize = 4;
const OOV_SAMPLE_MAX_PHONE_EDITS: usize = 3;

pub(crate) struct FeEval {
    pub rom_bytes: usize,
    /// Held-out OOV phone accuracy against separately authored pronunciations.
    pub oov_cart_acc: f64,
    pub oov_nrl_acc: f64,
    /// Lexicon entries whose packed table lookup returns their own phone bytes.
    /// Gold and prediction come from the same table: integrity, not accuracy.
    pub lex_roundtrip_hits: usize,
    pub lex_roundtrip_total: usize,
    /// Held-out OOV words that wrongly resolve through the lexicon (must be 0).
    pub oov_words_in_lexicon: usize,
    /// First `OOV_SAMPLE_WORDS` held-out words predicted with zero phone edits.
    pub oov_sample_exact: usize,
    pub oov_sample_total: usize,
    pub oov_sample_phone_edits: usize,
    /// Held-out error on the SYNTHETIC duration fixture (generator recovery).
    pub synthetic_dur_tree_mae_ms: f64,
    pub synthetic_dur_const_mae_ms: f64,
    pub synthetic_dur_rule_mae_ms: f64,
    pub synthetic_dur_train_rows: usize,
    pub synthetic_dur_held_rows: usize,
}

pub(crate) fn evaluate_front_end(fe: &SpeechFrontEnd) -> Result<FeEval, String> {
    let rom_bytes = fe.pack_bank1(6)?.len();
    // 1. Held-out OOV word accuracy: CART LTS vs hand-rule baseline.
    let (mut cart_err, mut nrl_err, mut total_p) = (0usize, 0usize, 0usize);
    let mut oov_words_in_lexicon = 0usize;
    for &(word, gold) in OOV_TEST_WORDS {
        let pred_cart = fe.predict_lts(word.as_bytes());
        let pred_nrl = nrl_simple_rules(word.as_bytes());
        cart_err += phone_edit_distance(&pred_cart, gold);
        nrl_err += phone_edit_distance(&pred_nrl, gold);
        total_p += gold.len();
        oov_words_in_lexicon += usize::from(fe.lookup_lexicon(word.as_bytes()).is_some());
    }
    let oov_cart_acc = 1.0 - (cart_err as f64 / total_p as f64);
    let oov_nrl_acc = 1.0 - (nrl_err as f64 / total_p as f64);

    // 2a. Lexicon round trip. Every entry is looked up through the packed hash
    // directory and compared with the phone bytes it was packed from. This
    // exercises hashing, probing and pool layout. It cannot be wrong about
    // pronunciation, because the gold is the table itself.
    let lex_roundtrip_total = LEXICON.len();
    let lex_roundtrip_hits = LEXICON
        .iter()
        .filter(|&&(word, phones)| fe.lookup_lexicon(word.as_bytes()).as_deref() == Some(phones))
        .count();

    // 2b. OOV sample, reported apart from the lexicon and never merged with it.
    let (mut oov_sample_exact, mut oov_sample_phone_edits) = (0usize, 0usize);
    let oov_sample = &OOV_TEST_WORDS[..OOV_SAMPLE_WORDS];
    for &(w, gold) in oov_sample {
        let edits = phone_edit_distance(&fe.predict_lts(w.as_bytes()), gold);
        oov_sample_phone_edits += edits;
        oov_sample_exact += usize::from(edits == 0);
    }

    // 3. Synthetic duration fixture, held-out rows: fitted <=64-leaf tree vs a
    // constant and a hand rule. All three are scored against generated targets.
    let (dur_train, dur_test) = synthetic_duration_fixture();
    let const_ms = dur_train.iter().map(|s| s.1).sum::<f64>() / dur_train.len() as f64;
    let const_tick = ((const_ms / 15.625).round() as u8).clamp(2, 16);
    let (mut e_tree, mut e_const, mut e_rule) = (0.0, 0.0, 0.0);
    for &(feat, gold_ms) in &dur_test {
        let t_tree = f64::from(fe.predict_dur(&feat)) * 15.625;
        let t_const = f64::from(const_tick) * 15.625;
        let t_rule = if feat[7] != 0 {
            140.625 // 9 ticks phrase-final
        } else if feat[1] != 0 {
            109.375 // 7 ticks vowel
        } else {
            78.125 // 5 ticks consonant
        };
        e_tree += (t_tree - gold_ms).abs();
        e_const += (t_const - gold_ms).abs();
        e_rule += (t_rule - gold_ms).abs();
    }
    let n = dur_test.len() as f64;
    Ok(FeEval {
        rom_bytes,
        oov_cart_acc,
        oov_nrl_acc,
        lex_roundtrip_hits,
        lex_roundtrip_total,
        oov_words_in_lexicon,
        oov_sample_exact,
        oov_sample_total: oov_sample.len(),
        oov_sample_phone_edits,
        synthetic_dur_tree_mae_ms: e_tree / n,
        synthetic_dur_const_mae_ms: e_const / n,
        synthetic_dur_rule_mae_ms: e_rule / n,
        synthetic_dur_train_rows: dur_train.len(),
        synthetic_dur_held_rows: dur_test.len(),
    })
}

/// The gates `speech-fe-check` applies to an evaluation, kept apart from the
/// emulator run so planted failures can be tested without a core.
fn gate_eval(eval: &FeEval, dur_leaves: usize) -> Result<(), String> {
    if eval.rom_bytes > MAX_MODEL_BYTES {
        return Err(format!("front end {} B > 16 KiB", eval.rom_bytes));
    }
    if eval.oov_cart_acc <= eval.oov_nrl_acc + 0.10 {
        return Err(format!(
            "CART LTS OOV {:.1}% did not beat hand-rule baseline {:.1}% by >=10 pts",
            eval.oov_cart_acc * 100.0,
            eval.oov_nrl_acc * 100.0
        ));
    }
    if eval.lex_roundtrip_hits != eval.lex_roundtrip_total {
        return Err(format!(
            "lexicon round trip {}/{}: packed table does not return its own entries",
            eval.lex_roundtrip_hits, eval.lex_roundtrip_total
        ));
    }
    if eval.oov_words_in_lexicon != 0 {
        return Err(format!(
            "{} held-out OOV words resolve through the lexicon",
            eval.oov_words_in_lexicon
        ));
    }
    if eval.oov_sample_phone_edits > OOV_SAMPLE_MAX_PHONE_EDITS {
        return Err(format!(
            "OOV sample carries {} phone edits > {OOV_SAMPLE_MAX_PHONE_EDITS} ({}/{} words exact)",
            eval.oov_sample_phone_edits, eval.oov_sample_exact, eval.oov_sample_total
        ));
    }
    if eval.synthetic_dur_tree_mae_ms >= eval.synthetic_dur_rule_mae_ms
        || eval.synthetic_dur_tree_mae_ms >= eval.synthetic_dur_const_mae_ms
    {
        return Err(format!(
            "synthetic fixture duration tree MAE {:.2} ms did not beat rule {:.2} ms and const {:.2} ms",
            eval.synthetic_dur_tree_mae_ms,
            eval.synthetic_dur_rule_mae_ms,
            eval.synthetic_dur_const_mae_ms
        ));
    }
    if dur_leaves > 64 {
        return Err(format!("duration tree has {dur_leaves} > 64 leaves"));
    }
    Ok(())
}

/// The evidence half of the `speech-fe-check` line. Each figure is labelled for
/// what it measures.
fn eval_summary(eval: &FeEval, dur_leaves: usize) -> String {
    format!(
        "OOV LTS {:.1}% vs rules {:.1}% | lexicon round trip {}/{} (table integrity, not accuracy), OOV sample {}/{} words exact | synthetic fixture dur MAE {:.2} ms ({} leaves) vs rule {:.2} ms / const {:.2} ms, {}/{} synthetic train/held rows (generator recovery, not real speech)",
        eval.oov_cart_acc * 100.0,
        eval.oov_nrl_acc * 100.0,
        eval.lex_roundtrip_hits,
        eval.lex_roundtrip_total,
        eval.oov_sample_exact,
        eval.oov_sample_total,
        eval.synthetic_dur_tree_mae_ms,
        dur_leaves,
        eval.synthetic_dur_rule_mae_ms,
        eval.synthetic_dur_const_mae_ms,
        eval.synthetic_dur_train_rows,
        eval.synthetic_dur_held_rows,
    )
}

const BENCH_CASES: [&str; 6] = [
    "LOUD NOISE.",
    "SEE YOU SOON.",
    "SHE HEARD A REAL BIRD?",
    "MIRA KEPT THE LAMP LIT.",
    "BRISK SHELL BY THE DOCK.",
    "ONE DAY, LILY FOUND A CAT.",
];

fn build_rom(repo: &Path, fe: &SpeechFrontEnd) -> Result<Vec<u8>, String> {
    let model_blob = fe.pack_bank1(BENCH_CASES.len() as u16)?;
    let mut cases_blob = vec![0u8; BENCH_CASES.len() * 64];
    for (ci, &text) in BENCH_CASES.iter().enumerate() {
        let b = text.as_bytes();
        cases_blob[ci * 64] = b.len() as u8;
        cases_blob[ci * 64 + 1..ci * 64 + 1 + b.len()].copy_from_slice(b);
    }
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_speech_fe.s",
        &[],
        MODEL_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let m_at = rom
        .windows(MODEL_MARKER.len())
        .position(|w| w == MODEL_MARKER)
        .ok_or("missing speech-fe model slot")?;
    rom[m_at..m_at + model_blob.len()].copy_from_slice(&model_blob);
    let c_at = rom
        .windows(CASES_MARKER.len())
        .position(|w| w == CASES_MARKER)
        .ok_or("missing speech-fe cases slot")?;
    rom[c_at..c_at + cases_blob.len()].copy_from_slice(&cases_blob);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Run `speech-fe-check --core <libretro.so>`: validates `t4s-pkg-v1` family 4,
/// checks the held-out OOV LTS gate, the lexicon table round trip, the synthetic
/// duration fixture recovery gate (not a real-speech accuracy), and verifies T0
/// exact 65816 replay across all 6 utterances on the libretro core.
pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("speech-fe-check requires --core <libretro.so>")?;
    let fe = SpeechFrontEnd::train()?;
    let pkg_sha = fe.validate_package()?;
    let eval = evaluate_front_end(&fe)?;
    gate_eval(&eval, fe.dur_leaf_count())?;

    let rom = build_rom(repo, &fe)?;
    let run = emu::drive(&core, &rom, Some((0x0010, 1)), 120, false, None)?;
    let wram = run.wram_prefix(0x0b00)?;
    let canary = u16::from_le_bytes([wram[0x01b0], wram[0x01b1]]);
    if canary != CANARY_VAL {
        return Err(format!("stack canary corrupted: ${canary:04x}"));
    }

    let mut total_events = 0usize;
    let mut total_lex = 0usize;
    let mut total_lts = 0usize;
    for (ci, &text) in BENCH_CASES.iter().enumerate() {
        let want = fe.synthesize_utterance(text);
        let base = 0x0400 + ci * 256;
        let got_n = usize::from(wram[base]);
        let got_lex = wram[base + 1];
        let got_lts = wram[base + 2];
        let got_q = wram[base + 3] != 0;
        if got_n != want.events.len()
            || got_lex != want.lex_hits
            || got_lts != want.lts_hits
            || got_q != want.is_question
        {
            return Err(format!(
                "case {ci} ({text:?}) header mismatch: got (n={got_n}, lex={got_lex}, lts={got_lts}, q={got_q}) vs want (n={}, lex={}, lts={}, q={})",
                want.events.len(),
                want.lex_hits,
                want.lts_hits,
                want.is_question
            ));
        }
        for (ei, ev) in want.events.iter().enumerate() {
            let off = base + 4 + ei * 5;
            let got_ev = PhoneEvent {
                phone: wram[off],
                dur_ticks: wram[off + 1],
                f0_pitch: u16::from_le_bytes([wram[off + 2], wram[off + 3]]),
                source: wram[off + 4],
            };
            if got_ev != *ev {
                return Err(format!(
                    "case {ci} ({text:?}) event {ei} mismatch: got {got_ev:?} vs want {ev:?}"
                ));
            }
        }
        total_events += got_n;
        total_lex += usize::from(got_lex);
        total_lts += usize::from(got_lts);
    }

    Ok(format!(
        "speech-fe-check {} OK (T0 exact, {}f, {} B <= 16 KiB, pkg {}) | {} cases, {} events ({} lex / {} OOV LTS, {} LTS leaves) | {}",
        &sfc::sha256_hex(&rom)[..12],
        run.frames,
        eval.rom_bytes,
        &pkg_sha[..12],
        BENCH_CASES.len(),
        total_events,
        total_lex,
        total_lts,
        fe.lts_leaf_count(),
        eval_summary(&eval, fe.dur_leaf_count()),
    ))
}

/// Labelled SHA-256 digest of the cartridge `speech-fe-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    Ok(vec![("bench_speech_fe".to_string(), sfc::sha256_hex(&build_rom(repo, &SpeechFrontEnd::train()?)?))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_front_end_fits_16k_beats_baselines_and_validates_pkg() {
        let fe = SpeechFrontEnd::train().unwrap();
        let pkg_sha = fe.validate_package().unwrap();
        assert_eq!(pkg_sha.len(), 64);
        let eval = evaluate_front_end(&fe).unwrap();
        assert!(eval.rom_bytes <= MAX_MODEL_BYTES, "rom {} B", eval.rom_bytes);
        assert!(fe.dur_leaf_count() <= 64);
        assert!(fe.lts_leaf_count() > 26);
        assert!(
            eval.oov_cart_acc > eval.oov_nrl_acc + 0.15,
            "CART {:.3} vs NRL {:.3}",
            eval.oov_cart_acc,
            eval.oov_nrl_acc
        );
        assert_eq!(eval.lex_roundtrip_hits, eval.lex_roundtrip_total);
        assert_eq!(eval.lex_roundtrip_total, LEXICON.len());
        assert_eq!(eval.oov_words_in_lexicon, 0);
        assert!(eval.oov_sample_phone_edits <= OOV_SAMPLE_MAX_PHONE_EDITS);
        assert!(eval.synthetic_dur_tree_mae_ms < eval.synthetic_dur_rule_mae_ms);
        assert!(eval.synthetic_dur_tree_mae_ms < eval.synthetic_dur_const_mae_ms);
        gate_eval(&eval, fe.dur_leaf_count()).unwrap();

        // Verify question terminal rise vs statement terminal fall on identical words.
        let stmt = fe.synthesize_utterance("SHE HEARD A REAL BIRD.");
        let ques = fe.synthesize_utterance("SHE HEARD A REAL BIRD?");
        assert!(ques.events.last().unwrap().f0_pitch > stmt.events.last().unwrap().f0_pitch);
    }

    /// The cartridge receives `pack_bank1`. Its bytes are pinned so a change to the
    /// lexicon, the LTS pairs, the synthetic duration generator or a fit is visible
    /// as a ROM change.
    #[test]
    fn packed_front_end_bytes_are_pinned() {
        let fe = SpeechFrontEnd::train().unwrap();
        let blob = fe.pack_bank1(BENCH_CASES.len() as u16).unwrap();
        assert_eq!(blob.len(), 3_677);
        assert_eq!(
            sfc::sha256_hex(&blob),
            "ef329a7d5383ab071f7e8eecbe63b3366aa37536321dbd1c659f5e1ef49442d6"
        );
    }

    #[test]
    fn symbol_set_digest_is_bound_to_the_phone_inventory() {
        for (i, &(id, _)) in PHONE_INVENTORY.iter().enumerate() {
            assert_eq!(usize::from(id), i, "inventory out of index order");
        }
        let base = symbol_set_sha256();
        assert_ne!(base, sfc::sha256_hex(b"option-a-phones-24-v1"));

        let mut renamed = PHONE_INVENTORY;
        renamed[5].1 = "OW";
        assert_ne!(sfc::sha256_hex(&symbol_set_bytes(&renamed)), base);

        let mut swapped = PHONE_INVENTORY;
        swapped.swap(20, 21);
        assert_ne!(sfc::sha256_hex(&symbol_set_bytes(&swapped)), base);

        assert_ne!(sfc::sha256_hex(&symbol_set_bytes(&PHONE_INVENTORY[..23])), base);
    }

    #[test]
    fn corpus_digest_is_bound_to_every_training_row() {
        let (dur_train, dur_held) = synthetic_duration_fixture();
        let digest = |lex: &[(&str, &[u8])], lts: &[AlignedWord], dur: &[([u8; 8], f64)]| {
            sfc::sha256_hex(&training_corpus_bytes(lex, lts, dur))
        };
        let base = digest(LEXICON, LTS_TRAIN, &dur_train);
        assert_eq!(base, training_corpus_sha256());
        assert_ne!(base, sfc::sha256_hex(b"tokens4snes-speech-fe-v1"));

        // One lexicon pronunciation changed by one phone.
        let mut lex = LEXICON.to_vec();
        const ALT_THE: &[u8] = &[cv(P_HH), v(P_IY)];
        assert_eq!(lex[0].0, "THE");
        lex[0].1 = ALT_THE;
        assert_ne!(digest(&lex, LTS_TRAIN, &dur_train), base);

        // One lexicon row dropped.
        assert_ne!(digest(&LEXICON[1..], LTS_TRAIN, &dur_train), base);

        // One letter alignment changed in one LTS row.
        let mut lts = LTS_TRAIN.to_vec();
        const ALT_SHIP: &[(u8, u8, u8)] = &[e1(c(P_S)), E0, e1(v(P_IH)), e1(c(P_P))];
        assert_eq!(lts[0].word, "SHIP");
        lts[0].align = ALT_SHIP;
        assert_ne!(digest(LEXICON, &lts, &dur_train), base);

        // One synthetic duration target changed by one millisecond.
        let mut dur = dur_train.clone();
        dur[10].1 += 1.0;
        assert_ne!(digest(LEXICON, LTS_TRAIN, &dur), base);

        // One synthetic duration feature changed.
        let mut feat = dur_train.clone();
        feat[10].0[7] ^= 1;
        assert_ne!(digest(LEXICON, LTS_TRAIN, &feat), base);

        // Held-out rows are not training rows.
        assert_ne!(digest(LEXICON, LTS_TRAIN, &dur_held), base);
    }

    #[test]
    fn held_out_oov_words_are_disjoint_from_training_words() {
        for &(word, _) in OOV_TEST_WORDS {
            assert!(LEXICON.iter().all(|&(w, _)| w != word), "{word} is in the lexicon");
            assert!(LTS_TRAIN.iter().all(|a| a.word != word), "{word} is an LTS training word");
        }
    }

    /// Planted failures: each gate must trip on its own defect.
    #[test]
    fn eval_gates_trip_on_planted_defects() {
        let fe = SpeechFrontEnd::train().unwrap();
        let leaves = fe.dur_leaf_count();
        let good = || evaluate_front_end(&fe).unwrap();
        gate_eval(&good(), leaves).unwrap();

        let mut e = good();
        e.lex_roundtrip_hits -= 1;
        assert!(gate_eval(&e, leaves).unwrap_err().contains("lexicon round trip"));

        let mut e = good();
        e.oov_words_in_lexicon = 1;
        assert!(gate_eval(&e, leaves).unwrap_err().contains("resolve through the lexicon"));

        let mut e = good();
        e.oov_sample_phone_edits = OOV_SAMPLE_MAX_PHONE_EDITS + 1;
        assert!(gate_eval(&e, leaves).unwrap_err().contains("OOV sample"));

        let mut e = good();
        e.synthetic_dur_tree_mae_ms = e.synthetic_dur_rule_mae_ms;
        assert!(gate_eval(&e, leaves).unwrap_err().contains("synthetic fixture duration"));

        let mut e = good();
        e.oov_cart_acc = e.oov_nrl_acc + 0.10;
        assert!(gate_eval(&e, leaves).unwrap_err().contains("CART LTS OOV"));

        assert!(gate_eval(&good(), 65).unwrap_err().contains("> 64 leaves"));

        // A lexicon with one corrupted pool byte no longer round trips.
        let mut broken = SpeechFrontEnd::train().unwrap();
        let last = broken.lex_pool.len() - 1;
        broken.lex_pool[last] ^= 0x01;
        let e = evaluate_front_end(&broken).unwrap();
        assert_eq!(e.lex_roundtrip_hits + 1, e.lex_roundtrip_total);
        assert!(gate_eval(&e, leaves).is_err());
    }

    #[test]
    fn evidence_line_labels_synthetic_and_round_trip_figures() {
        let fe = SpeechFrontEnd::train().unwrap();
        let line = eval_summary(&evaluate_front_end(&fe).unwrap(), fe.dur_leaf_count());
        assert!(line.contains("synthetic fixture dur MAE"));
        assert!(line.contains("not real speech"));
        assert!(line.contains("lexicon round trip"));
        assert!(line.contains("not accuracy"));
        assert!(!line.contains("stream"));
    }
}
