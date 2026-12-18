//! Picture planner (#73): a caption becomes a complete scene plan in one
//! pass, for the Scene Composer's kits.
//!
//! Host experiment only. The plan space is exactly the one the composer
//! reads (tools/tokens4snes-cli/src/composer_ref.rs, `Plan`): kit, gallery
//! flag, time of day, items with counts, item relations (on, by, in,
//! under) and the near-water side relation. A deterministic generator
//! samples legal plans and renders captions from authored templates. A
//! hashed word and bigram bag feeds a small MLP with factorized heads,
//! under legality masks, so every decoded plan is legal by construction.
//! The keyword planner `parse` is copied below as the baseline.
//!
//! The sealed owner set (test/painter/held-out-prompts.txt) is never read.
mod net;
mod pair_rel;
mod relations;
mod wordnet;

use net::{Extras, Feat, Head, IntNet, Net, Quant, Sample, TrainCfg, NO_GROUP};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

// ------------------------------------------------------------ the kit

/// Concepts in the composer's `art::K_*` order.
pub(crate) const NAMES: [&str; 23] = [
    "LIGHTHOUSE", "FERRY", "PIER", "BOAT", "SAILBOAT", "PINE", "MOON", "SUN", "TURTLE", "LOG", "BIRD", "WILLOW",
    "KETTLE", "LAMP", "TABLE", "BELL", "LANTERN", "KEY", "CASE", "WINDOW", "DOOR", "FOX", "BOARD",
];
pub(crate) const K_LIGHTHOUSE: u8 = 0;
pub(crate) const K_FERRY: u8 = 1;
pub(crate) const K_PIER: u8 = 2;
pub(crate) const K_BOAT: u8 = 3;
pub(crate) const K_SAILBOAT: u8 = 4;
pub(crate) const K_PINE: u8 = 5;
pub(crate) const K_MOON: u8 = 6;
pub(crate) const K_SUN: u8 = 7;
pub(crate) const K_TURTLE: u8 = 8;
pub(crate) const K_LOG: u8 = 9;
pub(crate) const K_BIRD: u8 = 10;
pub(crate) const K_WILLOW: u8 = 11;
pub(crate) const K_KETTLE: u8 = 12;
pub(crate) const K_LAMP: u8 = 13;
pub(crate) const K_TABLE: u8 = 14;
pub(crate) const K_BELL: u8 = 15;
pub(crate) const K_LANTERN: u8 = 16;
pub(crate) const K_KEY: u8 = 17;
pub(crate) const K_CASE: u8 = 18;
pub(crate) const K_WINDOW: u8 = 19;
pub(crate) const K_DOOR: u8 = 20;
pub(crate) const K_FOX: u8 = 21;
pub(crate) const K_BOARD: u8 = 22;
const NCON: usize = 23;

/// Kits: 0 coast, 1 pond, 2 room (composer_kit.rs).
pub(crate) const ROOM: u8 = 2;
const KIT_NAMES: [&str; 3] = ["coast", "pond", "room"];

// Relations, as composer_ref numbers them.
pub(crate) const R_ON: u8 = 1;
pub(crate) const R_BY: u8 = 2;
pub(crate) const R_IN: u8 = 3;
pub(crate) const R_UNDER: u8 = 4;
pub(crate) const R_NEARWATER: u8 = 5;

/// Subjects each kit actually holds (composer_art.rs kit builders).
const KIT_SUBJECTS: [&[u8]; 3] = [
    &[K_LIGHTHOUSE, K_FERRY, K_PIER, K_BOAT, K_SAILBOAT, K_PINE, K_MOON, K_SUN],
    &[K_TURTLE, K_LOG, K_BIRD, K_SUN, K_WILLOW, K_FOX],
    &[K_WINDOW, K_BOARD, K_DOOR, K_CASE, K_TABLE, K_KETTLE, K_LAMP, K_LANTERN, K_BELL, K_KEY],
];
const GALLERY_ITEMS: [u8; 4] = [K_BELL, K_LANTERN, K_KEY, K_CASE];
const COUNTABLE: [u8; 12] =
    [K_BOAT, K_SAILBOAT, K_PINE, K_TURTLE, K_LOG, K_BIRD, K_WILLOW, K_LAMP, K_BELL, K_LANTERN, K_KEY, K_WINDOW];
/// Entity slots in the model's heads; the generator uses up to five.
pub(crate) const SLOTS: usize = 6;
/// The composer's object limit (composer_ref MAX_OBJ).
const MAX_OBJ: usize = 8;

fn in_kit(c: u8, kit: u8) -> bool {
    KIT_SUBJECTS[usize::from(kit)].contains(&c)
}
fn sky(c: u8) -> bool {
    c == K_MOON || c == K_SUN
}
fn countable(c: u8) -> bool {
    COUNTABLE.contains(&c)
}

/// Which (relation, source, target) triples make sense in the kits.
pub(crate) fn rel_ok(rel: u8, s: u8, t: u8) -> bool {
    if s == t || sky(s) {
        return false;
    }
    match rel {
        R_ON => {
            (t == K_LOG && matches!(s, K_TURTLE | K_BIRD))
                || (t == K_TABLE && matches!(s, K_KETTLE | K_LAMP | K_BELL | K_LANTERN | K_KEY))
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

// ------------------------------------------------------------ plans

pub(crate) const NO_TARGET: u8 = 0xff;

/// One entity: concept, count 1..=3, its relation to another entity
/// (0 none, else R_*; `target` is that entity's concept) and the
/// near-water side relation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ent {
    pub concept: u8,
    pub count: u8,
    pub rel: u8,
    pub target: u8,
    pub near: bool,
}

/// A scene plan in canonical form: entities sorted by concept, one per
/// concept, so plans compare without any slot matching.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Plan {
    pub kit: u8,
    pub gallery: bool,
    pub time: u8,
    pub ents: Vec<Ent>,
}

impl Plan {
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = vec![self.kit, u8::from(self.gallery), self.time, self.ents.len() as u8];
        for e in &self.ents {
            v.extend([e.concept, e.count, e.rel, e.target, u8::from(e.near)]);
        }
        v
    }
    fn has(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.concept == c)
    }
    fn is_target(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.rel != 0 && e.target == c)
    }
    fn is_source(&self, c: u8) -> bool {
        self.ents.iter().any(|e| e.concept == c && e.rel != 0)
    }
    /// The keyword planner's defaults for an unstated time of day.
    fn default_time(&self) -> u8 {
        if self.has(K_MOON) {
            2
        } else if self.kit == ROOM && !self.gallery {
            1
        } else {
            0
        }
    }
    fn describe(&self) -> String {
        let t = ["day", "dusk", "night"][usize::from(self.time)];
        let mut s = format!("{}{} {t}:", KIT_NAMES[usize::from(self.kit)], if self.gallery { "/gallery" } else { "" });
        for e in &self.ents {
            write!(s, " {}", NAMES[usize::from(e.concept)]).unwrap();
            if e.count > 1 {
                write!(s, "x{}", e.count).unwrap();
            }
            if e.rel != 0 {
                let r = ["", "on", "by", "in", "under"][usize::from(e.rel)];
                write!(s, "({r} {})", NAMES[usize::from(e.target)]).unwrap();
            }
            if e.near {
                s.push_str("(near water)");
            }
        }
        s
    }
}

/// The legality predicate every decoded plan must pass.
pub(crate) fn legal(p: &Plan) -> Result<(), String> {
    if p.kit > 2 || p.time > 2 {
        return Err("kit or time out of range".into());
    }
    if p.ents.is_empty() || p.ents.len() > SLOTS {
        return Err(format!("{} entities", p.ents.len()));
    }
    if p.gallery && p.kit != ROOM {
        return Err("gallery outside the room kit".into());
    }
    let total: usize = p.ents.iter().map(|e| usize::from(e.count)).sum();
    if total > MAX_OBJ {
        return Err(format!("{total} objects"));
    }
    if p.has(K_MOON) && p.has(K_SUN) {
        return Err("moon and sun".into());
    }
    if p.has(K_MOON) && p.time != 2 {
        return Err("moon outside the night".into());
    }
    if p.has(K_SUN) && p.time == 2 {
        return Err("sun at night".into());
    }
    if p.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept)) && !p.gallery {
        return Err("gallery item outside a gallery".into());
    }
    for (i, e) in p.ents.iter().enumerate() {
        let name = NAMES.get(usize::from(e.concept)).ok_or("concept out of range")?;
        if i > 0 && p.ents[i - 1].concept >= e.concept {
            return Err("entities not in canonical order".into());
        }
        if !in_kit(e.concept, p.kit) {
            return Err(format!("{name} is not in the {} kit", KIT_NAMES[usize::from(p.kit)]));
        }
        if !(1..=3).contains(&e.count) || (e.count > 1 && !countable(e.concept)) {
            return Err(format!("{name} count {}", e.count));
        }
        if e.rel != 0 {
            if !p.has(e.target) || !rel_ok(e.rel, e.concept, e.target) {
                return Err(format!("{name} relation {} to {}", e.rel, e.target));
            }
            if p.is_target(e.concept) || p.is_source(e.target) {
                return Err(format!("{name}: chained relation"));
            }
        } else if e.target != NO_TARGET {
            return Err(format!("{name}: target without relation"));
        }
        if e.near && (p.kit == ROOM || e.rel != 0 || p.is_target(e.concept) || sky(e.concept)) {
            return Err(format!("{name}: near water"));
        }
    }
    Ok(())
}

// ------------------------------------------------------------ randomness

/// SplitMix64: small, fast and fully deterministic.
pub(crate) struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
    fn pick<'a, T>(&mut self, s: &'a [T]) -> &'a T {
        &s[self.below(s.len())]
    }
    /// Index drawn with the given weights.
    fn weighted(&mut self, w: &[u32]) -> usize {
        let mut x = self.below(w.iter().sum::<u32>() as usize) as u32;
        for (i, &wi) in w.iter().enumerate() {
            if x < wi {
                return i;
            }
            x -= wi;
        }
        w.len() - 1
    }
}

// ------------------------------------------------------------ plan sampler

