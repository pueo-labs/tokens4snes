//! Native 65816 Fast Picture Planner (#73) for t4s-pkg-v1 Family 2.
//!
//! Fits a compact (~17 KiB) integer hashed-bag + T3 ternary MLP + directional
//! pairwise source-target relation scorer in pure Rust `std`, validates its
//! canonical `t4s-pkg-v1` (family 2 `picture-planner`) package, assembles
//! `src/bench_planner.s` (256 KiB LoROM), and verifies byte-for-byte T0 parity
//! of typed plans and 108-byte Scene Composer WRAM records on Snes9x and Mesen-S.

use crate::composer::{kit, reference as comp_ref};
use crate::model_pkg::{
    CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
    SealedBinding, TensorFormat, TensorSpec, check_package, sha256_hex,
};
use crate::{emu, flag_path, rombuild, scratch::Scratch, sfc};
use std::collections::HashSet;
use std::path::Path;

const DATA_MARKER: &[u8] = b"T4SPLANNER1\0";
const CAP_MARKER: &[u8] = b"T4SPLAN-CAP\0";

const NCON: usize = 23;
const BUCKETS: usize = 256;
const D_EMB: usize = 24;
const H_HID: usize = 24;
const N_HEADS: usize = 104;
const PAIR_BUCKETS: usize = 128;
const PAIR_DENSE: usize = 8;
const SLOTS: usize = 6;
const MAX_OBJ: usize = 8;

const K_LIGHTHOUSE: u8 = 0;
const K_FERRY: u8 = 1;
const K_PIER: u8 = 2;
const K_BOAT: u8 = 3;
const K_SAILBOAT: u8 = 4;
const K_PINE: u8 = 5;
const K_MOON: u8 = 6;
const K_SUN: u8 = 7;
const K_TURTLE: u8 = 8;
const K_LOG: u8 = 9;
const K_BIRD: u8 = 10;
const K_WILLOW: u8 = 11;
const K_KETTLE: u8 = 12;
const K_LAMP: u8 = 13;
const K_TABLE: u8 = 14;
const K_BELL: u8 = 15;
const K_LANTERN: u8 = 16;
const K_KEY: u8 = 17;
const K_CASE: u8 = 18;
const K_WINDOW: u8 = 19;
const K_DOOR: u8 = 20;
const K_FOX: u8 = 21;
const K_BOARD: u8 = 22;

const ROOM: u8 = 2;
const NO_TARGET: u8 = 0xff;
const R_ON: u8 = 1;
const R_BY: u8 = 2;
const R_IN: u8 = 3;
const R_UNDER: u8 = 4;
const R_NEARWATER: u8 = 5;

const KIT_SUBJECTS: [&[u8]; 3] = [
    &[
        K_LIGHTHOUSE,
        K_FERRY,
        K_PIER,
        K_BOAT,
        K_SAILBOAT,
        K_PINE,
        K_MOON,
        K_SUN,
    ],
    &[K_TURTLE, K_LOG, K_BIRD, K_SUN, K_WILLOW, K_FOX],
    &[
        K_WINDOW, K_BOARD, K_DOOR, K_CASE, K_TABLE, K_KETTLE, K_LAMP, K_LANTERN, K_BELL, K_KEY,
    ],
];

const COUNTABLE: [u8; 12] = [
    K_BOAT, K_SAILBOAT, K_PINE, K_TURTLE, K_LOG, K_BIRD, K_WILLOW, K_LAMP, K_BELL, K_LANTERN,
    K_KEY, K_WINDOW,
];

const GALLERY_ITEMS: [u8; 4] = [K_BELL, K_LANTERN, K_KEY, K_CASE];

/// Compact ROM word-to-concept synonym table (project-owned + standard synonyms, <= 128 entries).
const SYNONYMS: &[(&str, u8)] = &[
    ("LIGHTHOUSE", K_LIGHTHOUSE),
    ("BEACON", K_LIGHTHOUSE),
    ("TOWER", K_LIGHTHOUSE),
    ("FERRY", K_FERRY),
    ("VESSEL", K_FERRY),
    ("SHIP", K_FERRY),
    ("PIER", K_PIER),
    ("DOCK", K_PIER),
    ("JETTY", K_PIER),
    ("WHARF", K_PIER),
    ("BOAT", K_BOAT),
    ("BOATS", K_BOAT),
    ("ROWBOAT", K_BOAT),
    ("ROWBOATS", K_BOAT),
    ("SKIFF", K_BOAT),
    ("SKIFFS", K_BOAT),
    ("SAILBOAT", K_SAILBOAT),
    ("SAILBOATS", K_SAILBOAT),
    ("YACHT", K_SAILBOAT),
    ("SLOOP", K_SAILBOAT),
    ("PINE", K_PINE),
    ("PINES", K_PINE),
    ("TREE", K_PINE),
    ("TREES", K_PINE),
    ("CONIFER", K_PINE),
    ("CONIFERS", K_PINE),
    ("FIR", K_PINE),
    ("MOON", K_MOON),
    ("CRESCENT", K_MOON),
    ("SUN", K_SUN),
    ("TURTLE", K_TURTLE),
    ("TURTLES", K_TURTLE),
    ("TORTOISE", K_TURTLE),
    ("TORTOISES", K_TURTLE),
    ("TERRAPIN", K_TURTLE),
    ("LOG", K_LOG),
    ("LOGS", K_LOG),
    ("TIMBER", K_LOG),
    ("DRIFTWOOD", K_LOG),
    ("BIRD", K_BIRD),
    ("BIRDS", K_BIRD),
    ("KINGFISHER", K_BIRD),
    ("HERON", K_BIRD),
    ("WREN", K_BIRD),
    ("WILLOW", K_WILLOW),
    ("WILLOWS", K_WILLOW),
    ("KETTLE", K_KETTLE),
    ("TEAPOT", K_KETTLE),
    ("LAMP", K_LAMP),
    ("LAMPS", K_LAMP),
    ("TABLE", K_TABLE),
    ("DESK", K_TABLE),
    ("WORKBENCH", K_TABLE),
    ("BELL", K_BELL),
    ("BELLS", K_BELL),
    ("CHIME", K_BELL),
    ("LANTERN", K_LANTERN),
    ("LANTERNS", K_LANTERN),
    ("SCONCE", K_LANTERN),
    ("KEY", K_KEY),
    ("KEYS", K_KEY),
    ("CASE", K_CASE),
    ("VITRINE", K_CASE),
    ("CABINET", K_CASE),
    ("WINDOW", K_WINDOW),
    ("WINDOWS", K_WINDOW),
    ("CASEMENT", K_WINDOW),
    ("DOOR", K_DOOR),
    ("DOORWAY", K_DOOR),
    ("FOX", K_FOX),
    ("VIXEN", K_FOX),
    ("BOARD", K_BOARD),
];

/// Canonical bytes of the concept symbol set: one `concept<TAB>index<TAB>NAME<LF>` line
/// per concept in index order. A concept's name is its first `SYNONYMS` entry.
fn concept_symbol_set_bytes() -> Result<Vec<u8>, String> {
    symbol_set_bytes_of(SYNONYMS)
}

fn symbol_set_bytes_of(synonyms: &[(&str, u8)]) -> Result<Vec<u8>, String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    for c in 0..NCON {
        let name = synonyms
            .iter()
            .find(|&&(_, k)| usize::from(k) == c)
            .map(|&(word, _)| word)
            .ok_or_else(|| format!("concept {c} has no name in the synonym table"))?;
        let _ = writeln!(out, "concept\t{c}\t{name}");
    }
    Ok(out.into_bytes())
}

/// Canonical bytes of the rows the planner is fitted to, in fitting order: a u32
/// little-endian row count, then per row a u16 little-endian caption length, the caption,
/// a u16 little-endian plan length and the plan's canonical bytes.
fn training_corpus_bytes(rows: &[(String, TypedPlan)]) -> Vec<u8> {
    let mut out = (rows.len() as u32).to_le_bytes().to_vec();
    for (caption, plan) in rows {
        let plan_bytes = plan.canonical_bytes();
        out.extend_from_slice(&(caption.len() as u16).to_le_bytes());
        out.extend_from_slice(caption.as_bytes());
        out.extend_from_slice(&(plan_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&plan_bytes);
    }
    out
}

/// The deterministic training rows `train_cart_planner` fits: the generator's output with
/// every held-out panel caption excluded.
fn training_rows() -> Vec<(String, TypedPlan)> {
    let held_out = held_out_compositional_panel();
    let held_set: HashSet<&str> = held_out.iter().map(|c| c.caption).collect();
    generate_training_examples(&held_set)
}

/// WRAM addresses mirroring `src/bench_planner.s`.
const W_CANARY: usize = 0x01b0;
const W_STATUS_DONE: usize = 0x0200;
const W_STATUS_STAGE: usize = 0x0201;
const W_FRAMES: usize = 0x0202;
const W_NFEATS: usize = 0x0204;
const W_NWORDS: usize = 0x0206;
const W_CANCEL_SEEN: usize = 0x0208;
const W_Q0: usize = 0x0260;
const W_Q1: usize = 0x0280;
const W_OUT_LOGITS: usize = 0x0400;
const W_PLAN_OUT: usize = 0x0500;
const W_COMP_REC_OUT: usize = 0x0540;

fn sky(c: u8) -> bool {
    c == K_MOON || c == K_SUN
}

fn countable_idx(c: u8) -> Option<usize> {
    COUNTABLE.iter().position(|&k| k == c)
}

fn rel_ok(rel: u8, s: u8, t: u8) -> bool {
    if s == t || sky(s) {
        return false;
    }
    match rel {
        R_ON => {
            (t == K_LOG && matches!(s, K_TURTLE | K_BIRD))
                || (t == K_TABLE
                    && matches!(s, K_KETTLE | K_LAMP | K_BELL | K_LANTERN | K_KEY))
        }
        R_BY => !sky(t),
        R_IN => {
            (t == K_CASE && matches!(s, K_BELL | K_LANTERN | K_KEY | K_LAMP | K_KETTLE))
                || (t == K_WINDOW && matches!(s, K_LAMP | K_LANTERN))
        }
        R_UNDER => {
            sky(t)
                || (t == K_WILLOW && matches!(s, K_TURTLE | K_FOX | K_BIRD | K_LOG))
                || (t == K_TABLE && matches!(s, K_BELL | K_KEY | K_LANTERN | K_KETTLE))
        }
        _ => false,
    }
}

fn rel_ok_mask(s: u8, t: u8) -> u8 {
    let mut m = 0u8;
    for r in 1..=4u8 {
        if rel_ok(r, s, t) {
            m |= 1 << r;
        }
    }
    m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Ent {
    pub concept: u8,
    pub count: u8,
    pub rel: u8,
    pub target: u8,
    pub near: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypedPlan {
    pub kit: u8,
    pub gallery: bool,
    pub time: u8,
    pub ents: Vec<Ent>,
}

impl TypedPlan {
    pub fn has(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.concept == c)
    }
    fn is_target(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.rel != 0 && e.target == c)
    }
    fn is_source(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.concept == c && e.rel != 0)
    }
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = vec![
            self.kit,
            u8::from(self.gallery),
            self.time,
            self.ents.len() as u8,
        ];
        for e in &self.ents {
            out.extend([e.concept, e.count, e.rel, e.target, u8::from(e.near)]);
        }
        out
    }
    pub fn to_composer_plan(&self) -> comp_ref::Plan {
        let order = cart_order(self);
        let pos = |c: u8| order.iter().position(|&i| self.ents[i].concept == c).unwrap() as u8;
        let mut rels = Vec::new();
        let mut srels = Vec::new();
        for (k, &i) in order.iter().enumerate() {
            let e = self.ents[i];
            if e.rel != 0 {
                rels.push((k as u8, e.rel, pos(e.target)));
            }
            if e.near {
                srels.push((k as u8, R_NEARWATER));
            }
        }
        comp_ref::Plan {
            kit: usize::from(self.kit),
            gallery: self.gallery,
            time: self.time,
            items: order
                .iter()
                .map(|&i| (self.ents[i].concept, self.ents[i].count))
                .collect(),
            rels,
            srels,
        }
    }
    pub fn composer_record(&self) -> [u8; 108] {
        composer_record_from_plan(&self.to_composer_plan())
    }
}