pub(crate) fn sample_plan(r: &mut Rng) -> Option<Plan> {
    let kit = r.below(3) as u8;
    let gallery = kit == ROOM && r.chance(0.4);
    let n = 1 + r.weighted(&[3, 4, 3, 2, 1]);
    let mut pool: Vec<u8> = KIT_SUBJECTS[usize::from(kit)]
        .iter()
        .copied()
        .filter(|c| gallery || !GALLERY_ITEMS.contains(c))
        .collect();
    let mut chosen = Vec::new();
    while chosen.len() < n && !pool.is_empty() {
        let c = pool.remove(r.below(pool.len()));
        if sky(c) {
            pool.retain(|x| !sky(*x));
        }
        chosen.push(c);
    }
    chosen.sort_unstable();
    let mut ents: Vec<Ent> = chosen
        .iter()
        .map(|&c| {
            let count = if countable(c) { 1 + r.weighted(&[12, 5, 3]) as u8 } else { 1 };
            Ent { concept: c, count, rel: 0, target: NO_TARGET, near: false }
        })
        .collect();
    while ents.iter().map(|e| usize::from(e.count)).sum::<usize>() > MAX_OBJ {
        let i = ents.iter().rposition(|e| e.count > 1)?;
        ents[i].count -= 1;
    }
    // Relations: no chains, so a source is never a target.
    let mut order: Vec<usize> = (0..ents.len()).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, r.below(i + 1));
    }
    for &i in &order {
        if !r.chance(0.5) {
            continue;
        }
        let c = ents[i].concept;
        if ents.iter().any(|e| e.rel != 0 && e.target == c) {
            continue;
        }
        let mut cands = Vec::new();
        for t in &ents {
            if t.rel != 0 {
                continue;
            }
            for rel in R_ON..=R_UNDER {
                if rel_ok(rel, c, t.concept) {
                    cands.push((rel, t.concept));
                }
            }
        }
        if cands.is_empty() {
            continue;
        }
        let (rel, t) = *r.pick(&cands);
        ents[i].rel = rel;
        ents[i].target = t;
    }
    let mut p = Plan { kit, gallery, time: 0, ents };
    if kit != ROOM && r.chance(0.3) {
        let eligible: Vec<usize> = (0..p.ents.len())
            .filter(|&i| {
                let e = p.ents[i];
                e.rel == 0 && !sky(e.concept) && !p.is_target(e.concept)
            })
            .collect();
        for &i in &eligible {
            if r.chance(0.6) {
                p.ents[i].near = true;
            }
        }
    }
    p.time = if p.has(K_MOON) { 2 } else { r.below(if p.has(K_SUN) { 2 } else { 3 }) as u8 };
    if p.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept)) {
        p.gallery = true;
    }
    legal(&p).ok()?;
    Some(p)
}

// ------------------------------------------------------------ captions

/// Noun forms per concept: (singular, plural). The first form is the
/// keyword planner's own word; plural "" means the concept is uncountable.
const FORMS: [&[(&str, &str)]; NCON] = [
    &[("LIGHTHOUSE", "LIGHTHOUSES"), ("BEACON", "BEACONS"), ("LIGHT TOWER", "LIGHT TOWERS")],
    &[("FERRY", "FERRIES"), ("FERRYBOAT", "FERRYBOATS"), ("STEAMER", "STEAMERS")],
    &[("PIER", "PIERS"), ("DOCK", "DOCKS"), ("JETTY", "JETTIES"), ("LANDING", "LANDINGS")],
    &[("BOAT", "BOATS"), ("ROWBOAT", "ROWBOATS"), ("DINGHY", "DINGHIES"), ("SKIFF", "SKIFFS")],
    &[("SAILBOAT", "SAILBOATS"), ("YACHT", "YACHTS"), ("SLOOP", "SLOOPS"), ("SAILING BOAT", "SAILING BOATS")],
    &[("PINE", "PINES"), ("PINE TREE", "PINE TREES"), ("FIR", "FIRS"), ("EVERGREEN", "EVERGREENS"), ("TREE", "TREES")],
    &[("MOON", ""), ("FULL MOON", ""), ("CRESCENT MOON", "")],
    &[("SUN", ""), ("BRIGHT SUN", "")],
    &[("TURTLE", "TURTLES"), ("TERRAPIN", "TERRAPINS")],
    &[("LOG", "LOGS"), ("FALLEN LOG", "FALLEN LOGS"), ("STUMP", "STUMPS")],
    &[("BIRD", "BIRDS"), ("KINGFISHER", "KINGFISHERS"), ("SPARROW", "SPARROWS"), ("ROBIN", "ROBINS"), ("DUCK", "DUCKS")],
    &[("WILLOW", "WILLOWS"), ("WEEPING WILLOW", "WEEPING WILLOWS"), ("WILLOW TREE", "WILLOW TREES"), ("TREE", "TREES")],
    &[("KETTLE", "KETTLES"), ("TEAKETTLE", "TEAKETTLES"), ("POT", "POTS")],
    &[("LAMP", "LAMPS"), ("OIL LAMP", "OIL LAMPS"), ("CANDLE", "CANDLES")],
    &[("TABLE", "TABLES"), ("DESK", "DESKS"), ("COUNTER", "COUNTERS"), ("WORKBENCH", "WORKBENCHES")],
    &[("BELL", "BELLS"), ("CHIME", "CHIMES"), ("HANDBELL", "HANDBELLS")],
    &[("LANTERN", "LANTERNS"), ("PAPER LANTERN", "PAPER LANTERNS")],
    &[("KEY", "KEYS"), ("SKELETON KEY", "SKELETON KEYS")],
    &[("CASE", "CASES"), ("VITRINE", "VITRINES"), ("CABINET", "CABINETS"), ("DISPLAY CASE", "DISPLAY CASES"), ("SHOWCASE", "SHOWCASES")],
    &[("WINDOW", "WINDOWS"), ("WINDOWPANE", "WINDOWPANES")],
    &[("DOOR", "DOORS"), ("DOORWAY", "DOORWAYS")],
    &[("FOX", "FOXES"), ("VIXEN", "VIXENS"), ("RED FOX", "RED FOXES")],
    &[("NOTICE BOARD", "NOTICE BOARDS"), ("BULLETIN BOARD", "BULLETIN BOARDS"), ("CORKBOARD", "CORKBOARDS")],
];
/// Forms that name more than one kit's subject, so the caption must state
/// the setting.
const AMBIGUOUS: [&str; 2] = ["TREE", "TREES"];

/// Held-out words: never in training captions, only in the novel-word
/// stratum of dev and test. Each is a WordNet hyponym or synonym of its
/// concept, so only the word-to-concept table can resolve it.
pub(crate) const NOVEL: &[(u8, &str, &str)] = &[
    (K_TURTLE, "TORTOISE", "TORTOISES"),
    (K_BOAT, "CANOE", "CANOES"),
    (K_PINE, "SPRUCE", "SPRUCES"),
    (K_BIRD, "HERON", "HERONS"),
    (K_BIRD, "OWL", "OWLS"),
    (K_KETTLE, "TEAPOT", "TEAPOTS"),
    (K_PIER, "WHARF", "WHARVES"),
    (K_SAILBOAT, "SCHOONER", "SCHOONERS"),
    (K_FOX, "CAT", "CATS"),
    (K_LAMP, "TORCH", "TORCHES"),
    (K_FERRY, "LINER", "LINERS"),
    (K_DOOR, "HATCH", "HATCHES"),
];

const ADJECTIVES: [&str; 16] = [
    "OLD", "SMALL", "LITTLE", "BIG", "TALL", "QUIET", "LONELY", "RED", "BLUE", "GREEN", "WHITE", "BROWN", "WOODEN",
    "BRASS", "SLEEPY", "TINY",
];
const PREFIXES: [&str; 7] = ["A PICTURE OF", "A PAINTING OF", "DRAW", "PAINT", "SHOW ME", "A SCENE WITH", "A VIEW OF"];
const REL_WORDS: [&[&str]; 5] = [
    &[],
    &["ON", "ON TOP OF", "UPON", "ATOP", "RESTING ON", "SITTING ON"],
    &["BY", "BESIDE", "NEAR", "NEXT TO", "ALONGSIDE", "CLOSE TO"],
    &["IN", "INSIDE", "WITHIN", "INSIDE OF"],
    &["UNDER", "BELOW", "BENEATH", "UNDERNEATH"],
];
const SETTINGS: [&[&str]; 4] = [
    &["ON THE COAST", "AT THE COAST", "AT SEA", "ON THE SHORE", "IN THE HARBOR", "AT THE BEACH", "IN THE BAY", "AT THE SEASIDE"],
    &["AT THE POND", "ON THE POND", "AT THE LAKE", "IN THE MEADOW", "IN THE MARSH", "IN THE WETLANDS", "AT THE CREEK"],
    &["IN A ROOM", "IN THE HOUSE", "IN THE KITCHEN", "INDOORS", "IN A PARLOR", "IN THE STUDY", "AT HOME"],
    &["IN A MUSEUM", "AT THE GALLERY", "IN THE MUSEUM", "IN AN EXHIBIT HALL", "AT THE EXHIBITION"],
];
/// Near-water phrases; the last one names no kit.
const NEAR_WORDS: [&[&str]; 2] = [
    &["BY THE SEA", "BY THE SHORE", "NEAR THE SEA", "BESIDE THE SEA", "BY THE WATER"],
    &["BY THE POND", "BY THE LAKE", "NEAR THE POND", "BESIDE THE POND", "BY THE WATER"],
];
const TIMES: [&[&str]; 3] = [
    &["IN THE MORNING", "AT NOON", "AT DAWN", "IN THE AFTERNOON", "DURING THE DAY", "IN DAYLIGHT", "AT MIDDAY"],
    &["AT DUSK", "AT SUNSET", "IN THE EVENING", "AT TWILIGHT", "AT NIGHTFALL", "AT GOLDEN HOUR"],
    &["AT NIGHT", "AT MIDNIGHT", "AFTER DARK", "LATE AT NIGHT", "IN THE DARK", "UNDER THE STARS"],
];

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Style {
    /// Keyword-planner words in a keyword-planner order.
    Canonical,
    Paraphrase,
    /// A paraphrase with one held-out word.
    Novel,
}

struct Render<'a> {
    r: &'a mut Rng,
    style: Style,
    /// Concept that takes its held-out word in the novel style.
    novel: Option<(u8, &'static str, &'static str)>,
    ambiguous: bool,
}

impl Render<'_> {
    fn canon(&self) -> bool {
        self.style == Style::Canonical
    }

    fn noun(&mut self, c: u8, plural: bool) -> String {
        if let Some((nc, s, p)) = self.novel
            && nc == c
            && (!plural || !p.is_empty())
        {
            return (if plural { p } else { s }).to_string();
        }
        let forms = FORMS[usize::from(c)];
        let (s, p) = if self.canon() { forms[0] } else { *self.r.pick(forms) };
        let w = if plural { p } else { s };
        if AMBIGUOUS.contains(&w) {
            self.ambiguous = true;
        }
        w.to_string()
    }

    fn np(&mut self, e: &Ent) -> String {
        let mut noun = self.noun(e.concept, e.count > 1);
        if !self.canon() && self.r.chance(0.2) {
            noun = format!("{} {noun}", self.r.pick(&ADJECTIVES));
        }
        let det = match e.count {
            1 if sky(e.concept) => {
                if self.canon() || self.r.chance(0.85) {
                    "THE"
                } else {
                    "A"
                }
            }
            1 => {
                let vowel = noun.starts_with(['A', 'E', 'I', 'O', 'U']);
                let a = if vowel { "AN" } else { "A" };
                if self.canon() {
                    a
                } else {
                    [a, "THE", "ONE", ""][self.r.weighted(&[55, 30, 7, 8])]
                }
            }
            2 if self.canon() => "TWO",
            2 => *self.r.pick(&["TWO", "TWO", "2", "A PAIR OF", "A COUPLE OF"]),
            _ if self.canon() => "THREE",
            _ => *self.r.pick(&["THREE", "THREE", "3", "A TRIO OF"]),
        };
        if det.is_empty() { noun } else { format!("{det} {noun}") }
    }

    fn list(&mut self, ents: &[Ent]) -> String {
        let parts: Vec<String> = ents.iter().map(|e| self.np(e)).collect();
        parts.join(" AND ")
    }

    fn rel_word(&mut self, rel: u8) -> &'static str {
        let w = REL_WORDS[usize::from(rel)];
        if self.canon() { w[0] } else { self.r.pick(w) }
    }

    /// Sources sharing one (relation, target), forwards or reversed.
    fn clause(&mut self, sources: &[Ent], target: &Ent) -> String {
        let rel = sources[0].rel;
        if !self.canon() && self.r.chance(0.2) {
            let t = self.np(target);
            let s = self.list(sources);
            let it = if target.count > 1 { "THEM" } else { "IT" };
            return match rel {
                R_UNDER if sky(target.concept) => format!("{t} {} {s}", self.r.pick(&["ABOVE", "OVER", "SHINING ON"])),
                R_ON => format!("{t} WITH {s} ON {it}"),
                R_IN => format!("{t} WITH {s} {}", self.r.pick(&["INSIDE", "IN IT"])),
                R_UNDER => format!("{t} WITH {s} UNDER {it}"),
                _ => format!("{t} WITH {s} {} {it}", self.r.pick(&["BESIDE", "NEXT TO"])),
            };
        }
        let s = self.list(sources);
        let w = self.rel_word(rel);
        let t = self.np(target);
        format!("{s} {w} {t}")
    }
}

/// Order the composer reads items in: relation sources, then free
/// subjects, then relation targets, then the sky. For every composer
/// caption this is the keyword planner's own mention order.
pub(crate) fn cart_order(p: &Plan) -> Vec<usize> {
    let rank = |e: &Ent| {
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

/// Caption words: 16 at most, the cartridge planner's word buffer.
pub(crate) const MAX_WORDS: usize = 16;

pub(crate) fn render(p: &Plan, r: &mut Rng, style: Style) -> Option<String> {
    let novel = if style == Style::Novel {
        let cands: Vec<_> =
            NOVEL.iter().filter(|n| p.ents.iter().any(|e| e.concept == n.0 && (e.count == 1 || !n.2.is_empty()))).collect();
        if cands.is_empty() {
            return None;
        }
        Some(**r.pick(&cands))
    } else {
        None
    };
    let mut rd = Render { r, style, novel, ambiguous: false };
    let order = cart_order(p);
    // Relation clauses, grouped by (relation, target), in cart order.
    let mut clauses: Vec<String> = Vec::new();
    let mut done = vec![false; p.ents.len()];
    for &i in &order {
        let e = p.ents[i];
        if e.rel == 0 || done[i] {
            continue;
        }
        let group: Vec<usize> =
            order.iter().copied().filter(|&j| p.ents[j].rel == e.rel && p.ents[j].target == e.target).collect();
        let sources: Vec<Ent> = group.iter().map(|&j| p.ents[j]).collect();
        let ti = p.ents.iter().position(|x| x.concept == e.target)?;
        for j in group {
            done[j] = true;
        }
        done[ti] = true;
        clauses.push(rd.clause(&sources, &p.ents[ti]));
    }
    // Near-water group, with its phrase.
    let near: Vec<Ent> = order.iter().map(|&i| p.ents[i]).filter(|e| e.near).collect();
    let mut kit_stated = false;
    let near_chunk = if near.is_empty() {
        None
    } else {
        let words = NEAR_WORDS[usize::from(p.kit)];
        let w = if rd.canon() { words[0] } else { rd.r.pick(words) };
        kit_stated = w != "BY THE WATER";
        for &i in &order {
            if p.ents[i].near {
                done[i] = true;
            }
        }
        Some(format!("{} {w}", rd.list(&near)))
    };
    let free: Vec<Ent> = order.iter().filter(|&&i| !done[i]).map(|&i| p.ents[i]).collect();
    let mut free_chunks: Vec<String> = free.iter().map(|e| rd.np(e)).collect();
    if !rd.canon() {
        for i in (1..clauses.len()).rev() {
            clauses.swap(i, rd.r.below(i + 1));
        }
        for i in (1..free_chunks.len()).rev() {
            free_chunks.swap(i, rd.r.below(i + 1));
        }
    }
    let mut chunks: Vec<String> = Vec::new();
    chunks.extend(near_chunk);
    chunks.extend(clauses);
    chunks.extend(free_chunks);
    let mut ents = String::new();
    for (k, c) in chunks.iter().enumerate() {
        if k > 0 {
            ents.push_str(if !rd.canon() && rd.r.chance(0.15) { " WITH " } else { " AND " });
        }
        ents.push_str(c);
    }
    // Setting: needed when nothing else fixes the kit and gallery flag.
    let first = p.ents[order[0]].concept;
    let kit_from_items =
        !rd.ambiguous && p.ents.iter().any(|e| e.concept != K_SUN && novel.is_none_or(|n| n.0 != e.concept));
    let gallery_from_items = p.gallery == p.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept));
    let needed = if rd.canon() {
        // The keyword planner takes the kit from its first item.
        !kit_stated && (home(first) != p.kit || !gallery_from_items)
    } else {
        !kit_stated && (!kit_from_items || !gallery_from_items)
    };
    let setting = if needed || (!kit_stated && !rd.canon() && rd.r.chance(0.6)) {
        let list = SETTINGS[usize::from(p.kit) + usize::from(p.gallery)];
        Some(if rd.canon() { list[0] } else { *rd.r.pick(list) })
    } else {
        None
    };
    let time_needed = p.time != p.default_time();
    let time = if time_needed || (!rd.canon() && rd.r.chance(0.5)) {
        let list = TIMES[usize::from(p.time)];
        Some(if rd.canon() { list[0] } else { *rd.r.pick(list) })
    } else {
        None
    };
    let (s, t) = (setting.unwrap_or(""), time.unwrap_or(""));
    let e = ents.as_str();
    let parts: Vec<&str> = if rd.canon() {
        vec![e, s, t]
    } else {
        match rd.r.weighted(&[35, 20, 15, 10, 10, 10]) {
            0 => vec![e, s, t],
            1 => vec![e, t, s],
            2 => vec![t, e, s],
            3 => vec![s, e, t],
            4 => vec![t, s, e],
            _ => vec![s, t, e],
        }
    };
    let mut text = parts.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
    if !rd.canon() && rd.r.chance(0.15) {
        text = format!("{} {text}", rd.r.pick(&PREFIXES));
    }
    (text.split(' ').count() <= MAX_WORDS).then_some(text)
}

// ------------------------------------------------------------ baseline

// Copied from tools/tokens4snes-cli/src/composer_ref.rs at e426920
// (LEXICON, HOME and parse, unchanged apart from names), so the baseline
// is the cartridge's keyword planner and the CLI stays untouched.
const W_STOP: u8 = 0x80;
const W_DAY: u8 = 0x90;
const W_DUSK: u8 = 0x91;
const W_NIGHT: u8 = 0x92;
const W_TWO: u8 = 0xa2;
const W_THREE: u8 = 0xa3;
const W_ON: u8 = 0xb1;
const W_BY: u8 = 0xb2;
const W_IN: u8 = 0xb3;
const W_UNDER: u8 = 0xb4;
const W_COAST: u8 = 0xc0;
const W_POND: u8 = 0xc1;
const W_ROOM: u8 = 0xc2;
const W_GALLERY: u8 = 0xc3;
const W_WATERSIDE: u8 = 0x08;

const LEXICON: &[(&str, u8)] = &[
    ("A", W_STOP), ("AN", W_STOP), ("THE", W_STOP), ("OF", W_STOP), ("AT", W_STOP), ("AND", W_STOP), ("WITH", W_STOP),
    ("DUSK", W_DUSK), ("EVENING", W_DUSK), ("SUNSET", W_DUSK), ("TWILIGHT", W_DUSK),
    ("NIGHT", W_NIGHT), ("MIDNIGHT", W_NIGHT),
    ("MORNING", W_DAY), ("DAY", W_DAY), ("NOON", W_DAY), ("DAWN", W_DAY), ("AFTERNOON", W_DAY),
    ("TWO", W_TWO), ("PAIR", W_TWO), ("THREE", W_THREE),
    ("ON", W_ON), ("BY", W_BY), ("BESIDE", W_BY), ("NEAR", W_BY), ("NEXT", W_BY),
    ("IN", W_IN), ("INSIDE", W_IN), ("UNDER", W_UNDER), ("BELOW", W_UNDER), ("BENEATH", W_UNDER),
    ("COAST", W_COAST), ("SEA", W_COAST | W_WATERSIDE), ("SHORE", W_COAST | W_WATERSIDE), ("HARBOR", W_COAST),
    ("BEACH", W_COAST), ("BAY", W_COAST),
    ("POND", W_POND | W_WATERSIDE), ("LAKE", W_POND | W_WATERSIDE), ("MEADOW", W_POND), ("MARSH", W_POND),
    ("MUSEUM", W_GALLERY), ("GALLERY", W_GALLERY), ("ROOM", W_ROOM), ("HOUSE", W_ROOM), ("KITCHEN", W_ROOM),
    ("LIGHTHOUSE", K_LIGHTHOUSE), ("FERRY", K_FERRY), ("PIER", K_PIER), ("DOCK", K_PIER),
    ("JETTY", K_PIER), ("BOAT", K_BOAT), ("BOATS", K_BOAT), ("ROWBOAT", K_BOAT),
    ("SAILBOAT", K_SAILBOAT), ("YACHT", K_SAILBOAT), ("PINE", K_PINE), ("TREE", K_PINE),
    ("MOON", K_MOON), ("SUN", K_SUN), ("TURTLE", K_TURTLE), ("LOG", K_LOG),
    ("BIRD", K_BIRD), ("KINGFISHER", K_BIRD), ("WILLOW", K_WILLOW), ("KETTLE", K_KETTLE),
    ("LAMP", K_LAMP), ("TABLE", K_TABLE), ("DESK", K_TABLE), ("BELL", K_BELL),
    ("LANTERN", K_LANTERN), ("KEY", K_KEY), ("CASE", K_CASE), ("VITRINE", K_CASE),
    ("CABINET", K_CASE), ("WINDOW", K_WINDOW), ("DOOR", K_DOOR), ("FOX", K_FOX),
];

/// Home kit of each concept, in concept order.
const HOME: [u8; NCON] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 2];

fn home(c: u8) -> u8 {
    HOME[usize::from(c)]
}

/// The composer's eight menu captions.
pub(crate) const CAPTIONS: [&str; 8] = [
    "A LIGHTHOUSE AT DUSK",
    "A FERRY BY THE PIER AT NIGHT",
    "A TURTLE ON A LOG IN THE MORNING",
    "TWO BOATS AND A PINE ON THE COAST",
    "A KETTLE AND LAMP ON A TABLE",
    "A BELL IN A MUSEUM CASE",
    "A SAILBOAT UNDER THE MOON",
    "A FOX BY THE POND AT DUSK",
];

/// The keyword planner's own plan record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeywordPlan {
    pub kit: usize,
    pub gallery: bool,
    pub time: u8,
    pub items: Vec<(u8, u8)>,
    pub rels: Vec<(u8, u8, u8)>,
    pub srels: Vec<(u8, u8)>,
}

fn lookup(word: &str) -> Option<u8> {
    LEXICON.iter().find(|w| w.0 == word).map(|w| w.1)
}