pub(crate) fn composer_record_from_plan(k: &comp_ref::Plan) -> [u8; 108] {
    let mut out = [0u8; 108];
    let hdr = [
        k.kit as u16,
        u16::from(k.gallery),
        u16::from(k.time),
        k.items.len() as u16,
        k.rels.len() as u16,
        k.srels.len() as u16,
    ];
    for (i, w) in hdr.iter().enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&w.to_le_bytes());
    }
    for (i, &(key, cnt)) in k.items.iter().take(8).enumerate() {
        out[12 + 2 * i] = key;
        out[12 + 2 * i + 1] = cnt;
    }
    for (i, &(a, r, b)) in k.rels.iter().take(16).enumerate() {
        out[28 + 4 * i] = a;
        out[28 + 4 * i + 1] = r;
        out[28 + 4 * i + 2] = b;
        out[28 + 4 * i + 3] = 0;
    }
    for (i, &(a, r)) in k.srels.iter().take(8).enumerate() {
        out[92 + 2 * i] = a;
        out[92 + 2 * i + 1] = r;
    }
    out
}

fn canonical_from_keyword(k: &comp_ref::Plan) -> TypedPlan {
    let mut ents: Vec<Ent> = Vec::new();
    for (i, &(c, n)) in k.items.iter().enumerate() {
        if ents.iter().any(|e| e.concept == c) {
            continue;
        }
        let (rel, target) = k
            .rels
            .iter()
            .find(|r| usize::from(r.0) == i)
            .map_or((0, NO_TARGET), |r| (r.1, k.items[usize::from(r.2)].0));
        let near = k.srels.iter().any(|s| usize::from(s.0) == i);
        ents.push(Ent {
            concept: c,
            count: n,
            rel,
            target,
            near,
        });
    }
    ents.sort();
    TypedPlan {
        kit: k.kit as u8,
        gallery: k.gallery,
        time: k.time,
        ents,
    }
}

fn cart_order(p: &TypedPlan) -> Vec<usize> {
    let rank = |e: &Ent| -> u8 {
        if e.rel != 0 {
            0
        } else if sky(e.concept) {
            3
        } else if p.is_target(e.concept) {
            2
        } else {
            1
        }
    };
    let mut idx: Vec<usize> = (0..p.ents.len()).collect();
    idx.sort_by_key(|&i| (rank(&p.ents[i]), i));
    idx
}