pub(crate) fn keyword_parse(caption: &str) -> KeywordPlan {
    let words: Vec<&str> = caption.split(' ').filter(|w| !w.is_empty()).collect();
    let mut kit = 0xffu8;
    let mut gallery = false;
    let mut time = 0xffu8;
    let mut items: Vec<(u8, u8)> = Vec::new();
    let mut rels = Vec::new();
    let mut srels = Vec::new();
    let mut pending = 0u8;
    let mut group = 0usize;
    let mut count = 1u8;
    let mut home = 0xffu8;
    for (i, w) in words.iter().enumerate() {
        let Some(code) = lookup(w) else { continue };
        match code {
            W_STOP => {}
            W_DAY | W_DUSK | W_NIGHT => {
                time = code - W_DAY;
                pending = 0;
            }
            W_TWO | W_THREE => count = code - 0xa0,
            W_ON | W_BY | W_IN | W_UNDER => pending = code - 0xb0,
            c if c >= W_COAST => {
                let setting = c & !W_WATERSIDE;
                kit = match setting {
                    W_COAST => 0,
                    W_POND => 1,
                    _ => 2,
                };
                if setting == W_GALLERY {
                    gallery = true;
                }
                if words.get(i + 1).and_then(|n| lookup(n)).is_some_and(|n| n < 0x80) {
                    continue;
                }
                if pending != 0 {
                    if pending == R_BY && c & W_WATERSIDE != 0 {
                        for a in group..items.len() {
                            srels.push((a as u8, R_NEARWATER));
                        }
                    }
                    group = items.len();
                    pending = 0;
                }
            }
            key => {
                if home == 0xff {
                    home = HOME[usize::from(key)];
                }
                let idx = items.len();
                items.push((key, count));
                count = 1;
                if pending != 0 {
                    for a in group..idx {
                        rels.push((a as u8, pending, idx as u8));
                    }
                    group = idx + 1;
                    pending = 0;
                }
            }
        }
    }
    if kit == 0xff {
        kit = if home == 0xff { 0 } else { home };
    }
    if items.iter().any(|it| matches!(it.0, K_BELL | K_LANTERN | K_KEY | K_CASE)) {
        gallery = true;
    }
    if time == 0xff {
        time = if kit == ROOM && !gallery { 1 } else { 0 };
    }
    if items.iter().any(|it| it.0 == K_MOON) {
        time = 2;
    }
    KeywordPlan { kit: usize::from(kit), gallery, time, items, rels, srels }
}

/// The keyword plan in canonical form (first mention of a concept wins).
pub(crate) fn canonical(k: &KeywordPlan) -> Plan {
    let mut ents: Vec<Ent> = Vec::new();
    for (i, &(c, n)) in k.items.iter().enumerate() {
        if ents.iter().any(|e| e.concept == c) {
            continue;
        }
        let (rel, target) =
            k.rels.iter().find(|r| usize::from(r.0) == i).map_or((0, NO_TARGET), |r| (r.1, k.items[usize::from(r.2)].0));
        let near = k.srels.iter().any(|s| usize::from(s.0) == i);
        ents.push(Ent { concept: c, count: n, rel, target, near });
    }
    ents.sort();
    Plan { kit: k.kit as u8, gallery: k.gallery, time: k.time, ents }
}

/// The composer's WRAM plan record, as composer.s lays it out from KIT
/// ($0214) onward, packed: KIT, GALLERY, TIME, NITEMS, NPRELS, NPSRELS as
/// 16-bit words, then ITEMS ($0250, 8 x key,count), PRELS ($02c0,
/// 16 x a,r,b,0) and PSRELS ($0300, 8 x a,r). 108 bytes.
pub(crate) fn record(k: &KeywordPlan) -> Vec<u8> {
    let mut v = Vec::new();
    for w in [k.kit, usize::from(k.gallery), usize::from(k.time), k.items.len(), k.rels.len(), k.srels.len()] {
        v.extend((w as u16).to_le_bytes());
    }
    let mut items = [0u8; 16];
    for (i, it) in k.items.iter().take(8).enumerate() {
        items[2 * i] = it.0;
        items[2 * i + 1] = it.1;
    }
    let mut rels = [0u8; 64];
    for (i, r) in k.rels.iter().take(16).enumerate() {
        rels[4 * i..4 * i + 3].copy_from_slice(&[r.0, r.1, r.2]);
    }
    let mut srels = [0u8; 16];
    for (i, s) in k.srels.iter().take(8).enumerate() {
        srels[2 * i] = s.0;
        srels[2 * i + 1] = s.1;
    }
    v.extend(items);
    v.extend(rels);
    v.extend(srels);
    v
}

/// A canonical plan as the keyword planner's record, in cart order.
pub(crate) fn to_keyword(p: &Plan) -> KeywordPlan {
    let order = cart_order(p);
    let pos = |c: u8| order.iter().position(|&i| p.ents[i].concept == c).unwrap() as u8;
    let mut rels = Vec::new();
    let mut srels = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let e = p.ents[i];
        if e.rel != 0 {
            rels.push((k as u8, e.rel, pos(e.target)));
        }
        if e.near {
            srels.push((k as u8, R_NEARWATER));
        }
    }
    KeywordPlan {
        kit: usize::from(p.kit),
        gallery: p.gallery,
        time: p.time,
        items: order.iter().map(|&i| (p.ents[i].concept, p.ents[i].count)).collect(),
        rels,
        srels,
    }
}

// ------------------------------------------------------------ heads

// Two output layouts share kit 3, gallery 2 and time 3 at the front.
// Slots: per entity slot, class 24 (23 concepts and EMPTY, slots in
// concept order), count 3, relation 5, target 23, near 2.
// Concepts: per kit concept, present 2, count 3, relation 5, target 23,
// near 2. The slot layout is the issue's design (it scales to large
// concept sets with hierarchical class heads); the concept layout keys
// every attribute by concept, which is order free.
const O_KIT: usize = 0;
const O_GAL: usize = 3;
const O_TIME: usize = 5;
const O_ENT: usize = 8;
const EMPTY: u8 = NCON as u8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Layout {
    Slots,
    Concepts,
}

/// Offsets of the attribute heads inside one slot or concept block.
struct Attr {
    width: usize,
    cnt: usize,
    rel: usize,
    tgt: usize,
    near: usize,
}

impl Layout {
    fn attr(self) -> Attr {
        match self {
            Layout::Slots => Attr { width: 57, cnt: 24, rel: 27, tgt: 32, near: 55 },
            Layout::Concepts => Attr { width: 35, cnt: 2, rel: 5, tgt: 10, near: 33 },
        }
    }
    pub fn outputs(self) -> usize {
        O_ENT + self.attr().width * if self == Layout::Slots { SLOTS } else { NCON }
    }
    /// Block of entity `s` (slot order) holding concept `c`.
    fn base(self, s: usize, c: u8) -> usize {
        O_ENT + self.attr().width * if self == Layout::Slots { s } else { usize::from(c) }
    }
}

fn bits(it: impl IntoIterator<Item = u8>) -> u32 {
    it.into_iter().fold(0, |m, j| m | 1 << j)
}

fn head(off: usize, len: usize, mask: u32, target: u8) -> Head {
    debug_assert!(mask >> target & 1 == 1, "target outside its mask at {off}");
    Head { off: off as u16, len: len as u8, mask, target }
}

/// Training heads for a plan: every field whose value is not forced, with
/// the legality mask conditioned on the true values of earlier fields.
pub(crate) fn heads(p: &Plan, layout: Layout) -> Vec<Head> {
    let mut h = vec![head(O_KIT, 3, 0b111, p.kit)];
    let gal_items = p.ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept));
    if p.kit == ROOM && !gal_items {
        h.push(head(O_GAL, 2, 0b11, u8::from(p.gallery)));
    }
    if !p.has(K_MOON) {
        h.push(head(O_TIME, 3, if p.has(K_SUN) { 0b011 } else { 0b111 }, p.time));
    }
    let present: Vec<u8> = p.ents.iter().map(|e| e.concept).collect();
    match layout {
        Layout::Slots => {
            for s in 0..SLOTS {
                let prev = if s == 0 { None } else { Some(p.ents.get(s - 1).map(|e| e.concept)) };
                let cls_mask = match prev {
                    Some(None) => break,
                    None => class_mask(p.kit, None, false),
                    Some(Some(c)) => class_mask(p.kit, Some(c), present[..s].contains(&K_MOON)),
                };
                let target = p.ents.get(s).map_or(EMPTY, |e| e.concept);
                h.push(head(layout.base(s, 0), 24, cls_mask, target));
            }
        }
        Layout::Concepts => {
            for &c in KIT_SUBJECTS[usize::from(p.kit)] {
                h.push(head(layout.base(0, c), 2, 0b11, u8::from(p.has(c))));
            }
        }
    }
    let a = layout.attr();
    for (s, e) in p.ents.iter().enumerate() {
        let base = layout.base(s, e.concept);
        if countable(e.concept) {
            h.push(head(base + a.cnt, 3, 0b111, e.count - 1));
        }
        let rel_mask = bits((0..5u8).filter(|&r| r == 0 || present.iter().any(|&t| rel_ok(r, e.concept, t))));
        h.push(head(base + a.rel, 5, rel_mask, e.rel));
        if e.rel != 0 {
            let m = bits(present.iter().copied().filter(|&t| rel_ok(e.rel, e.concept, t)));
            h.push(head(base + a.tgt, NCON, m, e.target));
        }
        if p.kit != ROOM && e.rel == 0 && !sky(e.concept) && !p.is_target(e.concept) {
            h.push(head(base + a.near, 2, 0b11, u8::from(e.near)));
        }
    }
    h
}

/// Legal classes for a slot: concepts of the kit above the previous slot's
/// concept (or EMPTY after the first slot), never the sun after the moon.
fn class_mask(kit: u8, prev: Option<u8>, moon: bool) -> u32 {
    let mut m = bits(KIT_SUBJECTS[usize::from(kit)].iter().copied().filter(|&c| prev.is_none_or(|p| c > p)));
    if moon {
        m &= !(1 << K_SUN);
    }
    if prev.is_some() {
        m |= 1 << EMPTY;
    }
    m
}

fn argmax(v: &[f64], mask: u32) -> u8 {
    let mut best = None;
    for (j, x) in v.iter().enumerate() {
        if mask >> j & 1 == 1 && best.is_none_or(|(_, b)| *x > b) {
            best = Some((j, *x));
        }
    }
    best.map_or(0, |b| b.0 as u8)
}

/// The concepts a plan holds, in concept order.
fn concepts(o: &[f64], layout: Layout, kit: u8) -> Vec<u8> {
    match layout {
        Layout::Slots => {
            let mut v: Vec<u8> = Vec::new();
            for s in 0..SLOTS {
                let base = layout.base(s, 0);
                let moon = v.contains(&K_MOON);
                let c = argmax(&o[base..base + 24], class_mask(kit, v.last().copied(), moon));
                if c == EMPTY {
                    break;
                }
                v.push(c);
            }
            v
        }
        Layout::Concepts => {
            // Margin of "present" over "absent" for each kit concept; keep
            // the positive ones (at least the best one, at most SLOTS), and
            // only the surer of the moon and the sun.
            let mut m: Vec<(f64, u8)> = KIT_SUBJECTS[usize::from(kit)]
                .iter()
                .map(|&c| {
                    let b = layout.base(0, c);
                    (o[b + 1] - o[b], c)
                })
                .collect();
            m.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut v: Vec<u8> = Vec::new();
            for (k, &(margin, c)) in m.iter().enumerate() {
                if (k > 0 && margin <= 0.0) || v.len() == SLOTS || (sky(c) && v.iter().any(|&x| sky(x))) {
                    continue;
                }
                v.push(c);
            }
            v.sort_unstable();
            v
        }
    }
}

/// Masked greedy decode: every output is legal by construction.
pub(crate) fn decode(o: &[f64], layout: Layout) -> Plan {
    decode_relations(o, layout, false).0
}

/// Decode matching plans that differ only in the resolution of relation conflicts.
fn decode_relations(o: &[f64], layout: Layout, compare: bool) -> (Plan, Option<Plan>) {
    let a = layout.attr();
    let kit = argmax(&o[O_KIT..O_KIT + 3], 0b111);
    let mut ents: Vec<Ent> = concepts(o, layout, kit)
        .into_iter()
        .enumerate()
        .map(|(s, c)| {
            let base = layout.base(s, c) + a.cnt;
            let count = if countable(c) { 1 + argmax(&o[base..base + 3], 0b111) } else { 1 };
            Ent { concept: c, count, rel: 0, target: NO_TARGET, near: false }
        })
        .collect();
    // The composer's object limit: trim the last multiple first.
    while ents.iter().map(|e| usize::from(e.count)).sum::<usize>() > MAX_OBJ {
        let i = ents.iter().rposition(|e| e.count > 1).unwrap();
        ents[i].count -= 1;
    }
    let gal_items = ents.iter().any(|e| GALLERY_ITEMS.contains(&e.concept));
    let gallery = kit == ROOM && (gal_items || argmax(&o[O_GAL..O_GAL + 2], 0b11) == 1);
    let has = |c: u8| ents.iter().any(|e| e.concept == c);
    let time = if has(K_MOON) {
        2
    } else {
        argmax(&o[O_TIME..O_TIME + 3], if has(K_SUN) { 0b011 } else { 0b111 })
    };
    // Relations: each entity's best (relation, target), accepted in order
    // of confidence unless it would chain.
    let present: Vec<u8> = ents.iter().map(|e| e.concept).collect();
    let mut best: Vec<(f64, usize, u8, u8)> = Vec::new();
    for (s, e) in ents.iter().enumerate() {
        let base = layout.base(s, e.concept);
        let rl = &o[base + a.rel..base + a.rel + 5];
        let rel_mask = bits((1..5u8).filter(|&r| present.iter().any(|&t| rel_ok(r, e.concept, t))));
        if rel_mask == 0 {
            continue;
        }
        let r = argmax(rl, rel_mask);
        if rl[usize::from(r)] <= rl[0] {
            continue;
        }
        let tmask = bits(present.iter().copied().filter(|&t| rel_ok(r, e.concept, t)));
        let t = argmax(&o[base + a.tgt..base + a.tgt + NCON], tmask);
        best.push((rl[usize::from(r)] - rl[0], s, r, t));
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut accepted = 0u8;
    for &(_, s, r, t) in &best {
        let c = ents[s].concept;
        let chained = ents.iter().any(|e| e.rel != 0 && e.target == c) || ents.iter().any(|e| e.concept == t && e.rel != 0);
        if !chained {
            ents[s].rel = r;
            ents[s].target = t;
            accepted |= 1 << s;
        }
    }
    let mut p = Plan { kit, gallery, time, ents };
    let alt = compare.then(|| {
        // This path receives integer Q24 logits. Widen each operand before
        // subtracting to keep margin and subset comparisons exact.
        let margins = best.iter().map(|&(_, s, r, t)| {
            let logits = layout.base(s, p.ents[s].concept) + a.rel;
            (o[logits + usize::from(r)] as i128 - o[logits] as i128, s, t)
        });
        let selected = relations::select(&p, margins, accepted);
        let mut alt = p.clone();
        for e in &mut alt.ents {
            e.rel = 0;
            e.target = NO_TARGET;
        }
        for &(_, s, r, t) in &best {
            if selected & (1 << s) != 0 {
                alt.ents[s].rel = r;
                alt.ents[s].target = t;
            }
        }
        set_near(&mut alt, o, layout);
        alt
    });
    set_near(&mut p, o, layout);
    (p, alt)
}

fn set_near(p: &mut Plan, o: &[f64], layout: Layout) {
    if p.kit == ROOM {
        return;
    }
    for s in 0..p.ents.len() {
        let e = p.ents[s];
        if e.rel == 0 && !sky(e.concept) && !p.is_target(e.concept) {
            let base = layout.base(s, e.concept) + layout.attr().near;
            p.ents[s].near = argmax(&o[base..base + 2], 0b11) == 1;
        }
    }
}

// ------------------------------------------------------------ features

const ARTICLES: [&str; 3] = ["A", "AN", "THE"];

pub(crate) fn fnv(kind: u8, parts: &[&str]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    let mut eat = |b: u8| h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    eat(kind);
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            eat(b' ');
        }
        p.bytes().for_each(&mut eat);
    }
    h
}

pub(crate) struct Featurizer {
    pub buckets: u32,
    pub classes: HashMap<String, u8>,
    pub trigrams: bool,
}

impl Featurizer {
    /// Word unigrams and bigrams (articles dropped, with start and end
    /// marks), plus the same over a stream where words with a WordNet
    /// concept become that concept's token. Raw features of a mapped word
    /// carry its word index as the dropout group.
    pub fn feats(&self, text: &str) -> Vec<Feat> {
        let words: Vec<&str> = text.split_whitespace().filter(|w| !ARTICLES.contains(w)).collect();
        let class: Vec<Option<u8>> = words.iter().map(|w| self.classes.get(*w).copied()).collect();
        let grp = |i: usize| if class[i].is_some() && i < 255 { i as u8 } else { NO_GROUP };
        let tokens: Vec<String> =
            words.iter().zip(&class).map(|(w, c)| c.map_or(w.to_string(), |c| format!("#{c}"))).collect();
        let mut f: Vec<Feat> = Vec::new();
        let mut add = |h: u32, g: u8| f.push((h % self.buckets, g));
        let n = words.len();
        for i in 0..n {
            add(fnv(b'U', &[words[i]]), grp(i));
            let prev = if i == 0 { "^" } else { words[i - 1] };
            let g = if grp(i) != NO_GROUP {
                grp(i)
            } else if i > 0 {
                grp(i - 1)
            } else {
                NO_GROUP
            };
            add(fnv(b'B', &[prev, words[i]]), g);
            if self.trigrams && i >= 2 {
                add(fnv(b'T', &[words[i - 2], words[i - 1], words[i]]), g);
            }
            if class[i].is_some() {
                add(fnv(b'C', &[tokens[i].as_str()]), NO_GROUP);
            }
            let ptok = if i == 0 { "^" } else { tokens[i - 1].as_str() };
            if class[i].is_some() || (i > 0 && class[i - 1].is_some()) {
                add(fnv(b'D', &[ptok, tokens[i].as_str()]), NO_GROUP);
            }
        }
        if n > 0 {
            add(fnv(b'B', &[words[n - 1], "$"]), grp(n - 1));
            if class[n - 1].is_some() {
                add(fnv(b'D', &[tokens[n - 1].as_str(), "$"]), NO_GROUP);
            }
        }
        f.sort_unstable();
        f.dedup_by_key(|x| x.0);
        f
    }
}

/// Every word the generator can write, for the word-to-concept table.
fn vocabulary() -> Vec<String> {
    let mut v: HashSet<String> = HashSet::new();
    let mut add = |s: &str| {
        for w in s.split(' ') {
            v.insert(w.to_string());
        }
    };
    for forms in FORMS {
        for (s, p) in forms {
            add(s);
            add(p);
        }
    }
    for n in NOVEL {
        add(n.1);
        add(n.2);
    }
    for list in [&ADJECTIVES[..], &PREFIXES[..]] {
        list.iter().for_each(|s| add(s));
    }
    for l in REL_WORDS.iter().chain(SETTINGS.iter()).chain(NEAR_WORDS.iter()).chain(TIMES.iter()) {
        l.iter().for_each(|s| add(s));
    }
    v.remove("");
    let mut out: Vec<String> = v.into_iter().collect();
    out.sort();
    out
}

// ------------------------------------------------------------ data

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Split {
    Train,
    Dev,
    Test,
    DevCombo,
    TestCombo,
}

/// Concept pairs never seen together in training: a plan holding one goes
/// to the novel-combination splits.
const HELD_PAIRS: [(u8, u8); 4] = [(K_LOG, K_FOX), (K_SAILBOAT, K_PINE), (K_LAMP, K_BELL), (K_WINDOW, K_DOOR)];

/// SHA-256 of the canonical plan bytes decides the split, so every
/// caption of one plan lands in the same split.
pub(crate) fn split_of(p: &Plan) -> Split {
    let d = Sha256::digest(p.bytes());
    let bucket = u16::from_be_bytes([d[0], d[1]]) % 100;
    let combo = HELD_PAIRS.iter().any(|&(a, b)| p.has(a) && p.has(b));
    match (combo, bucket) {
        (true, 0..50) => Split::DevCombo,
        (true, _) => Split::TestCombo,
        (false, 0..80) => Split::Train,
        (false, 80..90) => Split::Dev,
        _ => Split::Test,
    }
}

#[derive(Clone)]
pub(crate) struct Example {
    pub text: String,
    pub plan: Plan,
    pub style: Style,
}

pub(crate) struct Data {
    pub train: Vec<Example>,
    pub dev: Vec<Example>,
    pub test: Vec<Example>,
    pub dev_combo: Vec<Example>,
    pub test_combo: Vec<Example>,
    pub plans: usize,
}

pub(crate) fn generate(plans: usize, paraphrases: usize, seed: u64) -> Data {
    let mut r = Rng::new(seed);
    let mut seen = HashSet::new();
    let mut d = Data { train: vec![], dev: vec![], test: vec![], dev_combo: vec![], test_combo: vec![], plans: 0 };
    let mut attempts = 0;
    while d.plans < plans && attempts < plans * 50 {
        attempts += 1;
        let Some(p) = sample_plan(&mut r) else { continue };
        if !seen.insert(p.bytes()) {
            continue;
        }
        d.plans += 1;
        let split = split_of(&p);
        let mut texts = HashSet::new();
        let mut out = Vec::new();
        let mut push = |text: Option<String>, style: Style, out: &mut Vec<Example>| {
            if let Some(t) = text
                && texts.insert(t.clone())
            {
                out.push(Example { text: t, plan: p.clone(), style });
            }
        };
        push(render(&p, &mut r, Style::Canonical), Style::Canonical, &mut out);
        for _ in 0..paraphrases {
            push(render(&p, &mut r, Style::Paraphrase), Style::Paraphrase, &mut out);
        }
        if split != Split::Train {
            push(render(&p, &mut r, Style::Novel), Style::Novel, &mut out);
        }
        match split {
            Split::Train => d.train.extend(out),
            Split::Dev => d.dev.extend(out),
            Split::Test => d.test.extend(out),
            Split::DevCombo => d.dev_combo.extend(out),
            Split::TestCombo => d.test_combo.extend(out),
        }
    }
    d
}

// ------------------------------------------------------------ metrics

#[derive(Default, Clone)]
pub(crate) struct Score {
    n: usize,
    exact: usize,
    kit: usize,
    gallery: usize,
    time: usize,
    tp: usize,
    fp: usize,
    fn_: usize,
    all_subjects: usize,
    matched: usize,
    count: usize,
    rel: usize,
    near: usize,
    legal: usize,
}