pub(crate) fn check_legal(p: &TypedPlan) -> Result<(), String> {
    if p.kit > 2 || p.time > 2 {
        return Err("kit or time out of range".into());
    }
    if p.ents.is_empty() || p.ents.len() > SLOTS {
        return Err(format!("invalid entity count {}", p.ents.len()));
    }
    if p.gallery && p.kit != ROOM {
        return Err("gallery outside room kit".into());
    }
    let total: usize = p.ents.iter().map(|e| usize::from(e.count)).sum();
    if total > MAX_OBJ {
        return Err(format!("total objects {total} > {MAX_OBJ}"));
    }
    if p.has(K_MOON) && p.has(K_SUN) {
        return Err("moon and sun together".into());
    }
    if p.has(K_MOON) && p.time != 2 {
        return Err("moon outside night".into());
    }
    if p.has(K_SUN) && p.time == 2 {
        return Err("sun at night".into());
    }
    if p.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept)) && !p.gallery {
        return Err("gallery item without gallery flag".into());
    }
    for (i, e) in p.ents.iter().enumerate() {
        if i > 0 && p.ents[i - 1].concept >= e.concept {
            return Err("entities not sorted".into());
        }
        if !KIT_SUBJECTS[usize::from(p.kit)].contains(&e.concept) {
            return Err(format!("concept {} not in kit {}", e.concept, p.kit));
        }
        if !(1..=3).contains(&e.count) || (e.count > 1 && countable_idx(e.concept).is_none()) {
            return Err(format!("illegal count {} for {}", e.count, e.concept));
        }
        if e.rel != 0 {
            if !p.has(e.target) || !rel_ok(e.rel, e.concept, e.target) {
                return Err(format!(
                    "illegal relation {}->{} ({})",
                    e.concept, e.target, e.rel
                ));
            }
            if p.is_target(e.concept) || p.is_source(e.target) {
                return Err("chained relation".into());
            }
        } else if e.target != NO_TARGET {
            return Err("target without relation".into());
        }
        if e.near
            && (p.kit == ROOM || e.rel != 0 || p.is_target(e.concept) || sky(e.concept))
        {
            return Err("illegal near-water".into());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- exact 65816 DJB16 hash

fn djb_step(h: u16, b: u8) -> u16 {
    (h << 5).wrapping_add(h) ^ u16::from(b)
}

fn djb_init(kind: u8) -> u16 {
    djb_step(5381, kind)
}

fn djb_feed(mut h: u16, bytes: &[u8]) -> u16 {
    for &b in bytes {
        h = djb_step(h, b);
    }
    h
}

fn djb_fold8(h: u16) -> u8 {
    let b = ((h ^ (h >> 8)) & 0xff) as u8;
    if b < 32 { b | 32 } else { b }
}

fn djb_fold7(h: u16) -> u8 {
    ((h ^ (h >> 8)) & 0x7f) as u8
}

fn lookup_syn(word: &str) -> Option<u8> {
    if word.len() >= 15 {
        return None;
    }
    SYNONYMS.iter().find(|&&(w, _)| w == word).map(|&(_, c)| c)
}

struct ExtractedCaption {
    words: Vec<String>,
    classes: Vec<Option<u8>>,
    ubucks: Vec<u8>,
    cbucks: Vec<u8>,
    feat_bits: [u8; 32],
    n_feats: u16,
}

fn extract_caption_features(caption: &str) -> ExtractedCaption {
    let bytes = caption.as_bytes();
    let cap_len = bytes.len().min(64);
    let mut words = Vec::new();
    let mut i = 0;
    while i < cap_len && bytes[i] != 0 {
        while i < cap_len && bytes[i] == b' ' {
            i += 1;
        }
        let start = i;
        while i < cap_len && bytes[i] != 0 && bytes[i] != b' ' {
            i += 1;
        }
        if i > start {
            let w = std::str::from_utf8(&bytes[start..i]).unwrap_or("");
            if !matches!(w, "A" | "AN" | "THE") && words.len() < 16 {
                words.push(w.to_string());
            }
        }
    }
    let classes: Vec<Option<u8>> = words.iter().map(|w| lookup_syn(w)).collect();
    let mut feat_bits = [0u8; 32];
    let mut set_bit = |b: u8| {
        feat_bits[usize::from(b >> 3)] |= 1 << (b & 7);
    };
    let mut ubucks = Vec::with_capacity(words.len());
    let mut cbucks = vec![0u8; words.len()];

    for idx in 0..words.len() {
        let ub = djb_fold8(djb_feed(djb_init(b'U'), words[idx].as_bytes()));
        ubucks.push(ub);
        set_bit(ub);

        let mut hb = djb_init(b'B');
        if idx == 0 {
            hb = djb_step(hb, b'^');
        } else {
            hb = djb_feed(hb, words[idx - 1].as_bytes());
        }
        hb = djb_step(hb, b' ');
        hb = djb_feed(hb, words[idx].as_bytes());
        set_bit(djb_fold8(hb));

        if let Some(c) = classes[idx] {
            cbucks[idx] = c;
            set_bit(c);
        }

        if classes[idx].is_some() || (idx > 0 && classes[idx - 1].is_some()) {
            let mut hd = djb_init(b'D');
            if idx == 0 {
                hd = djb_step(hd, b'^');
            } else if let Some(pc) = classes[idx - 1] {
                hd = djb_feed(hd, format!("#{pc}").as_bytes());
            } else {
                hd = djb_feed(hd, words[idx - 1].as_bytes());
            }
            hd = djb_step(hd, b' ');
            if let Some(c) = classes[idx] {
                hd = djb_feed(hd, format!("#{c}").as_bytes());
            } else {
                hd = djb_feed(hd, words[idx].as_bytes());
            }
            set_bit(djb_fold8(hd));
        }
    }
    if let Some(last) = words.len().checked_sub(1) {
        let mut hb = djb_feed(djb_init(b'B'), words[last].as_bytes());
        hb = djb_step(hb, b' ');
        hb = djb_step(hb, b'$');
        set_bit(djb_fold8(hb));
        if let Some(c) = classes[last] {
            let mut hd = djb_feed(djb_init(b'D'), format!("#{c}").as_bytes());
            hd = djb_step(hd, b' ');
            hd = djb_step(hd, b'$');
            set_bit(djb_fold8(hd));
        }
    }
    let n_feats: u16 = feat_bits.iter().map(|b| b.count_ones() as u16).sum();
    ExtractedCaption {
        words,
        classes,
        ubucks,
        cbucks,
        feat_bits,
        n_feats,
    }
}

fn active_buckets(bits: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    for (byte_i, &b) in bits.iter().enumerate() {
        for bit in 0..8 {
            if (b >> bit) & 1 != 0 {
                out.push(byte_i * 8 + bit);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- Cartridge model + integer reference

pub(crate) struct CartPlanner {
    pub emb: Vec<i8>,       // [256 * 24]
    pub vt: Vec<i8>,        // [256 * 23]
    pub vbias: [i16; NCON], // [23]
    pub w1_t3: Vec<u8>,     // [24 * 8] pre-doubled codes 0,2,..,52
    pub b1: [i16; H_HID],
    pub whead_t3: Vec<u8>, // [104 * 8] pre-doubled codes 0,2,..,52
    pub bhead: [i16; N_HEADS],
    pub pair_w: Vec<i8>, // [5 * 128]
    pub pair_b: [i16; 5],
    pub pair_d: Vec<i8>, // [5 * 8]
}

pub(crate) struct InferTrace {
    pub n_words: u16,
    pub n_feats: u16,
    pub q0: [i8; D_EMB],
    pub q1: [u8; H_HID],
    pub out_logits: [i16; N_HEADS],
    pub plan: TypedPlan,
    pub plan_bytes: Vec<u8>,
    pub comp_record: [u8; 108],
}

fn t3_build_tables(q: &[i8; 24]) -> [[i16; 27]; 8] {
    let mut tbl = [[0i16; 27]; 8];
    for g in 0..8 {
        let a = i16::from(q[3 * g]);
        let b = i16::from(q[3 * g + 1]);
        let c = i16::from(q[3 * g + 2]);
        let va = [-a, 0, a];
        let vb = [-b, 0, b];
        let vc = [-c, 0, c];
        let mut idx = 0;
        for &x0 in &va {
            for &x1 in &vb {
                for &x2 in &vc {
                    tbl[g][idx] = x0.wrapping_add(x1).wrapping_add(x2);
                    idx += 1;
                }
            }
        }
    }
    tbl
}

fn pack_t3_doubled(trits: &[i8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(trits.len() / 3);
    for chunk in trits.as_chunks::<3>().0 {
        let code = (chunk[0] + 1) * 9 + (chunk[1] + 1) * 3 + (chunk[2] + 1);
        out.push((code as u8) * 2);
    }
    out
}

fn extract_pair_bits_and_dense(
    words: &[String],
    word_pos: &[Option<usize>; NCON],
    present: &[u8],
    src_c: u8,
    tgt_c: u8,
    lmask: u8,
) -> ([u8; 16], [i8; PAIR_DENSE]) {
    let mut bits = [0u8; 16];
    let mut set_p = |b: u8| {
        let idx = usize::from(b & 0x7f);
        bits[idx >> 3] |= 1 << (idx & 7);
    };
    set_p(0);

    let mut dense = [0i8; PAIR_DENSE];
    for (r, slot) in dense.iter_mut().enumerate().take(4) {
        *slot = if ((lmask >> (r + 1)) & 1) != 0 { 2 } else { -2 };
    }

    let ps = word_pos[usize::from(src_c)];
    let pt = word_pos[usize::from(tgt_c)];
    match (ps, pt) {
        (Some(is), Some(it)) if is != it => {
            let forward = is < it;
            let dir = if forward { b'F' } else { b'R' };
            let (lo, hi) = if forward { (is, it) } else { (it, is) };
            if forward {
                dense[4] = 2;
                dense[5] = 0;
            } else {
                dense[4] = 0;
                dense[5] = 2;
            }
            let mut interv = 0u8;
            for &other in present {
                if other == src_c || other == tgt_c {
                    continue;
                }
                if let Some(po) = word_pos[usize::from(other)]
                    && po > lo
                    && po < hi
                    && interv < 2
                {
                    interv += 1;
                }
            }
            if interv == 0 {
                dense[6] = 2;
                dense[7] = 0;
            } else {
                dense[6] = 0;
                dense[7] = 2;
            }
            let dist = (hi - lo).min(6) as u8;
            let hd = djb_step(djb_step(djb_init(dir), b'D'), b'0' + dist);
            set_p(djb_fold7(hd));
            let hi_h = djb_step(djb_step(djb_init(dir), b'I'), b'0' + interv);
            set_p(djb_fold7(hi_h));

            for k in (lo + 1)..hi {
                let hm = djb_feed(djb_step(djb_init(dir), b'M'), words[k].as_bytes());
                set_p(djb_fold7(hm));
                if interv == 0 {
                    let hz = djb_feed(djb_step(djb_init(dir), b'Z'), words[k].as_bytes());
                    set_p(djb_fold7(hz));
                }
                if k + 1 < hi {
                    let mut hp = djb_feed(djb_step(djb_init(dir), b'P'), words[k].as_bytes());
                    hp = djb_step(hp, b' ');
                    hp = djb_feed(hp, words[k + 1].as_bytes());
                    set_p(djb_fold7(hp));
                }
            }
            if hi + 1 < words.len() {
                let ha = djb_feed(djb_step(djb_init(dir), b'A'), words[hi + 1].as_bytes());
                set_p(djb_fold7(ha));
                if hi + 2 < words.len() {
                    let hb = djb_feed(djb_step(djb_init(dir), b'B'), words[hi + 2].as_bytes());
                    set_p(djb_fold7(hb));
                    let mut hq = djb_feed(djb_step(djb_init(dir), b'Q'), words[hi + 1].as_bytes());
                    hq = djb_step(hq, b' ');
                    hq = djb_feed(hq, words[hi + 2].as_bytes());
                    set_p(djb_fold7(hq));
                }
            }
            if lo > 0 {
                let hl = djb_feed(djb_step(djb_init(dir), b'L'), words[lo - 1].as_bytes());
                set_p(djb_fold7(hl));
            }
        }
        _ => {
            let hu = djb_step(djb_init(b'U'), b'A' + lmask);
            set_p(djb_fold7(hu));
        }
    }
    (bits, dense)
}

impl CartPlanner {
    fn localize(&self, ex: &ExtractedCaption) -> [Option<usize>; NCON] {
        let mut word_pos = [None; NCON];
        for (c, slot) in word_pos.iter_mut().enumerate() {
            let mut best_m = 0i16;
            let mut best_i: Option<usize> = None;
            for i in 0..ex.words.len() {
                let mut sc = i16::from(self.vt[usize::from(ex.ubucks[i]) * NCON + c]);
                if let Some(mc) = ex.classes[i] {
                    let cs = i16::from(self.vt[usize::from(ex.cbucks[i]) * NCON + c]);
                    if cs > sc {
                        sc = cs;
                    }
                    if usize::from(mc) == c {
                        sc = sc.wrapping_add(64);
                    }
                }
                if sc > best_m {
                    best_m = sc;
                    best_i = Some(i);
                }
            }
            *slot = best_i;
        }
        word_pos
    }

    pub fn infer(&self, caption: &str) -> InferTrace {
        let ex = extract_caption_features(caption);
        let active = active_buckets(&ex.feat_bits);

        let mut x0_acc = [0i16; D_EMB];
        let mut vscore = [-256i16; NCON];
        for &b in &active {
            let erow = &self.emb[b * D_EMB..(b + 1) * D_EMB];
            for (acc, &w) in x0_acc.iter_mut().zip(erow) {
                *acc = acc.wrapping_add(i16::from(w));
            }
            let vrow = &self.vt[b * NCON..(b + 1) * NCON];
            for (vs, &w) in vscore.iter_mut().zip(vrow) {
                let wi = i16::from(w);
                if wi > *vs {
                    *vs = wi;
                }
            }
        }
        for (vs, &vb) in vscore.iter_mut().zip(&self.vbias) {
            let base = if *vs == -256 { 0 } else { *vs };
            *vs = base.wrapping_add(vb);
        }
        let mut q0 = [0i8; D_EMB];
        for (dst, &acc) in q0.iter_mut().zip(&x0_acc) {
            *dst = (acc >> 1).clamp(-127, 127) as i8;
        }
        let word_pos = self.localize(&ex);

        // Stage 3: T3 hidden layer
        let tbl0 = t3_build_tables(&q0);
        let mut q1 = [0u8; H_HID];
        for (r, slot) in q1.iter_mut().enumerate() {
            let mut acc = self.b1[r];
            for (g, tbl_g) in tbl0.iter().enumerate() {
                let code = usize::from(self.w1_t3[r * 8 + g] >> 1);
                acc = acc.wrapping_add(tbl_g[code]);
            }
            *slot = if acc < 0 { 0 } else { ((acc >> 3).min(127)) as u8 };
        }

        // Stage 4: T3 head layer
        let mut q1_i8 = [0i8; H_HID];
        for (dst, &src) in q1_i8.iter_mut().zip(&q1) {
            *dst = src as i8;
        }
        let tbl1 = t3_build_tables(&q1_i8);
        let mut out_logits = [0i16; N_HEADS];
        for (r, out) in out_logits.iter_mut().enumerate() {
            let mut acc = self.bhead[r];
            for (g, tbl_g) in tbl1.iter().enumerate() {
                let code = usize::from(self.whead_t3[r * 8 + g] >> 1);
                acc = acc.wrapping_add(tbl_g[code]);
            }
            *out = acc;
        }

        // Stage 5: legality-masked decode
        let argmax_i16 = |slice: &[i16]| -> u8 {
            let mut best_i = 0usize;
            let mut best_v = slice[0];
            for (i, &v) in slice.iter().enumerate().skip(1) {
                if v > best_v {
                    best_v = v;
                    best_i = i;
                }
            }
            best_i as u8
        };

        let kit = argmax_i16(&out_logits[0..3]);
        let mut cands: Vec<u8> = KIT_SUBJECTS[usize::from(kit)].to_vec();
        cands.sort_by(|&a, &b| {
            vscore[usize::from(b)]
                .cmp(&vscore[usize::from(a)])
                .then(a.cmp(&b))
        });

        let mut selected = Vec::new();
        let mut has_sky = false;
        for (k, &c) in cands.iter().enumerate() {
            if selected.len() == SLOTS {
                break;
            }
            if k > 0 && vscore[usize::from(c)] <= 0 {
                continue;
            }
            if sky(c) {
                if has_sky {
                    continue;
                }
                has_sky = true;
            }
            selected.push(c);
        }
        selected.sort_unstable();

        let mut ents: Vec<Ent> = selected
            .iter()
            .map(|&c| {
                let count = match countable_idx(c) {
                    Some(ci) => 1 + argmax_i16(&out_logits[8 + 3 * ci..8 + 3 * ci + 3]),
                    None => 1,
                };
                Ent {
                    concept: c,
                    count,
                    rel: 0,
                    target: NO_TARGET,
                    near: false,
                }
            })
            .collect();
        while ents.iter().map(|e| usize::from(e.count)).sum::<usize>() > MAX_OBJ {
            let i = ents.iter().rposition(|e| e.count > 1).unwrap();
            ents[i].count -= 1;
        }

        let gal_item = ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept));
        let gallery = kit == ROOM && (gal_item || argmax_i16(&out_logits[3..5]) == 1);
        let has_moon = ents.iter().any(|e| e.concept == K_MOON);
        let has_sun = ents.iter().any(|e| e.concept == K_SUN);
        let time = if has_moon {
            2
        } else if has_sun {
            argmax_i16(&out_logits[5..7])
        } else {
            argmax_i16(&out_logits[5..8])
        };

        // Pairwise relation scoring
        let present: Vec<u8> = ents.iter().map(|e| e.concept).collect();
        let mut edges: Vec<(i16, usize, u8, u8)> = Vec::new();
        for (si, &sc) in present.iter().enumerate() {
            let mut best: Option<(i16, u8, u8)> = None;
            for &tc in &present {
                if sc == tc {
                    continue;
                }
                let lmask = rel_ok_mask(sc, tc);
                if lmask == 0 {
                    continue;
                }
                let (pbits, pdense) =
                    extract_pair_bits_and_dense(&ex.words, &word_pos, &present, sc, tc, lmask);
                let p_active = active_buckets(&pbits);
                let mut scores = [0i16; 5];
                for (cls, slot) in scores.iter_mut().enumerate() {
                    let mut acc = self.pair_b[cls];
                    let prow = &self.pair_w[cls * PAIR_BUCKETS..(cls + 1) * PAIR_BUCKETS];
                    for &b in &p_active {
                        acc = acc.wrapping_add(i16::from(prow[b]));
                    }
                    let drow = &self.pair_d[cls * PAIR_DENSE..(cls + 1) * PAIR_DENSE];
                    for (&w, &d) in drow.iter().zip(&pdense) {
                        if d != 0 {
                            let v = i16::from(w).wrapping_mul(i16::from(d));
                            acc = acc.wrapping_add(v);
                        }
                    }
                    *slot = acc;
                }
                for r in 1..=4u8 {
                    if (lmask >> r) & 1 == 0 {
                        continue;
                    }
                    let margin = scores[usize::from(r)].wrapping_sub(scores[0]);
                    if margin > 0
                        && best.is_none_or(|(bm, br, bt)| {
                            margin > bm || (margin == bm && (r, tc) < (br, bt))
                        })
                    {
                        best = Some((margin, r, tc));
                    }
                }
            }
            if let Some((m, r, t)) = best {
                edges.push((m, si, r, t));
            }
        }
        edges.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for &(_, si, r, tc) in &edges {
            let sc = ents[si].concept;
            let chained = ents.iter().any(|e| e.rel != 0 && e.target == sc)
                || ents.iter().any(|e| e.concept == tc && e.rel != 0);
            if !chained {
                ents[si].rel = r;
                ents[si].target = tc;
            }
        }
        if kit != ROOM {
            for i in 0..ents.len() {
                let c = ents[i].concept;
                if ents[i].rel == 0
                    && !sky(c)
                    && !ents.iter().any(|e| e.rel != 0 && e.target == c)
                {
                    let off = 44 + 2 * usize::from(c);
                    ents[i].near = argmax_i16(&out_logits[off..off + 2]) == 1;
                }
            }
        }

        let plan = TypedPlan {
            kit,
            gallery,
            time,
            ents,
        };
        let plan_bytes = plan.canonical_bytes();
        let comp_record = plan.composer_record();
        InferTrace {
            n_words: ex.words.len() as u16,
            n_feats: ex.n_feats,
            q0,
            q1,
            out_logits,
            plan,
            plan_bytes,
            comp_record,
        }
    }

    /// Pack Bank 1 binary payload (`$01:8000..`) matching `src/bench_planner.s`.
    pub fn pack_bank1(&self) -> Vec<u8> {
        let mut buf = vec![0u8; 0x4200];
        buf[0..12].copy_from_slice(DATA_MARKER);
        buf[12] = 0; // 256 buckets
        buf[13] = D_EMB as u8;
        buf[14] = H_HID as u8;
        buf[15] = SYNONYMS.len() as u8;

        // EMB at $0010 (6144 B)
        for (dst, &src) in buf[0x0010..0x1810].iter_mut().zip(&self.emb) {
            *dst = src as u8;
        }
        // VT at $1810 (5888 B)
        for (dst, &src) in buf[0x1810..0x2f10].iter_mut().zip(&self.vt) {
            *dst = src as u8;
        }
        // VBIAS at $2f10 (46 B)
        for (i, &v) in self.vbias.iter().enumerate() {
            buf[0x2f10 + 2 * i..0x2f10 + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        // W1_T3 at $2f40 (192 B)
        buf[0x2f40..0x3000].copy_from_slice(&self.w1_t3);
        // B1 at $3000 (48 B)
        for (i, &v) in self.b1.iter().enumerate() {
            buf[0x3000 + 2 * i..0x3000 + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        // WHEAD_T3 at $3030 (832 B)
        buf[0x3030..0x3370].copy_from_slice(&self.whead_t3);
        // BHEAD at $3370 (208 B)
        for (i, &v) in self.bhead.iter().enumerate() {
            buf[0x3370 + 2 * i..0x3370 + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        // PAIR_W at $3440 (640 B)
        for (dst, &src) in buf[0x3440..0x36c0].iter_mut().zip(&self.pair_w) {
            *dst = src as u8;
        }
        // PAIR_B at $36c0 (10 B)
        for (i, &v) in self.pair_b.iter().enumerate() {
            buf[0x36c0 + 2 * i..0x36c0 + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        // PAIR_D at $36d0 (40 B)
        for (dst, &src) in buf[0x36d0..0x36f8].iter_mut().zip(&self.pair_d) {
            *dst = src as u8;
        }
        // SYN_TBL at $3700 (N_SYN x 16 B)
        assert!(SYNONYMS.len() <= 128);
        for (i, &(word, cid)) in SYNONYMS.iter().enumerate() {
            assert!(word.len() < 15);
            let base = 0x3700 + i * 16;
            buf[base..base + word.len()].copy_from_slice(word.as_bytes());
            buf[base + 15] = cid;
        }
        // KIT_MASK at $3f00 (3 x u32 LE)
        for (k, subjs) in KIT_SUBJECTS.iter().enumerate() {
            let mask: u32 = subjs.iter().fold(0u32, |m, &c| m | (1u32 << c));
            buf[0x3f00 + 4 * k..0x3f00 + 4 * k + 4].copy_from_slice(&mask.to_le_bytes());
        }
        // COUNTABLE_IDX at $3f10 (23 B)
        for c in 0..NCON {
            buf[0x3f10 + c] = countable_idx(c as u8).map_or(0xff, |ci| ci as u8);
        }
        // REL_OK at $3f30 (23 * 23 = 529 B)
        for s in 0..NCON {
            for t in 0..NCON {
                buf[0x3f30 + s * NCON + t] = rel_ok_mask(s as u8, t as u8);
            }
        }
        // GAL_FLAG at $4150 (23 B)
        for c in 0..NCON {
            buf[0x4150 + c] = u8::from(GALLERY_ITEMS.contains(&(c as u8)));
        }
        // SKY_FLAG at $4170 (23 B)
        for c in 0..NCON {
            buf[0x4170 + c] = u8::from(sky(c as u8));
        }
        buf
    }

    /// Export canonical `t4s-pkg-v1` (family 2 `picture-planner`) manifest & validate via `model_pkg`.
    /// Host integer reference scored on the held-out panel, beside the keyword baseline.
    fn held_out_summary(&self) -> String {
        let held_out = held_out_compositional_panel();
        let mut native = 0usize;
        let mut keyword = 0usize;
        for case in &held_out {
            if self.infer(case.caption).plan == case.truth {
                native += 1;
            }
            if canonical_from_keyword(&comp_ref::parse(case.caption)) == case.truth {
                keyword += 1;
            }
        }
        format!(
            "host reference on {n} held-out compositional captions: native {native}/{n} exact plans, keyword baseline {keyword}/{n}",
            n = held_out.len()
        )
    }

    pub fn validate_t4s_pkg(&self, dir: &Path) -> Result<String, String> {
        self.write_t4s_pkg(dir, &training_rows())
    }

    /// Write and check the package. `rows` are the rows the weights were fitted to.
    fn write_t4s_pkg(&self, dir: &Path, rows: &[(String, TypedPlan)]) -> Result<String, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let mut tensors = Vec::new();
        let mut layers = Vec::new();

        let mut add_t = |name: &str,
                         format: TensorFormat,
                         shape: Vec<usize>,
                         bytes: &[u8]|
         -> Result<(), String> {
            let rel = format!("{name}.bin");
            std::fs::write(dir.join(&rel), bytes).map_err(|e| format!("write {rel}: {e}"))?;
            tensors.push(TensorSpec {
                name: name.to_string(),
                rel_path: rel,
                format,
                shape,
                bytes: bytes.len(),
                sha256: sha256_hex(bytes),
            });
            Ok(())
        };

        let emb_u8: Vec<u8> = self.emb.iter().map(|&v| v as u8).collect();
        add_t("emb", TensorFormat::I8, vec![BUCKETS, D_EMB], &emb_u8)?;
        layers.push(LayerSpec {
            index: 0,
            op: LayerOp::Embed,
            rows: BUCKETS,
            cols: D_EMB,
            format: TensorFormat::I8,
            shift: 1,
            accum_bound: 32 * 127,
            tensor_name: "emb".into(),
            scale_tensor: None,
        });

        let vt_u8: Vec<u8> = self.vt.iter().map(|&v| v as u8).collect();
        add_t("vt", TensorFormat::I8, vec![BUCKETS, NCON], &vt_u8)?;
        layers.push(LayerSpec {
            index: 1,
            op: LayerOp::TableLookup,
            rows: BUCKETS,
            cols: NCON,
            format: TensorFormat::I8,
            shift: 0,
            accum_bound: 256,
            tensor_name: "vt".into(),
            scale_tensor: None,
        });

        // T3 tensors store even pre-doubled indices 0..=52 matching canonical t3_gray directly.
        add_t("w1_t3", TensorFormat::T3Gray, vec![H_HID, D_EMB], &self.w1_t3)?;
        let s1: Vec<u8> = (0..H_HID).flat_map(|_| [1u8, 0, 3]).collect();
        add_t("s1", TensorFormat::RowScaleU16U8, vec![H_HID], &s1)?;
        layers.push(LayerSpec {
            index: 2,
            op: LayerOp::T3Proj,
            rows: H_HID,
            cols: D_EMB,
            format: TensorFormat::T3Gray,
            shift: 3,
            accum_bound: (D_EMB as u64) * 127,
            tensor_name: "w1_t3".into(),
            scale_tensor: Some("s1".into()),
        });

        add_t(
            "whead_t3",
            TensorFormat::T3Gray,
            vec![N_HEADS, H_HID],
            &self.whead_t3,
        )?;
        let sh: Vec<u8> = (0..N_HEADS).flat_map(|_| [1u8, 0, 0]).collect();
        add_t("shead", TensorFormat::RowScaleU16U8, vec![N_HEADS], &sh)?;
        layers.push(LayerSpec {
            index: 3,
            op: LayerOp::HeadT3,
            rows: N_HEADS,
            cols: H_HID,
            format: TensorFormat::T3Gray,
            shift: 0,
            accum_bound: (H_HID as u64) * 127,
            tensor_name: "whead_t3".into(),
            scale_tensor: Some("shead".into()),
        });

        let pw_u8: Vec<u8> = self.pair_w.iter().map(|&v| v as u8).collect();
        add_t(
            "pair_w",
            TensorFormat::I8,
            vec![5, PAIR_BUCKETS],
            &pw_u8,
        )?;
        layers.push(LayerSpec {
            index: 4,
            op: LayerOp::TableLookup,
            rows: 5,
            cols: PAIR_BUCKETS,
            format: TensorFormat::I8,
            shift: 0,
            accum_bound: (PAIR_BUCKETS as u64) * 127,
            tensor_name: "pair_w".into(),
            scale_tensor: None,
        });

        let manifest = PackageManifest {
            family: ModelFamily::PicturePlanner,
            name: "cart-fast-picture-planner-v1".into(),
            rounding: RoundingRule::FloorShift,
            act_frac_bits: 7,
            logit_frac_bits: 0,
            accum_bits: 16,
            symbol_set_name: "scene-composer-23".into(),
            symbol_set_size: NCON,
            symbol_set_sha256: sha256_hex(&concept_symbol_set_bytes()?),
            emit_mode: EmitMode::RomPack,
            recipe: "cart-t3-pairwise-v1".into(),
            seed: 73,
            trainer_rev: "dev".into(),
            backend: "cpu".into(),
            optimizer: "sgd".into(),
            schedule: "decay".into(),
            updates: 18,
            parent_sha256: None,
            corpus_source: "scene-composer-synthetic-dev".into(),
            corpus_rev: "v1".into(),
            corpus_license: "Apache-2.0".into(),
            corpus_role: CorpusRole::Synthetic,
            corpus_split_rule: "held-out-compositional-disjoint".into(),
            corpus_sha256: sha256_hex(&training_corpus_bytes(rows)),
            teacher_spec: "none".into(),
            judge_rubric: "none".into(),
            eval_dev_summary: self.held_out_summary(),
            eval_sealed_sha256: None,
            sealed: vec![SealedBinding {
                path: "test/sealed/painter-captions-v1.tsv".into(),
                sha256: "0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d".into(),
            }],
            corpus_docs: Vec::new(),
            layers,
            tensors,
        };
        let manifest_path = dir.join("manifest.t4s");
        std::fs::write(&manifest_path, manifest.render())
            .map_err(|e| format!("write manifest: {e}"))?;
        let verified = check_package(&manifest_path)?;
        Ok(verified.manifest_sha256)
    }
}

// ---------------------------------------------------------------- Held-out compositional panel (dev-only)

struct HeldOutCase {
    caption: &'static str,
    truth: TypedPlan,
}

fn held_out_compositional_panel() -> Vec<HeldOutCase> {
    let e = |concept: u8, count: u8, rel: u8, target: u8, near: bool| Ent {
        concept,
        count,
        rel,
        target,
        near,
    };
    let plan = |kit: u8, gallery: bool, time: u8, mut ents: Vec<Ent>| {
        ents.sort();
        let p = TypedPlan {
            kit,
            gallery,
            time,
            ents,
        };
        check_legal(&p).unwrap();
        p
    };
    vec![
        // Reversed clauses & synonyms the keyword planner drops or misbinds.
        HeldOutCase {
            caption: "A LOG WITH A TORTOISE ON IT AT MORNING",
            truth: plan(
                1,
                false,
                0,
                vec![
                    e(K_TURTLE, 1, R_ON, K_LOG, false),
                    e(K_LOG, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "THE MOON ABOVE TWO SAILBOATS",
            truth: plan(
                0,
                false,
                2,
                vec![
                    e(K_SAILBOAT, 2, R_UNDER, K_MOON, false),
                    e(K_MOON, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "TWO ROWBOATS BESIDE A CONIFER BY THE SEA AT TWILIGHT",
            truth: plan(
                0,
                false,
                1,
                vec![
                    e(K_BOAT, 2, R_BY, K_PINE, false),
                    e(K_PINE, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A VITRINE WITH A CHIME INSIDE",
            truth: plan(
                2,
                true,
                0,
                vec![
                    e(K_BELL, 1, R_IN, K_CASE, false),
                    e(K_CASE, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A WORKBENCH WITH A TEAPOT ON IT AT DUSK",
            truth: plan(
                2,
                false,
                1,
                vec![
                    e(K_KETTLE, 1, R_ON, K_TABLE, false),
                    e(K_TABLE, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A VIXEN SHELTERING BENEATH A WILLOW AT TWILIGHT",
            truth: plan(
                1,
                false,
                1,
                vec![
                    e(K_FOX, 1, R_UNDER, K_WILLOW, false),
                    e(K_WILLOW, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A HERON PERCHED ON DRIFTWOOD AT DAWN",
            truth: plan(
                1,
                false,
                0,
                vec![
                    e(K_BIRD, 1, R_ON, K_LOG, false),
                    e(K_LOG, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A VESSEL DOCKED NEAR THE WHARF AT MIDNIGHT",
            truth: plan(
                0,
                false,
                2,
                vec![
                    e(K_FERRY, 1, R_BY, K_PIER, false),
                    e(K_PIER, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A CASEMENT WITH A SCONCE INSIDE AT NIGHT",
            truth: plan(
                2,
                true,
                2,
                vec![
                    e(K_LANTERN, 1, R_IN, K_WINDOW, false),
                    e(K_WINDOW, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "THREE SKIFFS UNDER THE SUN ON THE COAST",
            truth: plan(
                0,
                false,
                0,
                vec![
                    e(K_BOAT, 3, R_UNDER, K_SUN, false),
                    e(K_SUN, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A BEACON NEXT TO TWO PINES AT SUNSET",
            truth: plan(
                0,
                false,
                1,
                vec![
                    e(K_LIGHTHOUSE, 1, R_BY, K_PINE, false),
                    e(K_PINE, 2, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A DESK WITH TWO KEYS UNDER IT IN THE GALLERY",
            truth: plan(
                2,
                true,
                0,
                vec![
                    e(K_KEY, 2, R_UNDER, K_TABLE, false),
                    e(K_TABLE, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A VIXEN BY THE LAKE AND TWO TURTLES ON A LOG AT DUSK",
            truth: plan(
                1,
                false,
                1,
                vec![
                    e(K_TURTLE, 2, R_ON, K_LOG, false),
                    e(K_LOG, 1, 0, NO_TARGET, false),
                    e(K_FOX, 1, 0, NO_TARGET, true),
                ],
            ),
        },
        HeldOutCase {
            caption: "A WILLOW WITH TWO BIRDS UNDER IT AT NOON",
            truth: plan(
                1,
                false,
                0,
                vec![
                    e(K_BIRD, 2, R_UNDER, K_WILLOW, false),
                    e(K_WILLOW, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A SCONCE IN A CABINET AND A DOORWAY AT EVENING",
            truth: plan(
                2,
                true,
                1,
                vec![
                    e(K_LANTERN, 1, R_IN, K_CASE, false),
                    e(K_CASE, 1, 0, NO_TARGET, false),
                    e(K_DOOR, 1, 0, NO_TARGET, false),
                ],
            ),
        },
        HeldOutCase {
            caption: "A SLOOP DRIFTING BELOW THE CRESCENT",
            truth: plan(
                0,
                false,
                2,
                vec![
                    e(K_SAILBOAT, 1, R_UNDER, K_MOON, false),
                    e(K_MOON, 1, 0, NO_TARGET, false),
                ],
            ),
        },
    ]
}

// ---------------------------------------------------------------- Pure-std deterministic trainer

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
    fn pick<'a, T>(&mut self, s: &'a [T]) -> &'a T {
        &s[self.below(s.len())]
    }
    fn chance(&mut self, num: usize, den: usize) -> bool {
        self.below(den) < num
    }
}

fn noun_for(c: u8, count: u8, rng: &mut Rng) -> &'static str {
    let opts: &[(&str, &str)] = match c {
        K_LIGHTHOUSE => &[("LIGHTHOUSE", "LIGHTHOUSE"), ("BEACON", "BEACON")],
        K_FERRY => &[("FERRY", "FERRY"), ("VESSEL", "VESSEL")],
        K_PIER => &[("PIER", "PIER"), ("DOCK", "DOCK"), ("WHARF", "WHARF")],
        K_BOAT => &[("BOAT", "BOATS"), ("ROWBOAT", "ROWBOATS"), ("SKIFF", "SKIFFS")],
        K_SAILBOAT => &[("SAILBOAT", "SAILBOATS"), ("YACHT", "YACHT"), ("SLOOP", "SLOOP")],
        K_PINE => &[("PINE", "PINES"), ("TREE", "TREES"), ("CONIFER", "CONIFERS")],
        K_MOON => &[("MOON", "MOON"), ("CRESCENT", "CRESCENT")],
        K_SUN => &[("SUN", "SUN")],
        K_TURTLE => &[("TURTLE", "TURTLES"), ("TORTOISE", "TORTOISES")],
        K_LOG => &[("LOG", "LOGS"), ("TIMBER", "TIMBER"), ("DRIFTWOOD", "DRIFTWOOD")],
        K_BIRD => &[("BIRD", "BIRDS"), ("HERON", "HERON"), ("KINGFISHER", "KINGFISHER")],
        K_WILLOW => &[("WILLOW", "WILLOWS")],
        K_KETTLE => &[("KETTLE", "KETTLE"), ("TEAPOT", "TEAPOT")],
        K_LAMP => &[("LAMP", "LAMPS")],
        K_TABLE => &[("TABLE", "TABLE"), ("DESK", "DESK"), ("WORKBENCH", "WORKBENCH")],
        K_BELL => &[("BELL", "BELLS"), ("CHIME", "CHIME")],
        K_LANTERN => &[("LANTERN", "LANTERNS"), ("SCONCE", "SCONCE")],
        K_KEY => &[("KEY", "KEYS")],
        K_CASE => &[("CASE", "CASE"), ("VITRINE", "VITRINE"), ("CABINET", "CABINET")],
        K_WINDOW => &[("WINDOW", "WINDOWS"), ("CASEMENT", "CASEMENT")],
        K_DOOR => &[("DOOR", "DOOR"), ("DOORWAY", "DOORWAY")],
        K_FOX => &[("FOX", "FOX"), ("VIXEN", "VIXEN")],
        _ => &[("BOARD", "BOARD")],
    };
    let (sg, pl) = *rng.pick(opts);
    if count > 1 { pl } else { sg }
}

fn np(c: u8, count: u8, rng: &mut Rng) -> String {
    let n = noun_for(c, count, rng);
    match count {
        1 => format!("{} {n}", rng.pick(&["A", "THE"])),
        2 => format!("TWO {n}"),
        _ => format!("THREE {n}"),
    }
}

fn generate_training_examples(held_out: &HashSet<&str>) -> Vec<(String, TypedPlan)> {
    let mut rng = Rng::new(0x73_5434_5321);
    let mut out = Vec::new();

    // Include the 8 canonical composer captions cleanly (none are in held_out).
    for &c in &comp_ref::CAPTIONS {
        let p = canonical_from_keyword(&comp_ref::parse(c));
        assert!(!held_out.contains(c));
        out.push((c.to_string(), p));
    }

    let time_phrases: [&[&str]; 3] = [
        &["AT MORNING", "IN THE MORNING", "AT DAWN", "AT NOON", "AT DAY"],
        &["AT DUSK", "AT EVENING", "AT SUNSET", "AT TWILIGHT"],
        &["AT NIGHT", "AT MIDNIGHT"],
    ];
    let kit_phrases: [&[&str]; 4] = [
        &["ON THE COAST", "BY THE SEA", "AT THE HARBOR"],
        &["BY THE POND", "BY THE LAKE", "IN THE MEADOW"],
        &["IN THE ROOM", "IN THE HOUSE"],
        &["IN THE MUSEUM", "IN THE GALLERY"],
    ];

    for _ in 0..900 {
        let kit = rng.below(3) as u8;
        let subjs = KIT_SUBJECTS[usize::from(kit)];
        let n = 1 + rng.below(3);
        let mut chosen = Vec::new();
        while chosen.len() < n {
            let c = *rng.pick(subjs);
            if chosen.contains(&c) || (sky(c) && chosen.iter().any(|&x| sky(x))) {
                continue;
            }
            chosen.push(c);
        }
        chosen.sort_unstable();
        let mut ents: Vec<Ent> = chosen
            .iter()
            .map(|&c| {
                let cnt = if countable_idx(c).is_some() && rng.chance(1, 3) {
                    (2 + rng.below(2)) as u8
                } else {
                    1
                };
                Ent {
                    concept: c,
                    count: cnt,
                    rel: 0,
                    target: NO_TARGET,
                    near: false,
                }
            })
            .collect();
        while ents.iter().map(|e| usize::from(e.count)).sum::<usize>() > MAX_OBJ {
            let i = ents.iter().rposition(|e| e.count > 1).unwrap();
            ents[i].count -= 1;
        }
        let has_gal = ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept));
        let gallery = kit == ROOM && (has_gal || rng.chance(1, 2));
        let has_moon = ents.iter().any(|e| e.concept == K_MOON);
        let has_sun = ents.iter().any(|e| e.concept == K_SUN);
        let time = if has_moon {
            2
        } else if has_sun {
            rng.below(2) as u8
        } else {
            rng.below(3) as u8
        };

        // Optionally attach one or two (shared-target) legal relation edges.
        if ents.len() >= 2 && rng.chance(3, 4) {
            let mut legal_pairs = Vec::new();
            for si in 0..ents.len() {
                for ti in 0..ents.len() {
                    if si == ti {
                        continue;
                    }
                    let m = rel_ok_mask(ents[si].concept, ents[ti].concept);
                    for r in 1..=4u8 {
                        if (m >> r) & 1 != 0 {
                            legal_pairs.push((si, r, ents[ti].concept));
                        }
                    }
                }
            }
            if !legal_pairs.is_empty() {
                let &(si, r, tc) = rng.pick(&legal_pairs);
                ents[si].rel = r;
                ents[si].target = tc;
                // With 3 entities, occasionally attach a second source to the same (r, tc)
                // so compound clauses like "X AND Y ON Z" are in the training distribution.
                if ents.len() == 3 && rng.chance(1, 3) {
                    for (s2, ent) in ents.iter_mut().enumerate() {
                        if s2 != si && ent.concept != tc && rel_ok(r, ent.concept, tc) {
                            ent.rel = r;
                            ent.target = tc;
                            break;
                        }
                    }
                }
            }
        }
        // Optionally mark one free outdoor non-sky entity near water.
        let mut near_ent = None;
        if kit != ROOM && rng.chance(1, 4) {
            for i in 0..ents.len() {
                let c = ents[i].concept;
                if ents[i].rel == 0
                    && !sky(c)
                    && !ents.iter().any(|e| e.rel != 0 && e.target == c)
                {
                    ents[i].near = true;
                    near_ent = Some(i);
                    break;
                }
            }
        }

        let plan = TypedPlan {
            kit,
            gallery,
            time,
            ents,
        };
        if check_legal(&plan).is_err() {
            continue;
        }

        // Render a clean forward or reversed paraphrase caption (grouping shared-target sources).
        let mut chunks = Vec::new();
        let mut used = vec![false; plan.ents.len()];
        for i in 0..plan.ents.len() {
            let e = plan.ents[i];
            if e.rel != 0 && !used[i] {
                let ti = plan
                    .ents
                    .iter()
                    .position(|x| x.concept == e.target)
                    .unwrap();
                let mut group = vec![i];
                for (j, ent) in plan.ents.iter().enumerate().skip(i + 1) {
                    if !used[j] && ent.rel == e.rel && ent.target == e.target {
                        group.push(j);
                    }
                }
                for &g in &group {
                    used[g] = true;
                }
                used[ti] = true;
                let s_txt = group
                    .iter()
                    .map(|&g| np(plan.ents[g].concept, plan.ents[g].count, &mut rng))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let t_txt = np(plan.ents[ti].concept, plan.ents[ti].count, &mut rng);
                let clause = if rng.chance(1, 3) {
                    // Reversed phrasing
                    match e.rel {
                        R_UNDER if sky(plan.ents[ti].concept) => {
                            format!("{t_txt} {} {s_txt}", rng.pick(&["ABOVE", "OVER"]))
                        }
                        R_ON => format!("{t_txt} WITH {s_txt} ON IT"),
                        R_IN => format!("{t_txt} WITH {s_txt} INSIDE"),
                        R_UNDER => format!("{t_txt} WITH {s_txt} UNDER IT"),
                        _ => format!("{t_txt} WITH {s_txt} BESIDE IT"),
                    }
                } else {
                    let prep = match e.rel {
                        R_ON => *rng.pick(&["ON", "RESTING ON", "PERCHED ON"]),
                        R_BY => *rng.pick(&["BY", "BESIDE", "NEXT TO", "NEAR", "DOCKED NEAR"]),
                        R_IN => *rng.pick(&["IN", "INSIDE"]),
                        _ => *rng.pick(&["UNDER", "BENEATH", "BELOW", "SHELTERING BENEATH", "DRIFTING BELOW"]),
                    };
                    format!("{s_txt} {prep} {t_txt}")
                };
                chunks.push(clause);
            }
        }
        if let Some(ni) = near_ent
            && !used[ni]
        {
            used[ni] = true;
            let s_txt = np(plan.ents[ni].concept, plan.ents[ni].count, &mut rng);
            let water = if kit == 0 {
                *rng.pick(&["BY THE SEA", "BY THE SHORE"])
            } else {
                *rng.pick(&["BY THE POND", "BY THE LAKE"])
            };
            chunks.push(format!("{s_txt} {water}"));
        }
        for (i, e) in plan.ents.iter().enumerate() {
            if !used[i] {
                chunks.push(np(e.concept, e.count, &mut rng));
            }
        }
        let mut text = chunks.join(" AND ");
        if near_ent.is_none() && (rng.chance(1, 2) || (kit == ROOM && gallery && !has_gal)) {
            let idx = usize::from(kit) + usize::from(gallery);
            text.push(' ');
            text.push_str(rng.pick(kit_phrases[idx]));
        }
        let default_time = if has_moon {
            2
        } else if kit == ROOM && !gallery {
            1
        } else {
            0
        };
        if !has_moon && (time != default_time || rng.chance(1, 2)) {
            text.push(' ');
            text.push_str(rng.pick(time_phrases[usize::from(time)]));
        }
        if text.len() <= 64 && !held_out.contains(text.as_str()) {
            out.push((text, plan));
        }
    }
    out
}

fn ternary_quant_row(row: &[f32]) -> (Vec<i8>, f32) {
    let mean = row.iter().map(|v| v.abs()).sum::<f32>() / row.len() as f32;
    let th = 0.65 * mean;
    let mut trits = Vec::with_capacity(row.len());
    let mut sum = 0.0f32;
    let mut cnt = 0usize;
    for &w in row {
        if w > th {
            trits.push(1);
            sum += w;
            cnt += 1;
        } else if w < -th {
            trits.push(-1);
            sum += -w;
            cnt += 1;
        } else {
            trits.push(0);
        }
    }
    let alpha = if cnt > 0 { sum / cnt as f32 } else { 1.0 };
    (trits, alpha.max(1e-6))
}

fn softmax_step(logits: &[f32], target: usize, grad: &mut [f32]) {
    let max_l = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exps: Vec<f32> = logits.iter().map(|&v| (v - max_l).exp()).collect();
    let denom: f32 = exps.iter().sum();
    for (j, &e) in exps.iter().enumerate() {
        grad[j] += e / denom - if j == target { 1.0 } else { 0.0 };
    }
}

fn train_cart_planner() -> (CartPlanner, Vec<HeldOutCase>) {
    let held_out = held_out_compositional_panel();
    let train_data = training_rows();
    let extracted: Vec<ExtractedCaption> = train_data
        .iter()
        .map(|(t, _)| extract_caption_features(t))
        .collect();
    let active_list: Vec<Vec<usize>> = extracted
        .iter()
        .map(|e| active_buckets(&e.feat_bits))
        .collect();

    // 1) Train concept presence votes VT[256][23] + VBIAS[23] via max-pool logistic SGD
    // with negative suppression on every active false-positive bucket.
    let mut vt_f = vec![0.0f32; BUCKETS * NCON];
    let mut vb_f = [-2.0f32; NCON];
    let mut rng = Rng::new(0x73_0001);
    let mut order: Vec<usize> = (0..train_data.len()).collect();
    for ep in 0..24 {
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        let lr = 0.22 / (1.0 + 0.14 * ep as f32);
        for &idx in &order {
            let act = &active_list[idx];
            if act.is_empty() {
                continue;
            }
            let plan = &train_data[idx].1;
            for &c in KIT_SUBJECTS[usize::from(plan.kit)] {
                let ci = usize::from(c);
                let present = plan.has(c);
                if present {
                    let mut best_b = act[0];
                    let mut best_v = vt_f[best_b * NCON + ci];
                    for &b in &act[1..] {
                        let v = vt_f[b * NCON + ci];
                        if v > best_v {
                            best_v = v;
                            best_b = b;
                        }
                    }
                    let score = vb_f[ci] + best_v;
                    let prob = 1.0 / (1.0 + (-score).exp());
                    let g = prob - 1.0;
                    vb_f[ci] -= lr * 0.1 * g;
                    let mut reinforced = false;
                    for (wi, &cls) in extracted[idx].classes.iter().enumerate() {
                        if cls == Some(c) {
                            let cb = usize::from(extracted[idx].cbucks[wi]);
                            let ub = usize::from(extracted[idx].ubucks[wi]);
                            vt_f[cb * NCON + ci] -= lr * g;
                            vt_f[ub * NCON + ci] -= lr * 0.5 * g;
                            reinforced = true;
                        }
                    }
                    if !reinforced {
                        vt_f[best_b * NCON + ci] -= lr * g;
                    }
                } else {
                    for &b in act {
                        let score = vb_f[ci] + vt_f[b * NCON + ci];
                        if score > -2.5 {
                            let prob = 1.0 / (1.0 + (-score).exp());
                            vt_f[b * NCON + ci] -= lr * prob;
                            vb_f[ci] -= lr * 0.02 * prob;
                        }
                    }
                }
            }
        }
        for v in &mut vt_f {
            *v *= 0.995;
        }
    }
    let vt_max = vt_f.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let vt_scale = vt_max / 110.0;
    let vt: Vec<i8> = vt_f
        .iter()
        .map(|&v| (v / vt_scale).round().clamp(-127.0, 127.0) as i8)
        .collect();
    let mut vbias = [0i16; NCON];
    for (dst, &src) in vbias.iter_mut().zip(&vb_f) {
        *dst = (src / vt_scale).round().clamp(-1000.0, 1000.0) as i16;
    }

    // 2) Train EMB[256][24] + W1[24][24] + B1[24] + WHEAD[104][24] + BHEAD[104] with STE ternary QAT.
    let mut emb_f = vec![0.0f32; BUCKETS * D_EMB];
    let mut w1_f = vec![0.0f32; H_HID * D_EMB];
    let mut b1_f = [0.0f32; H_HID];
    let mut wh_f = vec![0.0f32; N_HEADS * H_HID];
    let mut bh_f = [0.0f32; N_HEADS];
    for v in &mut emb_f {
        *v = (rng.below(201) as f32 - 100.0) * 0.002;
    }
    for v in &mut w1_f {
        *v = (rng.below(201) as f32 - 100.0) * 0.004;
    }
    for v in &mut wh_f {
        *v = (rng.below(201) as f32 - 100.0) * 0.004;
    }

    for ep in 0..18 {
        for i in (1..order.len()).rev() {
            order.swap(i, rng.below(i + 1));
        }
        let qat = ep >= 10;
        let lr = if qat {
            0.015 / (1.0 + 0.15 * (ep - 10) as f32)
        } else {
            0.03 / (1.0 + 0.12 * ep as f32)
        };
        let mut w1_eff = w1_f.clone();
        let mut wh_eff = wh_f.clone();
        if qat {
            for (r, row) in w1_f.as_chunks::<D_EMB>().0.iter().enumerate() {
                let (t, a) = ternary_quant_row(row);
                for c in 0..D_EMB {
                    w1_eff[r * D_EMB + c] = f32::from(t[c]) * a;
                }
            }
            for (r, row) in wh_f.as_chunks::<H_HID>().0.iter().enumerate() {
                let (t, a) = ternary_quant_row(row);
                for c in 0..H_HID {
                    wh_eff[r * H_HID + c] = f32::from(t[c]) * a;
                }
            }
        }
        for &idx in &order {
            let act = &active_list[idx];
            let plan = &train_data[idx].1;
            let mut x0 = [0.0f32; D_EMB];
            for &b in act {
                for d in 0..D_EMB {
                    x0[d] += emb_f[b * D_EMB + d];
                }
            }
            for v in &mut x0 {
                *v = (*v * 0.5).clamp(-3.0, 3.0);
            }
            let mut h1 = [0.0f32; H_HID];
            for r in 0..H_HID {
                let mut s = b1_f[r];
                for d in 0..D_EMB {
                    s += w1_eff[r * D_EMB + d] * x0[d];
                }
                h1[r] = s.max(0.0);
            }
            let mut logits = [0.0f32; N_HEADS];
            for r in 0..N_HEADS {
                let mut s = bh_f[r];
                for c in 0..H_HID {
                    s += wh_eff[r * H_HID + c] * h1[c];
                }
                logits[r] = s;
            }
            let mut dl = [0.0f32; N_HEADS];
            softmax_step(&logits[0..3], usize::from(plan.kit), &mut dl[0..3]);
            if plan.kit == ROOM
                && !plan.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept))
            {
                softmax_step(&logits[3..5], usize::from(plan.gallery), &mut dl[3..5]);
            }
            if !plan.has(K_MOON) {
                let tlen = if plan.has(K_SUN) { 2 } else { 3 };
                softmax_step(
                    &logits[5..5 + tlen],
                    usize::from(plan.time),
                    &mut dl[5..5 + tlen],
                );
            }
            for e in &plan.ents {
                if let Some(ci) = countable_idx(e.concept) {
                    let off = 8 + 3 * ci;
                    softmax_step(
                        &logits[off..off + 3],
                        usize::from(e.count - 1),
                        &mut dl[off..off + 3],
                    );
                }
                if plan.kit != ROOM
                    && e.rel == 0
                    && !sky(e.concept)
                    && !plan.is_target(e.concept)
                {
                    let off = 44 + 2 * usize::from(e.concept);
                    softmax_step(
                        &logits[off..off + 2],
                        usize::from(e.near),
                        &mut dl[off..off + 2],
                    );
                }
            }
            let mut dh1 = [0.0f32; H_HID];
            for r in 0..N_HEADS {
                let g = dl[r];
                if g == 0.0 {
                    continue;
                }
                bh_f[r] -= lr * g;
                for c in 0..H_HID {
                    dh1[c] += wh_eff[r * H_HID + c] * g;
                    wh_f[r * H_HID + c] -= lr * g * h1[c];
                }
            }
            let mut dx0 = [0.0f32; D_EMB];
            for r in 0..H_HID {
                if h1[r] <= 0.0 {
                    continue;
                }
                let g = dh1[r];
                b1_f[r] -= lr * g;
                for d in 0..D_EMB {
                    dx0[d] += w1_eff[r * D_EMB + d] * g;
                    w1_f[r * D_EMB + d] -= lr * g * x0[d];
                }
            }
            for &b in act {
                for d in 0..D_EMB {
                    emb_f[b * D_EMB + d] -= lr * 0.5 * dx0[d];
                }
            }
        }
    }

    // Quantize EMB, W1_T3, B1, WHEAD_T3, BHEAD to exact cartridge integers.
    let emb_max = emb_f.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let emb_scale = emb_max / 60.0; // keeps active sum >> 1 safely inside [-127, 127]
    let emb: Vec<i8> = emb_f
        .iter()
        .map(|&v| (v / emb_scale).round().clamp(-127.0, 127.0) as i8)
        .collect();

    let mut w1_trits = Vec::with_capacity(H_HID * D_EMB);
    let mut b1 = [0i16; H_HID];
    let mut h1_scales = [1.0f32; H_HID];
    for (r, row) in w1_f.as_chunks::<D_EMB>().0.iter().enumerate() {
        let (trits, alpha) = ternary_quant_row(row);
        w1_trits.extend_from_slice(&trits);
        // x0_int = (sum(emb_int) >> 1) ≈ x0_float / emb_scale; so acc_int ≈ acc_float / (alpha * emb_scale)
        b1[r] = (b1_f[r] / (alpha * emb_scale))
            .round()
            .clamp(-12000.0, 12000.0) as i16;
        h1_scales[r] = alpha * emb_scale * 8.0; // because run_hidden_t3 applies >> 3
    }
    let w1_t3 = pack_t3_doubled(&w1_trits);
    let h1_mean_scale = h1_scales.iter().sum::<f32>() / H_HID as f32;

    let mut wh_trits = Vec::with_capacity(N_HEADS * H_HID);
    let mut bhead = [0i16; N_HEADS];
    for (r, row) in wh_f.as_chunks::<H_HID>().0.iter().enumerate() {
        let (trits, alpha) = ternary_quant_row(row);
        wh_trits.extend_from_slice(&trits);
        bhead[r] = (bh_f[r] / (alpha * h1_mean_scale))
            .round()
            .clamp(-12000.0, 12000.0) as i16;
    }
    let whead_t3 = pack_t3_doubled(&wh_trits);

    // 3) Train pairwise source-target relation scorer strictly on train_data using quantized VT localization!
    let mut tmp_planner = CartPlanner {
        emb,
        vt,
        vbias,
        w1_t3,
        b1,
        whead_t3,
        bhead,
        pair_w: vec![0; 5 * PAIR_BUCKETS],
        pair_b: [0; 5],
        pair_d: vec![0; 5 * PAIR_DENSE],
    };

    let mut pair_samples: Vec<(Vec<usize>, [i8; PAIR_DENSE], u8, u8)> = Vec::new();
    for (ex, (_, plan)) in extracted.iter().zip(&train_data) {
        if plan.ents.len() < 2 {
            continue;
        }
        let present: Vec<u8> = plan.ents.iter().map(|e| e.concept).collect();
        let wpos = tmp_planner.localize(ex);
        for e in &plan.ents {
            for &tc in &present {
                if e.concept == tc {
                    continue;
                }
                let lmask = rel_ok_mask(e.concept, tc);
                if lmask == 0 {
                    continue;
                }
                let (pbits, pdense) =
                    extract_pair_bits_and_dense(&ex.words, &wpos, &present, e.concept, tc, lmask);
                let target = if e.rel != 0 && e.target == tc { e.rel } else { 0 };
                pair_samples.push((active_buckets(&pbits), pdense, lmask | 1, target));
            }
        }
    }

    let mut pw_f = vec![0.0f32; 5 * PAIR_BUCKETS];
    let mut pd_f = vec![0.0f32; 5 * PAIR_DENSE];
    let mut pb_f = [0.0f32; 5];
    let mut p_ord: Vec<usize> = (0..pair_samples.len()).collect();
    for ep in 0..10 {
        for i in (1..p_ord.len()).rev() {
            p_ord.swap(i, rng.below(i + 1));
        }
        let lr = 0.12 / (1.0 + 0.25 * ep as f32);
        for &idx in &p_ord {
            let (ref act, ref pdense, legal_mask, target) = pair_samples[idx];
            let mut scores = [f32::NEG_INFINITY; 5];
            let mut max_s = f32::NEG_INFINITY;
            for c in 0..5 {
                if (legal_mask >> c) & 1 == 0 {
                    continue;
                }
                let mut s = pb_f[c];
                for &b in act {
                    s += pw_f[c * PAIR_BUCKETS + b];
                }
                for d in 0..PAIR_DENSE {
                    s += pd_f[c * PAIR_DENSE + d] * f32::from(pdense[d]);
                }
                scores[c] = s;
                if s > max_s {
                    max_s = s;
                }
            }
            let mut denom = 0.0f32;
            let mut probs = [0.0f32; 5];
            for c in 0..5 {
                if (legal_mask >> c) & 1 != 0 {
                    probs[c] = (scores[c] - max_s).exp();
                    denom += probs[c];
                }
            }
            for c in 0..5 {
                if (legal_mask >> c) & 1 == 0 {
                    continue;
                }
                let g = probs[c] / denom - if c == usize::from(target) { 1.0 } else { 0.0 };
                pb_f[c] -= lr * g;
                for &b in act {
                    let w = &mut pw_f[c * PAIR_BUCKETS + b];
                    *w -= lr * (g + 1e-4 * *w);
                }
                for d in 0..PAIR_DENSE {
                    let w = &mut pd_f[c * PAIR_DENSE + d];
                    *w -= lr * (g * f32::from(pdense[d]) + 1e-4 * *w);
                }
            }
        }
    }

    // Shared global scale across all 5 pair classes so integer margins `score[r] - score[0]` compare directly!
    let p_max = pw_f
        .iter()
        .chain(&pd_f)
        .fold(1e-6f32, |m, v| m.max(v.abs()));
    let p_scale = p_max / 110.0;
    tmp_planner.pair_w = pw_f
        .iter()
        .map(|&v| (v / p_scale).round().clamp(-127.0, 127.0) as i8)
        .collect();
    tmp_planner.pair_d = pd_f
        .iter()
        .map(|&v| (v / p_scale).round().clamp(-127.0, 127.0) as i8)
        .collect();
    for (dst, &src) in tmp_planner.pair_b.iter_mut().zip(&pb_f) {
        *dst = (src / p_scale).round().clamp(-8000.0, 8000.0) as i16;
    }

    (tmp_planner, held_out)
}

// ---------------------------------------------------------------- ROM assembly + dual-core verification

fn build_base_rom(repo: &Path, planner: &CartPlanner) -> Result<(Vec<u8>, usize), String> {
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_planner.s",
        &[],
        DATA_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let data_at = rom
        .windows(DATA_MARKER.len())
        .position(|w| w == DATA_MARKER)
        .ok_or("missing T4SPLANNER1 patch slot")?;
    let bank1 = planner.pack_bank1();
    rom[data_at..data_at + bank1.len()].copy_from_slice(&bank1);
    let cap_at = rom
        .windows(CAP_MARKER.len())
        .position(|w| w == CAP_MARKER)
        .ok_or("missing T4SPLAN-CAP patch slot")?;
    Ok((rom, cap_at))
}

fn patch_caption(base: &[u8], cap_at: usize, caption: &str, flags: u8) -> Result<Vec<u8>, String> {
    let mut rom = base.to_vec();
    let bytes = caption.as_bytes();
    if bytes.len() > 64 {
        return Err("caption exceeds 64 bytes".into());
    }
    rom[cap_at + 12] = flags;
    rom[cap_at + 13] = bytes.len() as u8;
    rom[cap_at + 14..cap_at + 78].fill(0);
    rom[cap_at + 14..cap_at + 14 + bytes.len()].copy_from_slice(bytes);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

fn verify_caption_on_core(
    core: &Path,
    base_rom: &[u8],
    cap_at: usize,
    planner: &CartPlanner,
    caption: &str,
    live_nmi: bool,
) -> Result<(InferTrace, u16), String> {
    let flags = u8::from(live_nmi);
    let rom = patch_caption(base_rom, cap_at, caption, flags)?;
    let run = emu::drive(core, &rom, Some((W_STATUS_DONE, 1)), 120, false, None)?;
    let wram = run.wram_prefix(0x0800)?;
    let canary = u16::from_le_bytes([wram[W_CANARY], wram[W_CANARY + 1]]);
    if canary != 0xac35 {
        return Err(format!("stack canary clobbered: ${canary:04x}"));
    }
    if wram[W_STATUS_DONE] != 1 || wram[W_STATUS_STAGE] != 5 {
        return Err(format!(
            "{caption:?}: expected done=1 stage=5, got done={} stage={}",
            wram[W_STATUS_DONE], wram[W_STATUS_STAGE]
        ));
    }
    let trace = planner.infer(caption);
    let got_nwords = u16::from_le_bytes([wram[W_NWORDS], wram[W_NWORDS + 1]]);
    let got_nfeats = u16::from_le_bytes([wram[W_NFEATS], wram[W_NFEATS + 1]]);
    if got_nwords != trace.n_words || got_nfeats != trace.n_feats {
        return Err(format!(
            "{caption:?}: words/feats mismatch cart=({got_nwords},{got_nfeats}) ref=({},{})",
            trace.n_words, trace.n_feats
        ));
    }
    let q0_ref: Vec<u8> = trace.q0.iter().map(|&v| v as u8).collect();
    if &wram[W_Q0..W_Q0 + D_EMB] != q0_ref.as_slice() {
        return Err(format!("{caption:?}: Q0 mismatch"));
    }
    if &wram[W_Q1..W_Q1 + H_HID] != trace.q1.as_slice() {
        return Err(format!("{caption:?}: Q1 mismatch"));
    }
    let logits_ref: Vec<u8> = trace
        .out_logits
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    if &wram[W_OUT_LOGITS..W_OUT_LOGITS + 2 * N_HEADS] != logits_ref.as_slice() {
        return Err(format!("{caption:?}: OUT_LOGITS mismatch"));
    }
    if &wram[W_PLAN_OUT..W_PLAN_OUT + trace.plan_bytes.len()] != trace.plan_bytes.as_slice() {
        return Err(format!(
            "{caption:?}: canonical typed PLAN_OUT mismatch\n  cart={:?}\n  ref ={:?}\n  wpos={:?}\n  edges_src={:?} rel={:?} tgt={:?}",
            &wram[W_PLAN_OUT..W_PLAN_OUT + trace.plan_bytes.len()],
            trace.plan_bytes,
            &wram[0x0300..0x0317],
            &wram[0x03b4..0x03ba],
            &wram[0x03ba..0x03c0],
            &wram[0x03c0..0x03c6],
        ));
    }
    if &wram[W_COMP_REC_OUT..W_COMP_REC_OUT + 108] != trace.comp_record.as_slice() {
        return Err(format!("{caption:?}: 108-byte COMP_REC_OUT mismatch"));
    }
    let frames = u16::from_le_bytes([wram[W_FRAMES], wram[W_FRAMES + 1]]);
    Ok((trace, frames))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("planner-check requires --core <libretro.so>")?;
    let (planner, held_out) = train_cart_planner();
    let scratch = Scratch::new("planner-pkg")?;
    let pkg_sha = planner.validate_t4s_pkg(&scratch.path().join("pkg"))?;
    let (base_rom, cap_at) = build_base_rom(repo, &planner)?;
    let kits: Vec<kit::CartKit> = (0..3).map(kit::build).collect::<Result<_, _>>()?;

    // 1) All 8 built-in Scene Composer captions: T0 byte-exact + 8/8 exact composer records.
    let mut builtin_exact = 0usize;
    for &caption in &comp_ref::CAPTIONS {
        let (trace, _) =
            verify_caption_on_core(&core, &base_rom, cap_at, &planner, caption, false)?;
        check_legal(&trace.plan)?;
        let want = composer_record_from_plan(&comp_ref::parse(caption));
        if trace.comp_record == want {
            builtin_exact += 1;
        }
    }
    if builtin_exact != comp_ref::CAPTIONS.len() {
        return Err(format!(
            "native planner reproduced only {builtin_exact}/{} built-in Scene Composer records",
            comp_ref::CAPTIONS.len()
        ));
    }

    // 2) 16 held-out compositional paraphrases: T0 byte-exact + Scene Composer run + keyword control.
    let mut kw_exact = 0usize;
    let mut nat_exact = 0usize;
    let mut kw_subj_tp = 0usize;
    let mut nat_subj_tp = 0usize;
    let mut total_subj = 0usize;
    let mut kw_rel_exact = 0usize;
    let mut nat_rel_exact = 0usize;
    let mut max_live_frames = 0u16;

    for (i, case) in held_out.iter().enumerate() {
        let (trace, frames) =
            verify_caption_on_core(&core, &base_rom, cap_at, &planner, case.caption, true)?;
        max_live_frames = max_live_frames.max(frames);
        check_legal(&trace.plan)?;

        // Compose every native plan through the real Scene Composer reference!
        let comp_plan = trace.plan.to_composer_plan();
        let mut comp = comp_ref::Composer::from_plan(&kits[comp_plan.kit], comp_plan, 0x5a22 + i as u16);
        let _score = comp.run();

        let kw = canonical_from_keyword(&comp_ref::parse(case.caption));
        if kw == case.truth {
            kw_exact += 1;
        }
        if trace.plan == case.truth {
            nat_exact += 1;
        }
        let edges_of = |p: &TypedPlan| -> Vec<(u8, u8, u8)> {
            p.ents
                .iter()
                .filter(|e| e.rel != 0)
                .map(|e| (e.concept, e.rel, e.target))
                .collect()
        };
        if edges_of(&kw) == edges_of(&case.truth) {
            kw_rel_exact += 1;
        }
        if edges_of(&trace.plan) == edges_of(&case.truth) {
            nat_rel_exact += 1;
        }
        for e in &case.truth.ents {
            total_subj += 1;
            if kw.has(e.concept) {
                kw_subj_tp += 1;
            }
            if trace.plan.has(e.concept) {
                nat_subj_tp += 1;
            }
        }
    }
    if nat_exact <= kw_exact || nat_exact < 12 {
        return Err(format!(
            "native planner ({nat_exact}/{}) failed to beat keyword ({kw_exact}/{}) cleanly",
            held_out.len(),
            held_out.len()
        ));
    }
    if max_live_frames > 60 {
        return Err(format!(
            "native planner exceeded 1.0 s budget: {max_live_frames} frames"
        ));
    }

    // 3) Live B-button cancellation check (clean abort after Stage 2, zero partial plan bytes).
    let cancel_rom = patch_caption(&base_rom, cap_at, held_out[0].caption, 0x03)?;
    let cancel_run = emu::drive(&core, &cancel_rom, Some((W_STATUS_DONE, 3)), 60, false, None)?;
    let cw = cancel_run.wram_prefix(0x0600)?;
    let canary = u16::from_le_bytes([cw[W_CANARY], cw[W_CANARY + 1]]);
    if canary != 0xac35
        || cw[W_STATUS_DONE] != 3
        || cw[W_STATUS_STAGE] != 2
        || cw[W_CANCEL_SEEN] != 1
        || cw[W_PLAN_OUT..W_PLAN_OUT + 34].iter().any(|&b| b != 0)
    {
        return Err(format!(
            "cancel check failed: done={} stage={} cancel={} canary=${canary:04x}",
            cw[W_STATUS_DONE], cw[W_STATUS_STAGE], cw[W_CANCEL_SEEN]
        ));
    }

    let sec = f64::from(max_live_frames) / 60.0988;
    Ok(format!(
        "planner-check PASS (T0 exact, 256 KiB LoROM, pkg={}): builtins 8/8, held-out compositional {nat_exact}/{} exact (keyword {kw_exact}/{}), relations {nat_rel_exact}/{} (keyword {kw_rel_exact}/{}), subject recall {nat_subj_tp}/{total_subj} (keyword {kw_subj_tp}/{total_subj}), max live latency {max_live_frames} frames ({sec:.3} s <= 1.0 s), B-cancel clean at stage 2",
        &pkg_sha[..12],
        held_out.len(),
        held_out.len(),
        held_out.len(),
        held_out.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cart_planner_trains_validates_pkg_and_beats_keyword_on_held_out() {
        let (planner, held_out) = train_cart_planner();
        let scratch = Scratch::new("planner-unit").unwrap();
        let sha = planner
            .validate_t4s_pkg(&scratch.path().join("pkg"))
            .unwrap();
        assert_eq!(sha.len(), 64);

        println!("planner digests: pkg {sha} summary {}", planner.held_out_summary());
        // The digests cover the concept names and the fitted rows, not label strings.
        let symbols = sha256_hex(&concept_symbol_set_bytes().unwrap());
        assert_ne!(symbols, sha256_hex(b"scene-composer-23-v1"));
        let text = String::from_utf8(concept_symbol_set_bytes().unwrap()).unwrap();
        assert_eq!(text.lines().count(), NCON);
        assert!(text.starts_with("concept\t0\tLIGHTHOUSE\n"));
        assert!(text.ends_with("concept\t22\tBOARD\n"));
        let mut renamed = SYNONYMS.to_vec();
        renamed[0].0 = "PHAROS";
        assert_ne!(sha256_hex(&symbol_set_bytes_of(&renamed).unwrap()), symbols);
        assert!(symbol_set_bytes_of(&SYNONYMS[1..]).is_ok());
        assert!(symbol_set_bytes_of(&SYNONYMS[..SYNONYMS.len() - 1]).is_err());

        let rows = training_rows();
        let corpus = sha256_hex(&training_corpus_bytes(&rows));
        assert_ne!(corpus, sha256_hex(b"scene-composer-dev-train-v1"));
        assert_eq!(corpus, sha256_hex(&training_corpus_bytes(&training_rows())));
        for case in &held_out {
            assert!(rows.iter().all(|(c, _)| c != case.caption), "{} leaked", case.caption);
        }
        // One changed caption, one changed plan byte or a reordering moves the corpus
        // digest, and the package manifest digest follows it.
        let mut word = rows.clone();
        word[0].0.push('S');
        let mut plan = rows.clone();
        plan[0].1.time ^= 1;
        let mut order = rows.clone();
        order.swap(0, 1);
        for (i, changed) in [&word, &plan, &order].into_iter().enumerate() {
            assert_ne!(sha256_hex(&training_corpus_bytes(changed)), corpus);
            let other = planner
                .write_t4s_pkg(&scratch.path().join(format!("pkg-changed-{i}")), changed)
                .unwrap();
            assert_ne!(other, sha);
        }
        let bank1 = planner.pack_bank1();
        assert!(bank1.starts_with(DATA_MARKER));
        for &c in &comp_ref::CAPTIONS {
            let tr = planner.infer(c);
            check_legal(&tr.plan).unwrap();
            assert_eq!(tr.comp_record, composer_record_from_plan(&comp_ref::parse(c)), "{c}");
        }
        let mut kw_ok = 0usize;
        let mut nat_ok = 0usize;
        for case in &held_out {
            let tr = planner.infer(case.caption);
            check_legal(&tr.plan).unwrap();
            if tr.plan == case.truth {
                nat_ok += 1;
            }
            if canonical_from_keyword(&comp_ref::parse(case.caption)) == case.truth {
                kw_ok += 1;
            }
        }
        assert!(
            nat_ok >= 12 && nat_ok > kw_ok,
            "native {nat_ok}/{} vs keyword {kw_ok}/{}",
            held_out.len(),
            held_out.len()
        );
        // The manifest summary is the same measurement, not a literal.
        let n = held_out.len();
        assert_eq!(
            planner.held_out_summary(),
            format!(
                "host reference on {n} held-out compositional captions: native {nat_ok}/{n} exact plans, keyword baseline {kw_ok}/{n}"
            )
        );
    }
}