impl Score {
    pub fn add(&mut self, truth: &Plan, pred: &Plan) {
        self.n += 1;
        self.exact += usize::from(truth == pred);
        self.kit += usize::from(truth.kit == pred.kit);
        self.gallery += usize::from(truth.gallery == pred.gallery);
        self.time += usize::from(truth.time == pred.time);
        self.legal += usize::from(legal(pred).is_ok());
        let mut missing = 0;
        for t in &truth.ents {
            match pred.ents.iter().find(|p| p.concept == t.concept) {
                Some(p) => {
                    self.tp += 1;
                    self.matched += 1;
                    self.count += usize::from(p.count == t.count);
                    self.rel += usize::from(p.rel == t.rel && p.target == t.target);
                    self.near += usize::from(p.near == t.near);
                }
                None => missing += 1,
            }
        }
        self.fn_ += missing;
        self.fp += pred.ents.iter().filter(|p| !truth.has(p.concept)).count();
        self.all_subjects += usize::from(missing == 0);
    }

    fn pct(a: usize, b: usize) -> String {
        if b == 0 { "-".into() } else { format!("{:.1}", 100.0 * a as f64 / b as f64) }
    }

    pub const HEADER: &str = "| set | planner | n | exact | kit | gallery | time | subject F1 | all subjects | recall | count | relation | near | legal |\n| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |";

    pub fn row(&self, set: &str, who: &str) -> String {
        let f1 = 2 * self.tp;
        format!(
            "| {set} | {who} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            self.n,
            Self::pct(self.exact, self.n),
            Self::pct(self.kit, self.n),
            Self::pct(self.gallery, self.n),
            Self::pct(self.time, self.n),
            Self::pct(f1, f1 + self.fp + self.fn_),
            Self::pct(self.all_subjects, self.n),
            Self::pct(self.tp, self.tp + self.fn_),
            Self::pct(self.count, self.matched),
            Self::pct(self.rel, self.matched),
            Self::pct(self.near, self.matched),
            Self::pct(self.legal, self.n),
        )
    }
}

// ------------------------------------------------------------ the verb

fn flag(args: &[String], name: &str) -> Option<String> {
    crate::flag(args, name)
}

fn num<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    flag(args, name).map_or(Ok(default), |v| v.parse().map_err(|_| format!("{name}: bad value {v}")))
}

fn say(report: &mut String, s: String) {
    eprintln!("{s}");
    report.push_str(&s);
    report.push('\n');
}

/// The planners scored on one set.
struct Planners<'a> {
    feat: &'a Featurizer,
    net: &'a Net,
    int8: &'a IntNet,
    tern: Option<(&'a Net, &'a IntNet)>,
    threads: usize,
    layout: Layout,
}

impl Planners<'_> {
    fn predict(&self, texts: &[&str]) -> Vec<(String, Vec<Plan>)> {
        let inputs: Vec<Vec<u32>> =
            texts.iter().map(|t| self.feat.feats(t).into_iter().map(|f| f.0).collect()).collect();
        let layout = self.layout;
        let float = |v: Vec<Vec<f32>>| -> Vec<Plan> {
            v.into_iter().map(|l| decode(&l.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), layout)).collect()
        };
        let mut out = vec![
            ("keyword planner (baseline)".to_string(), texts.iter().map(|t| canonical(&keyword_parse(t))).collect()),
            ("model f32".to_string(), float(self.net.logits(&inputs, Quant::Float, self.threads))),
            ("model int8 (integer path)".to_string(), inputs.iter().map(|f| decode(&self.int8.logits(f), layout)).collect()),
        ];
        if let Some((tnet, tint)) = self.tern {
            out.push(("model ternary QAT (f32 sim)".to_string(), float(tnet.logits(&inputs, Quant::Ternary, self.threads))));
            out.push((
                "model ternary (integer path)".to_string(),
                inputs.iter().map(|f| decode(&tint.logits(f), layout)).collect(),
            ));
        }
        out
    }

    fn table(&self, sets: &[(&str, &[Example])]) -> String {
        let mut s = String::new();
        for (name, ex) in sets {
            for (sname, st) in [("canonical", Style::Canonical), ("paraphrase", Style::Paraphrase), ("novel word", Style::Novel)] {
                let g: Vec<&Example> = ex.iter().filter(|e| e.style == st).collect();
                if g.is_empty() {
                    continue;
                }
                let texts: Vec<&str> = g.iter().map(|e| e.text.as_str()).collect();
                for (who, preds) in self.predict(&texts) {
                    let mut sc = Score::default();
                    for (e, p) in g.iter().zip(&preds) {
                        sc.add(&e.plan, p);
                    }
                    s.push_str(&sc.row(&format!("{name} {sname}"), &who));
                    s.push('\n');
                }
            }
        }
        s
    }
}

fn samples(feat: &Featurizer, ex: &[Example], layout: Layout) -> Vec<Sample> {
    ex.iter().map(|e| Sample { feats: feat.feats(&e.text), heads: heads(&e.plan, layout) }).collect()
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let start = Instant::now();
    let plans: usize = num(args, "--plans", 40_000)?;
    let paraphrases: usize = num(args, "--paraphrases", 4)?;
    let data_seed: u64 = num(args, "--data-seed", 1)?;
    let seed: u64 = num(args, "--seed", 1)?;
    let buckets: u32 = num(args, "--buckets", 4096)?;
    let dim: usize = num(args, "--dim", 64)?;
    let hidden: usize = num(args, "--hidden", 256)?;
    let epochs: usize = num(args, "--epochs", 8)?;
    let tern_epochs: usize = num(args, "--ternary-epochs", 4)?;
    let batch: usize = num(args, "--batch", 128)?;
    let lr: f32 = num(args, "--lr", 0.002)?;
    let threads: usize = num(args, "--threads", 8)?;
    let dropout: f64 = num(args, "--word-dropout", 0.25)?;
    let trigrams = args.iter().any(|a| a == "--trigrams");
    let layout = match flag(args, "--heads").as_deref() {
        None | Some("concepts") => Layout::Concepts,
        Some("slots") => Layout::Slots,
        Some(x) => return Err(format!("--heads {x}: expected slots or concepts")),
    };
    let final_test = args.iter().any(|a| a == "--final-test");
    let relation_study = args.iter().any(|a| a == "--relation-study");
    let no_pair_rel = args.iter().any(|a| a == "--no-pair-rel");
    let pair_rel_flag = args.iter().any(|a| a == "--pair-rel") || (relation_study && !no_pair_rel);
    let pair_epochs: usize = num(args, "--pair-epochs", 4)?;
    let export_pkg = flag(args, "--export-pkg");
    if relation_study && final_test {
        return Err("--relation-study is development-only and cannot run with --final-test".into());
    }
    if threads > 16 {
        return Err("--threads is capped at 16 on this machine".into());
    }
    let mut report = String::new();
    say(&mut report, format!("planner {}", args[1..].join(" ")));

    // Word-to-concept table.
    let mut classes = HashMap::new();
    if let Some(dir) = flag(args, "--wordnet") {
        let wn = wordnet::WordNet::load(Path::new(&dir))?;
        say(&mut report, format!("WordNet: {} files, SHA-256 {}", wn.files, wn.digest));
        for w in vocabulary() {
            if let Some(c) = wn.class_of(&w) {
                classes.insert(w, c);
            }
        }
        let probe = flag(args, "--probe").unwrap_or_default();
        for w in NOVEL.iter().map(|n| n.1).chain(probe.split(',').filter(|w| !w.is_empty())) {
            say(&mut report, format!("  {}", wn.explain(w)));
        }
        let mut wrong = Vec::new();
        for (c, forms) in FORMS.iter().enumerate() {
            for (s, _) in forms.iter() {
                if !s.contains(' ') && classes.get(*s).is_some_and(|&k| usize::from(k) != c) && !AMBIGUOUS.contains(s) {
                    wrong.push(format!("{s}->{}", NAMES[usize::from(classes[*s])]));
                }
            }
        }
        say(
            &mut report,
            format!(
                "  caption vocabulary mapped: {} words; forms mapped to another concept: {}",
                classes.len(),
                if wrong.is_empty() { "none".into() } else { wrong.join(" ") }
            ),
        );
        if args.iter().any(|a| a == "--table-size") {
            let (n, per) = wn.table_size();
            say(&mut report, format!("  single-word noun lemmas with a concept: {n} (per concept {per:?})"));
        }
    }
    let novel_mapped = NOVEL.iter().filter(|n| classes.get(n.1) == Some(&n.0)).count();
    let feat = Featurizer { buckets, classes, trigrams };

    let data = generate(plans, paraphrases, data_seed);
    let train_text: HashSet<&str> = data.train.iter().map(|e| e.text.as_str()).collect();
    let relation_sets = [("dev", data.dev.as_slice()), ("dev-combo", data.dev_combo.as_slice())];
    if relation_study {
        relations::ensure_caption_isolation(&train_text, &relation_sets)?;
    }
    let leaks = data.dev.iter().chain(&data.test).filter(|e| train_text.contains(e.text.as_str())).count();
    say(
        &mut report,
        format!(
            "data: {} plans (seed {data_seed}), captions train {} dev {} test {} dev-combo {} test-combo {}; dev or test captions also in train: {leaks}",
            data.plans,
            data.train.len(),
            data.dev.len(),
            data.test.len(),
            data.dev_combo.len(),
            data.test_combo.len()
        ),
    );
    say(&mut report, format!("novel words resolved by the word-to-concept table: {novel_mapped} of {}", NOVEL.len()));
    if let Some(n) = flag(args, "--show") {
        let n: usize = n.parse().map_err(|_| "--show")?;
        for e in data.train.iter().take(n) {
            say(&mut report, format!("  {:<60} {}", e.text, e.plan.describe()));
        }
    }
    let train = samples(&feat, &data.train, layout);
    let outputs = layout.outputs();
    let nfeat = train.iter().map(|s| s.feats.len()).sum::<usize>() as f64 / train.len().max(1) as f64;
    let wide = !args.iter().any(|a| a == "--no-wide");
    let mix = args.iter().any(|a| a == "--votes-mix");
    let sum = args.iter().any(|a| a == "--votes-sum");
    let votes: Vec<(usize, usize)> = if mix || sum || args.iter().any(|a| a == "--votes") {
        if layout != Layout::Concepts {
            return Err("--votes needs --heads concepts".into());
        }
        (0..NCON as u8).map(|c| (layout.base(0, c), layout.base(0, c) + 1)).collect()
    } else {
        Vec::new()
    };
    let mut net = Net::new(buckets as usize, dim, hidden, outputs, Extras { wide, votes: votes.clone(), mix, sum }, seed);
    say(
        &mut report,
        format!(
            "model: {buckets} buckets x {dim}, MLP {dim}-{hidden}-{hidden}, {layout:?} heads, {outputs} logits, wide path {wide}, presence votes {}{}, {} parameters; {nfeat:.1} features per caption; seed {seed}, {threads} threads",
            !votes.is_empty(),
            match (mix, sum) {
                (true, _) => " (max, added to the MLP)",
                (_, true) => " (sum)",
                _ => " (max)",
            },
            net.params()
        ),
    );
    let cfg = TrainCfg { epochs, batch, lr, threads, seed, dropout, quant: Quant::Float };
    let t0 = Instant::now();
    net.train(&train, &cfg, |e, l| eprintln!("  epoch {e}: loss {l:.4} ({:.0}s)", t0.elapsed().as_secs_f64()));
    say(&mut report, format!("trained f32 in {:.0}s", t0.elapsed().as_secs_f64()));
    let calib: Vec<Vec<u32>> =
        train.iter().step_by((train.len() / 4096).max(1)).map(|s| s.feats.iter().map(|f| f.0).collect()).collect();
    let int8 = IntNet::new(&net, Quant::Int8, &calib);
    let tern = if tern_epochs > 0 {
        let mut tnet = net.clone();
        let tcfg = TrainCfg { epochs: tern_epochs, lr: lr * 0.5, quant: Quant::Ternary, ..cfg };
        let t1 = Instant::now();
        tnet.train(&train, &tcfg, |e, l| eprintln!("  ternary epoch {e}: loss {l:.4}"));
        say(&mut report, format!("ternary QAT {tern_epochs} epochs in {:.0}s", t1.elapsed().as_secs_f64()));
        let tint = IntNet::new(&tnet, Quant::Ternary, &calib);
        Some((tnet, tint))
    } else {
        None
    };
    let pl = Planners { feat: &feat, net: &net, int8: &int8, tern: tern.as_ref().map(|t| (&t.0, &t.1)), threads, layout };

    // The composer's eight captions.
    say(&mut report, "\nComposer captions right (of 8):".into());
    for (who, preds) in pl.predict(&CAPTIONS) {
        let ok = CAPTIONS.iter().zip(&preds).filter(|(c, p)| canonical(&keyword_parse(c)) == **p).count();
        let recs =
            CAPTIONS.iter().zip(&preds).filter(|(c, p)| record(&to_keyword(p)) == record(&keyword_parse(c))).count();
        let wrong: Vec<String> = CAPTIONS
            .iter()
            .zip(&preds)
            .filter(|(c, p)| canonical(&keyword_parse(c)) != **p)
            .map(|(c, p)| format!("{c} -> {}", p.describe()))
            .collect();
        say(&mut report, format!("  {who}: {ok}/8 plans, {recs}/8 composer records byte for byte"));
        for w in wrong {
            say(&mut report, format!("    {w}"));
        }
    }

    if let Some(n) = flag(args, "--errors") {
        let n: usize = n.parse().map_err(|_| "--errors")?;
        for (name, set) in [("dev", &data.dev), ("dev-combo", &data.dev_combo)] {
            let ex: Vec<&Example> = set.iter().filter(|e| e.style == Style::Paraphrase).collect();
            let texts: Vec<&str> = ex.iter().map(|e| e.text.as_str()).collect();
            let preds = &pl.predict(&texts)[1].1;
            say(&mut report, format!("\nFirst {n} f32 errors on {name} paraphrases:"));
            for (e, p) in ex.iter().zip(preds).filter(|(e, p)| e.plan != **p).take(n) {
                say(&mut report, format!("  {}\n    want {}\n    got  {}", e.text, e.plan.describe(), p.describe()));
            }
        }
    }
    let pair_scorer = if pair_rel_flag || export_pkg.is_some() {
        let t_pr = Instant::now();
        let pr = pair_rel::train_pair_scorer(&data.train, &feat, &int8, layout, seed, pair_epochs);
        say(
            &mut report,
            format!(
                "trained integer pairwise relation scorer ({} B, {pair_epochs} epochs) in {:.1}s",
                pr.payload_bytes(),
                t_pr.elapsed().as_secs_f64()
            ),
        );
        Some(pr)
    } else {
        None
    };

    let table = pl.table(&[("dev", &data.dev), ("dev-combo", &data.dev_combo)]);
    say(&mut report, format!("\nDev results (percent):\n{}\n{table}", Score::HEADER));
    if relation_study {
        say(
            &mut report,
            relations::study(&pl, &relation_sets, pair_scorer.as_ref()),
        );
    }
    if final_test {
        let table = pl.table(&[("test", &data.test), ("test-combo", &data.test_combo)]);
        say(&mut report, format!("Test results, run once (percent):\n{}\n{table}", Score::HEADER));
    }

    // Sizes against the issue's budgets.
    for (name, q) in [("int8", Some(&int8)), ("ternary", tern.as_ref().map(|t| &t.1))] {
        let Some(q) = q else { continue };
        let storage = q.storage_report();
        let (adds, macs) = q.macs(nfeat.round() as usize);
        let wram = 2 * dim + 2 * hidden + 4 * outputs + 2 * 64;
        let nz = q.l1.nonzero() + q.l2.nonzero() + q.lh.nonzero() + q.ls.nonzero();
        say(
            &mut report,
            format!(
                "{name}: {storage}, about {adds} bucket adds and {macs} dense weights ({nz} nonzero) per caption, proposed activation budget {wram} B"
            ),
        );
    }
    if let Some(pkg_dir) = export_pkg {
        let pkg_path = Path::new(&pkg_dir);
        // Optimizer updates of the f32 run the exported int8 net is quantized from:
        // one per batch, as counted by `Net::train`.
        let updates = (train.len().div_ceil(batch) * epochs) as u64;
        let manifest_path = export_planner_pkg(
            pkg_path,
            &int8,
            pair_scorer.as_ref(),
            buckets as usize,
            seed,
            updates,
            &train_corpus_sha256(&data.train),
        )?;
        let verified = crate::model_pkg::check_package(&manifest_path)?;
        say(
            &mut report,
            format!(
                "exported t4s-pkg-v1 ({}, {} tensors, {} B, sha256={}) to {}",
                verified.manifest.family.as_str(),
                verified.manifest.tensors.len(),
                verified.total_tensor_bytes,
                verified.manifest_sha256,
                manifest_path.display()
            ),
        );
    }
    if let Some(dir) = flag(args, "--out") {
        let dir = Path::new(&dir);
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut manifest = String::new();
        for (q, net) in [("int8", Some(&int8)), ("ternary", tern.as_ref().map(|t| &t.1))] {
            let Some(net) = net else { continue };
            for (name, bytes) in net.tensors() {
                let file = format!("{q}.{name}");
                writeln!(manifest, "{file}\t{}\t{}", bytes.len(), crate::ckpt::sha256_hex(&bytes)).unwrap();
                std::fs::write(dir.join(&file), bytes).map_err(|e| e.to_string())?;
            }
        }
        if let Some(pr) = pair_scorer.as_ref() {
            for (name, bytes) in pr.tensors() {
                writeln!(manifest, "{name}\t{}\t{}", bytes.len(), crate::ckpt::sha256_hex(&bytes)).unwrap();
                std::fs::write(dir.join(&name), bytes).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(dir.join("manifest.tsv"), &manifest).map_err(|e| e.to_string())?;
        say(&mut report, format!("wrote tensors and manifest.tsv to {}", dir.display()));
        std::fs::write(dir.join("report.md"), &report).map_err(|e| e.to_string())?;
    }
    say(&mut report, format!("total {:.0}s", start.elapsed().as_secs_f64()));
    Ok(format!("planner: {} report lines", report.lines().count()))
}

/// Sealed set bound to exported `picture-planner` packages. The binding names the
/// held-out file for this family; it does not claim the package was scored on it
/// (`eval_sealed_sha256` stays `none`).
const PLANNER_SEALED_PATH: &str = "test/sealed/painter-captions-v1.tsv";
const PLANNER_SEALED_SHA256: &str = "0b954e7d353d77f13a000ff7479701b802526b4965ac064a61ccfc58fa26a51d";

/// Deterministic bytes for the generated training captions, in generation order:
/// a tag, a `u64` LE example count, then per example a `u32` LE length and the
/// caption text, a `u32` LE length and `Plan::bytes`, and one style byte.
fn train_corpus_bytes(train: &[Example]) -> Vec<u8> {
    let mut out = b"t4s-planner-train-corpus-v1\0".to_vec();
    out.extend_from_slice(&(train.len() as u64).to_le_bytes());
    for e in train {
        out.extend_from_slice(&(e.text.len() as u32).to_le_bytes());
        out.extend_from_slice(e.text.as_bytes());
        let plan = e.plan.bytes();
        out.extend_from_slice(&(plan.len() as u32).to_le_bytes());
        out.extend_from_slice(&plan);
        out.push(match e.style {
            Style::Canonical => 0,
            Style::Paraphrase => 1,
            Style::Novel => 2,
        });
    }
    out
}

/// SHA-256 of the training captions the planner and its pair scorer were fitted on.
fn train_corpus_sha256(train: &[Example]) -> String {
    crate::model_pkg::sha256_hex(&train_corpus_bytes(train))
}

fn export_planner_pkg(
    dir: &Path,
    int8: &IntNet,
    pair_rel: Option<&pair_rel::IntPairRel>,
    buckets: usize,
    seed: u64,
    updates: u64,
    corpus_sha256: &str,
) -> Result<std::path::PathBuf, String> {
    use crate::model_pkg::{
        CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
        SealedBinding, TensorFormat, TensorSpec, sha256_hex,
    };

    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let mut tensors = Vec::new();
    let mut layers = Vec::new();

    let mut add_tensor = |name: &str,
                          format: TensorFormat,
                          shape: Vec<usize>,
                          bytes: &[u8]|
     -> Result<(), String> {
        let rel = format!("{name}.bin");
        std::fs::write(dir.join(&rel), bytes)
            .map_err(|e| format!("write {rel}: {e}"))?;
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

    let row_scale_bytes = |mults: &[i64], accum_bound: u64| -> Vec<u8> {
        let max_num = (i32::MAX as u64 / accum_bound.max(1))
            .min(u64::from(u16::MAX))
            .max(1);
        let mut out = Vec::with_capacity(mults.len() * 3);
        for &m in mults {
            let mag = m.unsigned_abs().max(1);
            let mut shift = 0u8;
            let mut val = mag;
            while val > max_num && shift < 24 {
                val >>= 1;
                shift += 1;
            }
            let num = (val.min(max_num) as u16).max(1);
            out.extend_from_slice(&num.to_le_bytes());
            out.push(shift);
        }
        out
    };

    let emb_bytes: Vec<u8> = int8.e.iter().map(|&v| v as u8).collect();
    add_tensor("emb", TensorFormat::I8, vec![buckets, int8.d], &emb_bytes)?;
    layers.push(LayerSpec {
        index: layers.len(),
        op: LayerOp::Embed,
        rows: buckets,
        cols: int8.d,
        format: TensorFormat::I8,
        shift: 0,
        accum_bound: 127 * 32,
        tensor_name: "emb".into(),
        scale_tensor: None,
    });

    for (wname, sname, layer, op) in [
        ("l1_w", "l1_s", &int8.l1, LayerOp::I8Proj),
        ("l2_w", "l2_s", &int8.l2, LayerOp::I8Proj),
        ("head_w", "head_s", &int8.lh, LayerOp::HeadI8),
    ] {
        let rows = layer.bias.len();
        let cols = layer.cols;
        let accum_bound = (cols as u64) * 127 * 127;
        let wbytes: Vec<u8> = layer.w.iter().map(|&v| v as u8).collect();
        let sbytes = row_scale_bytes(&layer.mult, accum_bound);
        add_tensor(wname, TensorFormat::I8, vec![rows, cols], &wbytes)?;
        add_tensor(sname, TensorFormat::RowScaleU16U8, vec![rows], &sbytes)?;
        layers.push(LayerSpec {
            index: layers.len(),
            op,
            rows,
            cols,
            format: TensorFormat::I8,
            shift: 8,
            accum_bound,
            tensor_name: wname.into(),
            scale_tensor: Some(sname.into()),
        });
    }

    if let Some(pr) = pair_rel {
        let accum_bound = (pair_rel::PAIR_BUCKETS as u64) * 127;
        let sp_bytes: Vec<u8> = pr.w_sparse.iter().map(|&v| v as u8).collect();
        let pr_scales = row_scale_bytes(&pr.mult, accum_bound);
        add_tensor(
            "pair_rel_w",
            TensorFormat::I8,
            vec![5, pair_rel::PAIR_BUCKETS],
            &sp_bytes,
        )?;
        add_tensor("pair_rel_s", TensorFormat::RowScaleU16U8, vec![5], &pr_scales)?;
        layers.push(LayerSpec {
            index: layers.len(),
            op: LayerOp::TableLookup,
            rows: 5,
            cols: pair_rel::PAIR_BUCKETS,
            format: TensorFormat::I8,
            shift: 8,
            accum_bound,
            tensor_name: "pair_rel_w".into(),
            scale_tensor: Some("pair_rel_s".into()),
        });
    }

    let manifest = PackageManifest {
        family: ModelFamily::PicturePlanner,
        name: "fast-picture-planner-v1".into(),
        rounding: RoundingRule::HalfUpCarry,
        act_frac_bits: 7,
        logit_frac_bits: 8,
        accum_bits: 32,
        symbol_set_name: "scene-composer-concepts-23".into(),
        symbol_set_size: NCON,
        symbol_set_sha256: sha256_hex(NAMES.join("\n").as_bytes()),
        emit_mode: EmitMode::RomPack,
        recipe: "planner-int8-pairwise-v1".into(),
        seed,
        trainer_rev: option_env!("T4S_GIT_REV").unwrap_or("dev").into(),
        backend: "cpu".into(),
        optimizer: "adam".into(),
        schedule: "cosine".into(),
        updates,
        parent_sha256: None,
        corpus_source: "scene-composer-grammar".into(),
        corpus_rev: "v1".into(),
        corpus_license: "Apache-2.0".into(),
        corpus_role: CorpusRole::Synthetic,
        corpus_split_rule: "plan-sha256-held-pairs".into(),
        corpus_sha256: corpus_sha256.to_string(),
        teacher_spec: "none".into(),
        judge_rubric: "none".into(),
        eval_dev_summary: "dev-relation-study".into(),
        eval_sealed_sha256: None,
        sealed: vec![SealedBinding {
            path: PLANNER_SEALED_PATH.into(),
            sha256: PLANNER_SEALED_SHA256.into(),
        }],
        corpus_docs: Vec::new(),
        layers,
        tensors,
    };
    let manifest_path = dir.join("manifest.t4s");
    std::fs::write(&manifest_path, manifest.render())
        .map_err(|e| format!("write manifest: {e}"))?;
    Ok(manifest_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_matches_the_files_for_each_quantization() {
        let dir = std::env::temp_dir().join(format!("t4s-planner-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let flags = "planner --plans 32 --epochs 1 --ternary-epochs 1 --threads 1 --buckets 32 --dim 7 --hidden 5 --votes --out";
        let mut args: Vec<String> = flags.split_whitespace().map(String::from).collect();
        args.push(dir.to_str().unwrap().to_string());
        run(&args).unwrap();
        let report = std::fs::read_to_string(dir.join("report.md")).unwrap();
        let manifest = std::fs::read_to_string(dir.join("manifest.tsv")).unwrap();
        for q in ["int8", "ternary"] {
            let mut bytes = 0;
            for row in manifest.lines().filter(|r| r.starts_with(&format!("{q}."))) {
                let mut fields = row.split('\t');
                let file = dir.join(fields.next().unwrap());
                let len = std::fs::metadata(file).unwrap().len();
                assert_eq!(len, fields.next().unwrap().parse::<u64>().unwrap());
                bytes += len;
            }
            let line = report.lines().find(|s| s.starts_with(&format!("{q}:"))).unwrap();
            assert!(bytes > 0 && line.contains(&format!("unpacked tensor payload {bytes} B ")));
            assert_eq!(line.contains("row-packed"), q == "ternary");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn composer_captions_are_legal_plans_and_records_round_trip() {
        for c in CAPTIONS {
            let k = keyword_parse(c);
            let p = canonical(&k);
            legal(&p).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert_eq!(record(&to_keyword(&p)), record(&k), "{c}");
            assert_eq!(record(&k).len(), 108);
        }
        // composer.rs planner_reads_every_caption, on the copied parser.
        let p = keyword_parse("A BELL IN A MUSEUM CASE");
        assert!(p.gallery && p.kit == 2 && p.rels == vec![(0, R_IN, 1)]);
        let p = keyword_parse("TWO BOATS AND A PINE ON THE COAST");
        assert_eq!(p.items, vec![(K_BOAT, 2), (K_PINE, 1)]);
    }

    #[test]
    fn generator_is_deterministic_and_legal() {
        let a = generate(300, 3, 5);
        let b = generate(300, 3, 5);
        let texts =
            |d: &Data| d.train.iter().chain(&d.dev).map(|e| (e.text.clone(), e.plan.bytes())).collect::<Vec<_>>();
        assert_eq!(texts(&a), texts(&b));
        assert_ne!(texts(&a), texts(&generate(300, 3, 6)));
        for e in a.train.iter().chain(&a.dev).chain(&a.test).chain(&a.dev_combo) {
            legal(&e.plan).unwrap();
            assert!(e.text.split(' ').count() <= MAX_WORDS);
            assert!(e.text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' '), "{}", e.text);
        }
    }

    #[test]
    fn splits_follow_the_plan_hash() {
        let d = generate(600, 3, 2);
        let train: HashSet<Vec<u8>> = d.train.iter().map(|e| e.plan.bytes()).collect();
        for e in d.dev.iter().chain(&d.test).chain(&d.dev_combo).chain(&d.test_combo) {
            assert!(!train.contains(&e.plan.bytes()), "a plan crossed splits");
            assert_eq!(split_of(&e.plan), split_of(&e.plan.clone()));
        }
        for e in &d.train {
            assert_eq!(split_of(&e.plan), Split::Train);
            assert!(!HELD_PAIRS.iter().any(|&(a, b)| e.plan.has(a) && e.plan.has(b)));
            assert!(!NOVEL.iter().any(|n| e.text.split(' ').any(|w| w == n.1 || w == n.2)), "{}", e.text);
        }
    }

    #[test]
    fn every_decode_is_legal() {
        let mut r = Rng::new(11);
        for layout in [Layout::Slots, Layout::Concepts] {
            for _ in 0..5000 {
                let o: Vec<f64> = (0..layout.outputs()).map(|_| r.unit() * 8.0 - 4.0).collect();
                let p = decode(&o, layout);
                legal(&p).unwrap_or_else(|e| panic!("{layout:?} {e}: {}", p.describe()));
            }
        }
    }

    #[test]
    fn heads_decode_their_own_plan() {
        // Logits that put +10 on every target decode back to the plan.
        let d = generate(400, 1, 3);
        for layout in [Layout::Slots, Layout::Concepts] {
            for e in d.train.iter().take(400) {
                let mut o = vec![0f64; layout.outputs()];
                for h in heads(&e.plan, layout) {
                    assert!(h.mask >> h.target & 1 == 1);
                    o[usize::from(h.off) + usize::from(h.target)] = 10.0;
                }
                assert_eq!(decode(&o, layout), e.plan, "{layout:?} {}", e.text);
            }
        }
    }

    #[test]
    fn keyword_planner_reads_canonical_captions() {
        let mut r = Rng::new(4);
        let (mut ok, mut n) = (0, 0);
        for _ in 0..600 {
            let Some(p) = sample_plan(&mut r) else { continue };
            let Some(t) = render(&p, &mut r, Style::Canonical) else { continue };
            // Only captions whose every word the keyword lexicon knows.
            if !t.split(' ').all(|w| lookup(w).is_some()) {
                continue;
            }
            n += 1;
            ok += usize::from(canonical(&keyword_parse(&t)) == p);
        }
        assert!(n >= 100 && ok * 20 >= n * 19, "keyword planner read {ok} of {n} canonical captions");
    }

    #[test]
    fn features_are_stable() {
        let f = Featurizer { buckets: 4096, classes: HashMap::from([("TORTOISE".to_string(), K_TURTLE)]), trigrams: false };
        let a = f.feats("A TORTOISE ON A LOG AT DUSK");
        assert_eq!(a, f.feats("A TORTOISE ON A LOG AT DUSK"));
        assert!(a.iter().any(|x| x.1 == 0), "the mapped word's raw features carry its dropout group");
        assert!(a.iter().any(|x| x.0 == fnv(b'C', &["#8"]) % 4096));
        assert_eq!(fnv(b'U', &["LOG"]), fnv(b'U', &["LOG"]));
    }

    #[test]
    fn relation_study_runs_pairwise_scorer_and_exports_valid_pkg() {
        let dir = std::env::temp_dir().join(format!("t4s-planner-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let out_dir = dir.join("out");
        let pkg_dir = dir.join("pkg");
        let mut args: Vec<String> = "planner --plans 160 --paraphrases 2 --epochs 1 --ternary-epochs 0 --pair-epochs 2 --threads 1 --buckets 64 --dim 8 --hidden 8 --votes --relation-study"
            .split_whitespace()
            .map(String::from)
            .collect();
        args.extend([
            "--out".into(),
            out_dir.to_str().unwrap().into(),
            "--export-pkg".into(),
            pkg_dir.to_str().unwrap().into(),
        ]);
        run(&args).unwrap();
        let report = std::fs::read_to_string(out_dir.join("report.md")).unwrap();
        assert!(report.contains("int8 pairwise+constrained"));
        assert!(report.contains("Pairwise relation scorer payload: 2680 B"));
        assert!(report.contains("exported t4s-pkg-v1 (picture-planner"));
        let verified = crate::model_pkg::check_package(&pkg_dir.join("manifest.t4s")).unwrap();
        assert_eq!(
            verified.manifest.family,
            crate::model_pkg::ModelFamily::PicturePlanner
        );
        // The manifest binds the captions actually generated for this run (data seed 1)
        // and counts optimizer updates, not epochs.
        let data = generate(160, 2, 1);
        assert_eq!(verified.manifest.corpus_sha256, train_corpus_sha256(&data.train));
        assert_eq!(verified.manifest.updates, data.train.len().div_ceil(128) as u64);
        assert_eq!(verified.manifest.eval_sealed_sha256, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn train_corpus_digest_follows_the_generated_captions() {
        let a = generate(120, 2, 5);
        assert_eq!(train_corpus_sha256(&a.train), train_corpus_sha256(&generate(120, 2, 5).train));
        assert_ne!(train_corpus_sha256(&a.train), train_corpus_sha256(&generate(120, 2, 6).train));
        // Dropping one caption or changing one byte of text changes the digest.
        assert_ne!(train_corpus_sha256(&a.train), train_corpus_sha256(&a.train[1..]));
        let mut bytes = train_corpus_bytes(&a.train[..1]);
        assert_eq!(&bytes[..28], b"t4s-planner-train-corpus-v1\0");
        assert_eq!(bytes[28..36], 1u64.to_le_bytes());
        assert_eq!(bytes[36..40], (a.train[0].text.len() as u32).to_le_bytes());
        let before = crate::model_pkg::sha256_hex(&bytes);
        bytes[40] ^= 1;
        assert_ne!(before, crate::model_pkg::sha256_hex(&bytes));
    }

    #[test]
    fn sealed_binding_digest_matches_the_file_in_the_repository() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(PLANNER_SEALED_PATH);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(crate::model_pkg::sha256_hex(&bytes), PLANNER_SEALED_SHA256);
    }
}
