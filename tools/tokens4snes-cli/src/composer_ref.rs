//! Integer reference for the cartridge composer. Same seed, same order and
//! the same packed tables as the 65816 code in examples/scene_composer, so
//! every step's state hash and the final tilemaps, palettes and sprite
//! table can be compared byte for byte.
use super::art::{self, E, FLOOR, G_FLOOR, G_LAND, G_SKY, G_WALL, G_WATER, LAND, WALL, WATER};
use super::kit::{CartKit, COAST, HORIZONS, INTERIOR, POND};

pub(crate) const NONE: u16 = 0xffff;
pub(crate) const MAX_OBJ: usize = 8;
pub(crate) const MAX_DET: usize = 8;
pub(crate) const STATE_BYTES: usize = 0x344;

// Relations.
pub(crate) const R_ON: u8 = 1;
pub(crate) const R_BY: u8 = 2;
pub(crate) const R_IN: u8 = 3;
pub(crate) const R_UNDER: u8 = 4;
pub(crate) const R_NEARWATER: u8 = 5;

// Lexicon codes. Concepts are 0..=22 (art::K_*).
pub(crate) const W_STOP: u8 = 0x80;
pub(crate) const W_DAY: u8 = 0x90;
pub(crate) const W_DUSK: u8 = 0x91;
pub(crate) const W_NIGHT: u8 = 0x92;
pub(crate) const W_TWO: u8 = 0xa2;
pub(crate) const W_THREE: u8 = 0xa3;
pub(crate) const W_ON: u8 = 0xb1;
pub(crate) const W_BY: u8 = 0xb2;
pub(crate) const W_IN: u8 = 0xb3;
pub(crate) const W_UNDER: u8 = 0xb4;
pub(crate) const W_COAST: u8 = 0xc0;
pub(crate) const W_POND: u8 = 0xc1;
pub(crate) const W_ROOM: u8 = 0xc2;
pub(crate) const W_GALLERY: u8 = 0xc3;
/// A setting word after "by" that means near water.
pub(crate) const W_WATERSIDE: u8 = 0x08;

pub(crate) const LEXICON: &[(&str, u8)] = &[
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
    ("LIGHTHOUSE", art::K_LIGHTHOUSE), ("FERRY", art::K_FERRY), ("PIER", art::K_PIER), ("DOCK", art::K_PIER),
    ("JETTY", art::K_PIER), ("BOAT", art::K_BOAT), ("BOATS", art::K_BOAT), ("ROWBOAT", art::K_BOAT),
    ("SAILBOAT", art::K_SAILBOAT), ("YACHT", art::K_SAILBOAT), ("PINE", art::K_PINE), ("TREE", art::K_PINE),
    ("MOON", art::K_MOON), ("SUN", art::K_SUN), ("TURTLE", art::K_TURTLE), ("LOG", art::K_LOG),
    ("BIRD", art::K_BIRD), ("KINGFISHER", art::K_BIRD), ("WILLOW", art::K_WILLOW), ("KETTLE", art::K_KETTLE),
    ("LAMP", art::K_LAMP), ("TABLE", art::K_TABLE), ("DESK", art::K_TABLE), ("BELL", art::K_BELL),
    ("LANTERN", art::K_LANTERN), ("KEY", art::K_KEY), ("CASE", art::K_CASE), ("VITRINE", art::K_CASE),
    ("CABINET", art::K_CASE), ("WINDOW", art::K_WINDOW), ("DOOR", art::K_DOOR), ("FOX", art::K_FOX),
];

/// Home kit of each concept, in concept order.
pub(crate) const HOME: [u8; 23] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 2];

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

pub(crate) fn seed(caption: usize) -> u16 {
    0x5a22u16.wrapping_add(101 * caption as u16)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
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

pub(crate) fn parse(caption: &str) -> Plan {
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
    if items.iter().any(|it| matches!(it.0, art::K_BELL | art::K_LANTERN | art::K_KEY | art::K_CASE)) {
        gallery = true;
    }
    if time == 0xff {
        time = if usize::from(kit) == INTERIOR && !gallery { 1 } else { 0 };
    }
    if items.iter().any(|it| it.0 == art::K_MOON) {
        time = 2;
    }
    Plan { kit: usize::from(kit), gallery, time, items, rels, srels }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Obj {
    pub key: u8,
    pub subj: u8,
    pub var: u8,
    pub pal: u8,
    pub x: i16,
    pub y: i16,
    pub w: u8,
    pub h: u8,
    pub ground: u8,
    pub embed: u8,
    pub depth: u8,
    pub flags: u8,
    pub voff: u16,
}
pub(crate) const F_BG: u8 = 1;
pub(crate) const F_TILES: u8 = 2;
pub(crate) const F_PROP: u8 = 4;
pub(crate) const F_TC: u8 = 8;

impl Obj {
    pub(crate) fn w(&self) -> i16 {
        i16::from(self.w)
    }
    pub(crate) fn h(&self) -> i16 {
        i16::from(self.h)
    }
    pub(crate) fn cx(&self) -> i16 {
        self.x + self.w() / 2
    }
    pub(crate) fn foot(&self) -> i16 {
        self.y + self.h() - 1
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Det {
    pub det: u8,
    pub pal: u8,
    pub x: i16,
    pub y: i16,
    pub voff: u16,
}

#[derive(Clone, PartialEq)]
pub(crate) struct State {
    pub g: [[u16; 160]; 2],
    pub objs: Vec<Obj>,
    pub dets: Vec<Det>,
    pub blockout: u8,
    pub mats: Vec<u8>,
    pub surf: [[u8; 64]; 3],
}

impl State {
    /// The hashed WRAM image at $3000.
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(STATE_BYTES);
        for layer in &self.g {
            for &m in layer {
                v.extend(m.to_le_bytes());
            }
        }
        for k in 0..MAX_OBJ {
            let o = self.objs.get(k).copied().unwrap_or_default();
            v.extend([o.key, o.subj, o.var, o.pal]);
            v.extend(o.x.to_le_bytes());
            v.extend(o.y.to_le_bytes());
            v.extend([o.w, o.h, o.ground, o.embed, o.depth, o.flags]);
            v.extend(o.voff.to_le_bytes());
        }
        for k in 0..MAX_DET {
            let d = self.dets.get(k).copied().unwrap_or_default();
            v.extend([d.det, d.pal]);
            v.extend(d.x.to_le_bytes());
            v.extend(d.y.to_le_bytes());
            v.extend(d.voff.to_le_bytes());
        }
        v.extend([self.objs.len() as u8, self.dets.len() as u8, self.blockout, 0]);
        assert_eq!(v.len(), STATE_BYTES);
        v
    }
}

pub(crate) fn hash(bytes: &[u8]) -> u16 {
    let mut h = 0u16;
    for w in bytes.chunks(2) {
        h = h.rotate_left(3) ^ u16::from_le_bytes([w[0], w[1]]);
    }
    h
}

pub(crate) fn mix(mut x: u16) -> u16 {
    x ^= x << 7;
    x ^= x >> 9;
    x ^= x << 8;
    x
}

pub(crate) fn rnd(seed: u16, a: u16) -> u16 {
    mix(seed ^ mix(a))
}

// Critic issue kinds.
pub(crate) const I_THIRDS: u8 = 1;
pub(crate) const I_HORIZON: u8 = 2;
pub(crate) const I_GROUND: u8 = 3;
pub(crate) const I_EDGE: u8 = 4;
pub(crate) const I_OVERLAP: u8 = 5;
pub(crate) const I_RELATION: u8 = 6;
pub(crate) const I_SEAM: u8 = 7;
pub(crate) const I_REPEAT: u8 = 8;
pub(crate) const I_BALANCE: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Issue {
    pub kind: u8,
    pub obj: u8,
    pub cell: u16,
    pub pen: u8,
    pub a: u16,
    pub b: u16,
}

/// One step record, the same sixteen bytes the cartridge logs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Step {
    pub kind: u8,
    pub issue: u8,
    pub obj: u8,
    pub kept: u8,
    pub before: u8,
    pub after: u8,
    pub hash: u16,
    pub placements: u16,
    pub backtracks: u16,
    pub evals: u16,
}

pub(crate) const S_PLAN: u8 = 1;
pub(crate) const S_BLOCK: u8 = 2;
pub(crate) const S_FAR: u8 = 3;
pub(crate) const S_NEAR: u8 = 4;
pub(crate) const S_PLACE: u8 = 5;
pub(crate) const S_SCATTER: u8 = 6;
pub(crate) const S_CRITIC: u8 = 7;
pub(crate) const S_FINAL: u8 = 8;

pub(crate) struct Composer<'a> {
    pub k: &'a CartKit,
    pub plan: Plan,
    pub seed: u16,
    pub s: State,
    pub rels: Vec<(u8, u8, u8)>,
    pub srels: Vec<(u8, u8)>,
    pub primary: u8,
    pub land: bool,
    pub placements: u16,
    pub backtracks: u16,
    pub contradictions: u16,
    pub evals: u16,
    pub tried_total: u16,
    pub steps: Vec<Step>,
    pub dressed: Vec<u8>,
    pub score: u8,
    pub kept: u8,
    pub fill_placed: u16,
    pub fill_backtracks: u16,
    pub added: u8,
    /// Last action text parameters for the critic display.
    pub last: Option<(Issue, Action)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Third(u8),
    NoThird,
    Horizon(u8),
    Move(u8, i16),
    NoGround,
    Redo(u8),
    Resolve(u8, u8),
    Scatter(u8, bool),
}

fn nb(c: usize, d: usize) -> Option<usize> {
    match d {
        0 => c.checked_sub(16),
        1 => (c % 16 < 15).then_some(c + 1),
        2 => (c < 144).then_some(c + 16),
        _ => (!c.is_multiple_of(16)).then(|| c - 1),
    }
}

fn nz_nibbles(b: u8) -> u8 {
    u8::from(b & 15 != 0) + u8::from(b >> 4 != 0)
}

impl<'a> Composer<'a> {
    pub fn new(k: &'a CartKit, caption: usize) -> Self {
        Self::from_plan(k, parse(CAPTIONS[caption]), seed(caption))
    }

    pub fn from_plan(k: &'a CartKit, plan: Plan, seed: u16) -> Self {
        Composer {
            k,
            plan,
            seed,
            s: State {
                g: [[NONE; 160]; 2],
                objs: Vec::new(),
                dets: Vec::new(),
                blockout: 0,
                mats: vec![E; 2560],
                surf: [[0xff; 64]; 3],
            },
            rels: Vec::new(),
            srels: Vec::new(),
            primary: 0,
            land: false,
            placements: 0,
            backtracks: 0,
            contradictions: 0,
            evals: 0,
            tried_total: 0,
            steps: Vec::new(),
            dressed: Vec::new(),
            score: 0,
            kept: 0,
            fill_placed: 0,
            fill_backtracks: 0,
            added: 0,
            last: None,
        }
    }

    fn log(&mut self, kind: u8, issue: u8, obj: u8, kept: u8, before: u8, after: u8) {
        let hash = hash(&self.s.bytes());
        self.steps.push(Step {
            kind,
            issue,
            obj,
            kept,
            before,
            after,
            hash,
            placements: self.placements,
            backtracks: self.backtracks,
            evals: self.evals,
        });
    }

    // ------------------------------------------------------------ objects

    pub(crate) fn find_subject(&self, key: u8) -> Option<usize> {
        (0..self.k.n_subjects()).find(|&i| self.k.subj[self.k.subject_off(i)] == key)
    }

    pub(crate) fn make_obj(&self, si: usize, var: usize, alt: bool) -> Obj {
        let at = self.k.subject_off(si);
        let r = &self.k.subj[at..at + 8];
        let voff = self.k.u16_at(at + 8 + 2 * var);
        let v = usize::from(voff);
        let f = r[4];
        Obj {
            key: r[0],
            subj: si as u8,
            var: var as u8,
            pal: if alt && f & 4 != 0 { r[6] } else { r[5] },
            x: 0,
            y: 0,
            w: self.k.subj[v],
            h: self.k.subj[v + 1],
            ground: r[1],
            embed: r[2],
            depth: r[3],
            flags: (f & 1) | (f & 2) | if f & 8 != 0 { F_TC } else { 0 },
            voff,
        }
    }

    fn add_prop(&mut self, key: u8, x: i16, var: usize) -> Option<usize> {
        let si = self.find_subject(key)?;
        if self.s.objs.len() >= MAX_OBJ {
            return None;
        }
        let mut o = self.make_obj(si, var, false);
        o.x = x;
        o.flags |= F_PROP;
        self.s.objs.push(o);
        self.dressed.push(key);
        Some(self.s.objs.len() - 1)
    }

    pub fn build_objects(&mut self) {
        let items = self.plan.items.clone();
        let mut item_obj = vec![0xffu8; items.len()];
        for (ii, &(key, count)) in items.iter().enumerate() {
            let Some(si) = self.find_subject(key) else { continue };
            let at = self.k.subject_off(si);
            let nvar = usize::from(self.k.subj[at + 7]);
            for c in 0..count {
                if self.s.objs.len() >= MAX_OBJ {
                    break;
                }
                let var = if c > 0 && nvar > 1 { 1 } else { 0 };
                let o = self.make_obj(si, var, c > 0);
                if c == 0 {
                    item_obj[ii] = self.s.objs.len() as u8;
                }
                self.s.objs.push(o);
            }
        }
        for &(a, r, b) in &self.plan.rels.clone() {
            let (oa, ob) = (item_obj[usize::from(a)], item_obj[usize::from(b)]);
            if oa != 0xff && ob != 0xff {
                self.rels.push((oa, r, ob));
            }
        }
        for &(a, r) in &self.plan.srels.clone() {
            let oa = item_obj[usize::from(a)];
            if oa != 0xff {
                self.srels.push((oa, r));
            }
        }
        self.primary = item_obj.iter().copied().find(|&i| i != 0xff).unwrap_or(0);
        self.land = self.plan.kit == COAST
            && self.s.objs.iter().any(|o| matches!(o.key, art::K_LIGHTHOUSE | art::K_PINE));
    }

    fn has_key(&self, key: u8) -> bool {
        self.s.objs.iter().any(|o| o.key == key)
    }

    fn rel_source(&self, i: usize) -> bool {
        self.rels.iter().any(|r| usize::from(r.0) == i)
    }

    pub fn dress(&mut self) {
        match self.plan.kit {
            INTERIOR if !self.plan.gallery => {
                if let Some(i) = self.add_prop(art::K_WINDOW, 8, 0) {
                    self.s.objs[i].y = 16;
                }
                if let Some(i) = self.add_prop(art::K_BOARD, 72, 0) {
                    self.s.objs[i].y = 16;
                }
                let small: Vec<usize> = (0..self.s.objs.len())
                    .filter(|&i| matches!(self.s.objs[i].key, art::K_KETTLE | art::K_LAMP) && !self.rel_source(i))
                    .collect();
                if !small.is_empty() && !self.has_key(art::K_TABLE)
                    && let Some(t) = self.add_prop(art::K_TABLE, 64, 1)
                {
                    for i in small {
                        self.rels.push((i as u8, R_ON, t as u8));
                    }
                }
            }
            INTERIOR => {
                let small: Vec<usize> = (0..self.s.objs.len())
                    .filter(|&i| matches!(self.s.objs[i].key, art::K_BELL | art::K_LANTERN | art::K_KEY) && !self.rel_source(i))
                    .collect();
                if !small.is_empty() && !self.has_key(art::K_CASE)
                    && let Some(t) = self.add_prop(art::K_CASE, 92, 0)
                {
                    for i in small {
                        self.rels.push((i as u8, R_IN, t as u8));
                    }
                }
            }
            POND => {
                self.add_prop(art::K_WILLOW, 200, 0);
            }
            _ => {}
        }
        for o in self.s.objs.iter_mut() {
            if o.flags & F_TC != 0 {
                o.flags |= F_PROP;
            }
        }
    }

    // ------------------------------------------------------------ fill

    fn filter_ok(&self, l: usize, id: u16) -> bool {
        let f = self.k.flags(l, id);
        if self.plan.kit == INTERIOR && ((f >> 2) & 1 != u8::from(self.plan.gallery)) {
            return false;
        }
        !(self.plan.time == 0 && f & 2 != 0)
    }

    fn compat(&self, l: usize, a: u16, d: usize, b: u16) -> bool {
        self.k.sock(l, a, d) == self.k.sock(l, b, (d + 2) & 3)
    }

    fn domain(&self, l: usize, cc: usize) -> Vec<(u16, u8)> {
        let b = usize::from(self.s.blockout);
        let tmask = self.k.target_mask(b, l, cc);
        let tsamp = self.k.target_packed(b, l, cc);
        let buckets = self.k.buckets(l);
        let chosen: Vec<(u8, u16, u16)> = match buckets.iter().find(|b| b.0 == tmask) {
            Some(&b) => vec![b],
            None => {
                let score = |m: u8| 2 * (m & tmask).count_ones() as i16 - (m ^ tmask).count_ones() as i16;
                let best = buckets.iter().map(|b| score(b.0)).max().unwrap_or(0);
                buckets.iter().copied().filter(|b| score(b.0) == best).collect()
            }
        };
        let mut cands: Vec<(u16, u8)> = Vec::new();
        for (_, start, n) in chosen {
            for k in start..start + n {
                let id = self.k.bid(l, k);
                if !self.filter_ok(l, id) {
                    continue;
                }
                let p = self.k.packed(l, id);
                let cost = (0..8).map(|j| nz_nibbles(p[j] ^ tsamp[j])).sum::<u8>();
                cands.push((id, cost));
            }
        }
        let lo = cands.iter().map(|c| c.1).min().unwrap_or(0);
        let mut out = Vec::new();
        for t in lo..=lo + 2 {
            for &c in &cands {
                if c.1 == t && out.len() < 16 {
                    out.push(c);
                }
            }
        }
        out
    }

    fn count(&self, l: usize, c: usize, dom: &[(u16, u8)]) -> u8 {
        let g = &self.s.g[l];
        dom.iter()
            .filter(|(i, _)| {
                (0..4).all(|d| match nb(c, d) {
                    Some(n) if g[n] != NONE => self.compat(l, *i, d, g[n]),
                    _ => true,
                })
            })
            .count() as u8
    }

    fn learned(&self, l: usize, a: u16, b: u16, south: bool) -> bool {
        self.k.adj(l, a, south).contains(&b)
    }

    fn pick(&self, l: usize, c: usize, dom: &[(u16, u8)], seed: u16, strict: bool) -> Option<(u16, u8)> {
        let g = &self.s.g[l];
        let w1 = if c % 16 >= 1 { g[c - 1] } else { NONE };
        let w2 = if c % 16 >= 2 { g[c - 2] } else { NONE };
        let mut best: Option<(u16, i16, u8)> = None;
        for &(i, shape) in dom {
            let mut cost = 16 * i16::from(shape) - i16::from(self.k.wb(l, i))
                + (rnd(seed, ((c as u16) << 8) ^ i) & 7) as i16;
            let mut mism = 0u8;
            for d in 0..4 {
                let Some(n) = nb(c, d) else { continue };
                let nm = g[n];
                if nm == NONE {
                    continue;
                }
                if !self.compat(l, i, d, nm) {
                    mism += 1;
                }
                let learned = match d {
                    0 => self.learned(l, nm, i, true),
                    1 => self.learned(l, i, nm, false),
                    2 => self.learned(l, i, nm, true),
                    _ => self.learned(l, nm, i, false),
                };
                if learned {
                    cost -= 8;
                }
            }
            if w1 == i && w2 == i && self.k.flags(l, i) & 1 == 0 {
                cost += 12;
            }
            if strict && mism > 0 {
                continue;
            }
            cost += 32 * i16::from(mism);
            if best.is_none_or(|b| cost < b.1) {
                best = Some((i, cost, mism));
            }
        }
        best.map(|b| (b.0, b.2))
    }

    /// WFC-style fill of `region` with lowest-count-first selection and at
    /// most two local backtracks per cell.
    pub fn solve(&mut self, l: usize, region: &[usize], seed: u16) {
        let b = usize::from(self.s.blockout);
        let mut inreg = [false; 160];
        for &c in region {
            self.s.g[l][c] = NONE;
            inreg[c] = true;
        }
        let mut doms: Vec<Option<Vec<(u16, u8)>>> = vec![None; 160];
        for &c in region {
            let cc = self.k.target_class(b, l, c);
            if doms[cc].is_none() {
                doms[cc] = Some(self.domain(l, cc));
            }
        }
        let dom_of = |c: usize| self.k.target_class(b, l, c);
        let mut counts = [0u8; 160];
        for &c in region {
            counts[c] = self.count(l, c, doms[dom_of(c)].as_ref().unwrap());
        }
        let mut attempts = [0u8; 160];
        let limit = 4 * region.len() + 16;
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > limit {
                break;
            }
            let mut best: Option<(u16, u16, usize)> = None;
            for &c in region {
                if self.s.g[l][c] != NONE {
                    continue;
                }
                let touch = (0..4).filter(|&d| nb(c, d).is_some_and(|n| self.s.g[l][n] != NONE)).count() as u16;
                let key = u16::from(counts[c]) * 4 + 4 - touch;
                let tie = rnd(seed, (c as u16) * 7 + 1);
                if best.is_none_or(|b| key < b.0 || (key == b.0 && tie < b.1)) {
                    best = Some((key, tie, c));
                }
            }
            let Some((_, _, c)) = best else { break };
            let dom = doms[dom_of(c)].clone().unwrap();
            if counts[c] == 0 {
                self.contradictions = self.contradictions.wrapping_add(1);
                if attempts[c] < 2 {
                    attempts[c] += 1;
                    let mut undone = false;
                    for d in 0..4 {
                        if let Some(n) = nb(c, d)
                            && inreg[n]
                            && self.s.g[l][n] != NONE
                        {
                            self.s.g[l][n] = NONE;
                            undone = true;
                        }
                    }
                    if undone {
                        self.backtracks = self.backtracks.wrapping_add(1);
                        self.fill_backtracks = self.fill_backtracks.wrapping_add(1);
                        for d in 0..4 {
                            let Some(n) = nb(c, d) else { continue };
                            for e in 0..5 {
                                let m = if e == 0 { Some(n) } else { nb(n, e - 1) };
                                if let Some(m) = m
                                    && inreg[m]
                                    && self.s.g[l][m] == NONE
                                {
                                    counts[m] = self.count(l, m, doms[dom_of(m)].as_ref().unwrap());
                                }
                            }
                        }
                        continue;
                    }
                }
                let i = self.pick(l, c, &dom, seed, false).map_or(0, |p| p.0);
                self.s.g[l][c] = i;
            } else {
                let (i, _) = self.pick(l, c, &dom, seed, true).expect("compatible candidate");
                self.s.g[l][c] = i;
            }
            self.placements = self.placements.wrapping_add(1);
            self.fill_placed = self.fill_placed.wrapping_add(1);
            for d in 0..4 {
                if let Some(n) = nb(c, d)
                    && inreg[n]
                    && self.s.g[l][n] == NONE
                {
                    counts[n] = self.count(l, n, doms[dom_of(n)].as_ref().unwrap());
                }
            }
        }
    }

    pub fn fill(&mut self, l: usize) {
        let region: Vec<usize> = (0..160).collect();
        let seed = self.seed ^ if l == 0 { 2 * 0x55 } else { 0x55 };
        self.solve(l, &region, seed);
        self.refresh_mats();
    }

    pub fn refresh_mats(&mut self) {
        for c in 0..160 {
            for s in 0..16 {
                let (m1, m0) = (self.s.g[1][c], self.s.g[0][c]);
                let a = if m1 == NONE { E } else { self.k.sample(1, m1, s) };
                let b = if m0 == NONE { E } else { self.k.sample(0, m0, s) };
                let row = c / 16 * 4 + s / 4;
                let col = c % 16 * 4 + s % 4;
                self.s.mats[row * 64 + col] = if a != E { a } else { b };
            }
        }
        for g in 0..3 {
            for col in 0..64 {
                self.s.surf[g][col] = (0..40)
                    .find(|&row| ground_ok(self.s.mats[row * 64 + col], g as u8))
                    .map_or(0xff, |row| (row * 4) as u8);
            }
        }
    }

    pub(crate) fn mat(&self, x: i16, y: i16) -> u8 {
        if !(0..256).contains(&x) || !(0..160).contains(&y) {
            E
        } else {
            self.s.mats[(y as usize >> 2) * 64 + (x as usize >> 2)]
        }
    }

    fn surface(&self, x: i16, g: u8) -> u8 {
        if !(0..256).contains(&x) { 0xff } else { self.s.surf[usize::from(g)][x as usize >> 2] }
    }

    // ------------------------------------------------------------ placement

    pub fn ground_place(&mut self, i: usize, x: i16) -> bool {
        let o = self.s.objs[i];
        let (w, h) = (o.w(), o.h());
        let x = x.clamp(-(w / 3), 256 - w + w / 3);
        match o.ground {
            G_SKY => {
                self.s.objs[i].x = x;
                if self.s.objs[i].y == 0 {
                    self.s.objs[i].y = 12;
                }
                return true;
            }
            G_WALL => {
                self.s.objs[i].x = x & !7;
                return true;
            }
            _ => {}
        }
        let a = x + w / 4;
        let b = (x + 3 * w / 4).max(a);
        let mut hist = [0u8; 40];
        let (mut n, mut total) = (0u16, 0u16);
        let mut cx = a;
        while cx <= b {
            total += 1;
            let s = self.surface(cx, o.ground);
            if s != 0xff {
                hist[usize::from(s >> 2)] += 1;
                n += 1;
            }
            cx += 4;
        }
        if n * 10 < total * 6 {
            return false;
        }
        let k = n / 2;
        let mut cum = 0u16;
        let mut row = 0;
        while row < 40 {
            cum += u16::from(hist[row]);
            if cum > k {
                break;
            }
            row += 1;
        }
        let surf = (row * 4) as i16;
        let foot = surf + i16::from(if o.ground == G_LAND { o.embed } else { o.depth });
        if foot >= 159 {
            return false;
        }
        if o.ground == G_WATER && self.mat(x + w / 2, foot) != WATER {
            return false;
        }
        let mut y = foot - h + 1;
        let mut x = x;
        if o.flags & F_BG != 0 {
            x = (x + 4) & !7;
            y = (y + 4) & !7;
        }
        self.s.objs[i].x = x;
        self.s.objs[i].y = y;
        true
    }

    pub(crate) fn top_of(&self, o: &Obj, col: i16) -> i16 {
        let v = usize::from(o.voff);
        let tops = usize::from(self.k.u16_at(v + 6));
        i16::from(self.k.subj[tops + col as usize])
    }

    pub(crate) fn apply_rel(&mut self, a: usize, r: u8, b: usize) {
        let ob = self.s.objs[b];
        match r {
            R_ON => {
                let peers: Vec<usize> = self.rels.iter().filter(|q| usize::from(q.2) == b && q.1 == R_ON).map(|q| usize::from(q.0)).collect();
                let n = peers.len() as i16;
                let k = peers.iter().position(|&p| p == a).unwrap_or(0) as i16;
                let cx = ob.x + ob.w() * (k + 1) / (n + 1);
                let col = (cx - ob.x).clamp(0, ob.w() - 1);
                let top = self.top_of(&ob, col);
                let o = &mut self.s.objs[a];
                o.x = cx - o.w() / 2;
                o.y = ob.y + top - o.h() + 1;
            }
            R_IN => {
                let shelf = if ob.key == art::K_CASE { 59 } else { ob.h() * 2 / 3 };
                let o = &mut self.s.objs[a];
                o.x = ob.x + ob.w() / 2 - o.w() / 2;
                o.y = ob.y + shelf - o.h();
            }
            R_BY => {
                let oa = self.s.objs[a];
                let right = ob.x + ob.w() + 6;
                let x = if right + oa.w() <= 252 { right } else { ob.x - oa.w() - 6 };
                if oa.ground == G_WATER && ob.ground == G_WATER {
                    let o = &mut self.s.objs[a];
                    o.x = x;
                    o.y = ob.foot() - 2 - o.h() + 1;
                } else if !self.ground_place(a, x) {
                    self.s.objs[a].x = x;
                }
            }
            R_UNDER => {
                let acx = self.s.objs[a].cx();
                let o = &mut self.s.objs[b];
                o.x = (acx + 24 - o.w() / 2).clamp(4, 256 - o.w() - 4);
                o.y = 12;
            }
            _ => {}
        }
        if r != R_UNDER {
            self.place_dependents(a);
        }
    }

    fn place_dependents(&mut self, root: usize) {
        let rels = self.rels.clone();
        for &(a, r, b) in &rels {
            if usize::from(b) == root && r != R_UNDER {
                self.apply_rel(usize::from(a), r, root);
            }
        }
        for &(a, r, b) in &rels {
            if usize::from(a) == root && r == R_UNDER {
                self.apply_rel(root, R_UNDER, usize::from(b));
            }
        }
    }

    pub(crate) fn is_dependent(&self, i: usize) -> bool {
        self.rels.iter().any(|r| (usize::from(r.0) == i && r.1 != R_UNDER) || (usize::from(r.2) == i && r.1 == R_UNDER))
    }

    pub(crate) fn root_of(&self, mut i: usize) -> usize {
        for _ in 0..8 {
            match self.rels.iter().find(|r| usize::from(r.0) == i && r.1 != R_UNDER) {
                Some(r) => i = usize::from(r.2),
                None => break,
            }
        }
        i
    }

    pub(crate) fn related(&self, i: usize, j: usize) -> bool {
        self.rels.iter().any(|r| {
            let (a, b) = (usize::from(r.0), usize::from(r.2));
            (a == i && b == j) || (a == j && b == i)
        }) || self.root_of(i) == self.root_of(j)
    }

    fn gap(&self, i: usize, j: usize) -> i16 {
        let (a, b) = (self.s.objs[i], self.s.objs[j]);
        let gx = (a.x - (b.x + b.w())).max(b.x - (a.x + a.w()));
        let gy = (a.y - (b.y + b.h())).max(b.y - (a.y + a.h()));
        gx.max(gy)
    }

    pub(crate) fn overlap(&self, i: usize, j: usize) -> u16 {
        let (a, b) = (self.s.objs[i], self.s.objs[j]);
        let w = (a.x + a.w()).min(b.x + b.w()) - a.x.max(b.x);
        let h = (a.y + a.h()).min(b.y + b.h()) - a.y.max(b.y);
        if w > 0 && h > 0 { (w as u16) * (h as u16) } else { 0 }
    }

    pub(crate) fn near_water(&self, i: usize) -> bool {
        let o = self.s.objs[i];
        let f = o.foot();
        let mut x = o.x - 12;
        while x < o.x + o.w() + 12 {
            let mut y = f - 4;
            while y < f + 20 {
                if self.mat(x, y) == WATER {
                    return true;
                }
                y += 4;
            }
            x += 4;
        }
        false
    }

    fn apply_srel(&mut self, a: usize, r: u8) {
        if r == R_NEARWATER && !self.near_water(a) {
            let x0 = self.s.objs[a].x;
            let mut dx = 0;
            while dx < 200 {
                for x in [x0 + dx, x0 - dx] {
                    if self.ground_place(a, x) && self.near_water(a) {
                        return;
                    }
                }
                dx += 8;
            }
        }
    }

    pub fn place_all(&mut self) {
        let n = self.s.objs.len();
        let roots: Vec<usize> = (0..n).filter(|&i| !self.is_dependent(i)).collect();
        let mut placed: Vec<usize> = Vec::new();
        for &i in &roots {
            let o = self.s.objs[i];
            if o.flags & F_PROP == 0 {
                continue;
            }
            if o.ground == G_WALL {
                placed.push(i);
                continue;
            }
            let x = if o.flags & F_TC != 0 { 128 - o.w() / 2 } else { o.x };
            self.ground_place(i, x);
            self.place_dependents(i);
        }
        let first = self.root_of(usize::from(self.primary));
        let mut order: Vec<usize> = roots.iter().copied().filter(|&i| self.s.objs[i].flags & F_PROP == 0).collect();
        order.sort_by_key(|&i| u8::from(i != first));
        for i in order {
            let w = self.s.objs[i].w();
            let mut done = false;
            let mut dx = 0;
            'scan: while dx < 256 {
                for x in [128 - w / 2 + dx, 128 - w / 2 - dx] {
                    if x < -(w / 3) || x > 256 - w + w / 3 {
                        continue;
                    }
                    if self.ground_place(i, x) {
                        self.place_dependents(i);
                        let clash = placed.iter().any(|&j| self.s.objs[j].flags & F_PROP == 0 && self.gap(i, j) < 6);
                        if !clash {
                            done = true;
                            break 'scan;
                        }
                    }
                }
                dx += 8;
            }
            if !done {
                self.s.objs[i].x = 128 - w / 2;
                self.s.objs[i].y = 60;
            }
            placed.push(i);
        }
        for (a, r) in self.srels.clone() {
            self.apply_srel(usize::from(a), r);
            self.place_dependents(usize::from(a));
        }
    }

    fn detail(&self, d: usize) -> (u8, u8, u8, u8, u8, u8, u16) {
        let at = self.k.detail_off(d);
        let r = &self.k.subj[at..at + 8];
        (r[0], r[1], r[2], r[3], r[4], r[5], u16::from_le_bytes([r[6], r[7]]))
    }

    /// Scatter details. `side` 0 everywhere, 1 left half, 2 right half.
    pub fn scatter(&mut self, side: u8, extra: u8) -> u8 {
        let mut n = 0u8;
        for di in 0..self.k.n_details() {
            let (need, count, ymin, ymax, times, pal, voff) = self.detail(di);
            if times & (1 << self.plan.time) == 0 {
                continue;
            }
            let want = if side != 0 { extra } else { count };
            let v = usize::from(voff);
            let (w, h) = (i16::from(self.k.subj[v]), i16::from(self.k.subj[v + 1]));
            let mut cands: Vec<(i16, i16)> = Vec::new();
            let mut fy = i16::from(ymin);
            while fy < i16::from(ymax).min(160) {
                let mut x = 0i16;
                while x < 256 - w {
                    if side == 0 || (x < 128) == (side == 1) {
                        let y = fy - h + 1;
                        let ok = match need {
                            E => {
                                let mut all = true;
                                let mut yy = y;
                                while yy < y + h {
                                    let mut xx = x;
                                    while xx < x + w {
                                        if self.mat(xx, yy) != E {
                                            all = false;
                                        }
                                        xx += 4;
                                    }
                                    yy += 4;
                                }
                                all
                            }
                            WATER => [(x, y), (x + w - 1, y), (x, fy), (x + w - 1, fy)].iter().all(|&(a, b)| self.mat(a, b) == WATER),
                            _ => self.mat(x + w / 2, fy + 1) == LAND && self.mat(x + w / 2, y) != WATER,
                        };
                        let clear = self.s.objs.iter().all(|o| {
                            o.ground == G_WALL || x + w + 4 <= o.x || x >= o.x + o.w() + 4 || y + h + 2 <= o.y || y >= o.y + o.h() + 2
                        });
                        if ok && clear && cands.len() < 255 {
                            cands.push((x, y));
                        }
                    }
                    x += 16;
                }
                fy += 8;
            }
            let goal = self.s.dets.len() + usize::from(want);
            let mut k = 0u16;
            while self.s.dets.len() < goal && self.s.dets.len() < MAX_DET && !cands.is_empty() && k < 64 {
                k += 1;
                let r = rnd(self.seed ^ (di as u16).wrapping_mul(977), k.wrapping_add(self.s.dets.len() as u16 * 31));
                let pick = (usize::from(r & 0xff) * cands.len()) >> 8;
                let (x, y) = cands[pick];
                if self.s.dets.iter().all(|d| (d.x - x).abs() + (d.y - y).abs() > 40) {
                    self.s.dets.push(Det { det: di as u8, pal, x, y, voff });
                    n += 1;
                }
            }
        }
        n
    }

    // ------------------------------------------------------------ critic

    pub(crate) fn seams(&self) -> (u16, u16) {
        let mut n = 0u16;
        let mut first = NONE;
        for l in 0..2 {
            for c in 0..160 {
                let m = if self.s.g[l][c] == NONE { 0 } else { self.s.g[l][c] };
                for d in [1, 2] {
                    if let Some(nn) = nb(c, d) {
                        let o = if self.s.g[l][nn] == NONE { 0 } else { self.s.g[l][nn] };
                        if !self.compat(l, m, d, o) {
                            n += 1;
                            if first == NONE {
                                first = (l as u16) << 8 | c as u16;
                            }
                        }
                    }
                }
            }
        }
        (n, first)
    }

    pub(crate) fn runs(&self) -> (u16, u16) {
        let mut n = 0u16;
        let mut first = NONE;
        for l in 0..2 {
            for y in 0..10 {
                let mut run = 1;
                for x in 1..16 {
                    let (a, b) = (self.s.g[l][y * 16 + x], self.s.g[l][y * 16 + x - 1]);
                    if a == b && a != NONE && self.k.flags(l, a) & 1 == 0 {
                        run += 1;
                        if run == 6 {
                            n += 1;
                            if first == NONE {
                                first = (l as u16) << 8 | (y * 16 + x - 1) as u16;
                            }
                        }
                    } else {
                        run = 1;
                    }
                }
            }
        }
        (n, first)
    }

    pub(crate) fn opaque(&self, voff: u16) -> u16 {
        self.k.u16_at(usize::from(voff) + 2)
    }

    pub fn critic(&mut self) -> (u8, Vec<Issue>) {
        self.evals = self.evals.wrapping_add(1);
        let mut issues: Vec<Issue> = Vec::new();
        let mut push = |kind: u8, obj: u8, cell: u16, pen: u16, a: u16, b: u16| {
            if pen > 1 {
                issues.push(Issue { kind, obj, cell, pen: pen.min(255) as u8, a, b });
            }
        };
        let objs = self.s.objs.clone();
        let p = objs[usize::from(self.primary)];
        if p.w < 140 {
            let d = (p.cx() - 85).abs().min((p.cx() - 171).abs()) as u16;
            let pen = (u32::from(d) * 100 / 43).min(100) as u16 * 7 / 10;
            push(I_THIRDS, self.primary, NONE, pen, d, 0);
        }
        if self.plan.kit == COAST {
            let h = HORIZONS[usize::from(self.s.blockout) / 2] as i16;
            let d = (h - 53).abs().min((h - 107).abs()) as u16;
            let pen = (u32::from(d) * 100 / 27).min(100) as u16 / 2;
            push(I_HORIZON, 0xff, NONE, pen, h as u16, 0);
        }
        for (i, o) in objs.iter().enumerate() {
            if !self.is_dependent(i) && matches!(o.ground, G_LAND | G_WATER | G_FLOOR) && o.flags & F_BG == 0 {
                let f = o.foot() + 1 - i16::from(o.embed.min(4));
                let (mut n, mut bad) = (0u16, 0u16);
                let mut x = o.x + o.w() / 4;
                while x <= o.x + 3 * o.w() / 4 {
                    n += 1;
                    if !ground_ok(self.mat(x, f), o.ground) {
                        bad += 1;
                    }
                    x += 4;
                }
                let frac = u32::from(bad) * 100 / u32::from(n.max(1));
                push(I_GROUND, i as u8, NONE, if frac > 40 { frac as u16 } else { 0 }, u16::from(o.ground), 0);
            }
            if (o.flags & F_PROP == 0 || o.flags & F_TC != 0) && (o.x < 0 || o.x + o.w() > 256 || o.y < 0 || o.y + o.h() > 160) {
                push(I_EDGE, i as u8, NONE, 60, 0, 0);
            }
        }
        for i in 0..objs.len() {
            for j in i + 1..objs.len() {
                let (a, b) = (objs[i], objs[j]);
                if a.ground == G_WALL || b.ground == G_WALL || self.related(i, j) {
                    continue;
                }
                let pa = a.flags & F_PROP != 0 && a.flags & F_BG != 0;
                let pb = b.flags & F_PROP != 0 && b.flags & F_BG != 0;
                if pa != pb && (a.flags | b.flags) & F_BG != 0 && a.flags & F_TC == 0 && b.flags & F_TC == 0 {
                    continue;
                }
                let ov = u32::from(self.overlap(i, j));
                let m = (u32::from(a.w) * u32::from(a.h)).min(u32::from(b.w) * u32::from(b.h));
                let r = ov * 100 / m.max(1);
                if r > 3 {
                    push(I_OVERLAP, j as u8, NONE, r.min(100) as u16 * 9 / 10, i as u16, 0);
                }
            }
        }
        for &(a, r, b) in &self.rels {
            let (oa, ob) = (objs[usize::from(a)], objs[usize::from(b)]);
            let ok = match r {
                R_ON => {
                    let col = (oa.cx() - ob.x).clamp(0, ob.w() - 1);
                    let top = ob.y + self.top_of(&ob, col);
                    (oa.foot() - (top - 1)).abs() <= 2 && oa.cx() > ob.x && oa.cx() < ob.x + ob.w()
                }
                R_IN => oa.x >= ob.x && oa.x + oa.w() <= ob.x + ob.w() && oa.y >= ob.y && oa.foot() <= ob.foot(),
                R_BY => {
                    let gap = (oa.x - (ob.x + ob.w())).max(ob.x - (oa.x + oa.w()));
                    gap <= 32 && (oa.foot() - ob.foot()).abs() <= 20
                }
                _ => ob.foot() < oa.y,
            };
            if !ok {
                push(I_RELATION, a, NONE, 100, u16::from(r), u16::from(b));
            }
        }
        for &(a, r) in &self.srels {
            if !self.near_water(usize::from(a)) {
                push(I_RELATION, a, NONE, 100, u16::from(r), 0xff);
            }
        }
        let (sn, sf) = self.seams();
        push(I_SEAM, 0xff, sf, (sn * 8).min(80), sn, 0);
        let (rn, rf) = self.runs();
        push(I_REPEAT, 0xff, rf, (rn * 12).min(50), rn, 0);
        let (mut l, mut r) = (1u16, 1u16);
        for o in objs.iter().filter(|o| !(o.flags & F_PROP != 0 && o.flags & F_BG != 0)) {
            let m = self.opaque(o.voff);
            if o.cx() < 128 { l = l.wrapping_add(m) } else { r = r.wrapping_add(m) }
        }
        for d in &self.s.dets {
            let m = self.opaque(d.voff);
            let w = i16::from(self.k.subj[usize::from(d.voff)]);
            if d.x + w / 2 < 128 { l = l.wrapping_add(m) } else { r = r.wrapping_add(m) }
        }
        let imb = u32::from(l.abs_diff(r)) * 100 / u32::from(l.wrapping_add(r).max(1));
        push(I_BALANCE, 0xff, NONE, if imb > 75 { ((imb - 75) * 12 / 10) as u16 } else { 0 }, u16::from(l < r), 0);
        let sum: u16 = issues.iter().map(|i| u16::from(i.pen)).sum();
        let score = 100u16.saturating_sub(sum / 4) as u8;
        (score, issues)
    }

    // ------------------------------------------------------------ revise

    fn move_group(&mut self, root: usize, x: i16) -> bool {
        let ok = self.ground_place(root, x);
        if ok {
            self.place_dependents(root);
            for (a, r) in self.srels.clone() {
                if self.root_of(usize::from(a)) == root {
                    self.apply_srel(usize::from(a), r);
                }
            }
        }
        ok
    }

    fn revise(&mut self, issue: &Issue, save: &State) -> Action {
        match issue.kind {
            I_THIRDS => {
                let root = self.root_of(usize::from(self.primary));
                let pc = self.s.objs[usize::from(self.primary)].cx();
                let mut best: Option<(u8, State, u8)> = None;
                for (ti, t) in [85i16, 171].into_iter().enumerate() {
                    for dx in [-16i16, -8, 0, 8, 16] {
                        let nx = self.s.objs[root].x + t - pc + dx;
                        if self.move_group(root, nx)
                            && self.s.objs.iter().all(|o| o.ground == G_WALL || o.ground == G_SKY || (o.x >= 0 && o.x + o.w() <= 256))
                        {
                            let sc = self.critic().0;
                            if best.as_ref().is_none_or(|b| sc > b.0) {
                                best = Some((sc, self.s.clone(), ti as u8));
                            }
                        }
                        self.s = save.clone();
                    }
                }
                match best {
                    Some((_, s, t)) => {
                        self.s = s;
                        Action::Third(t)
                    }
                    None => Action::NoThird,
                }
            }
            I_HORIZON => {
                let skyish = self.s.objs.iter().any(|o| matches!(o.ground, G_SKY | G_LAND) && o.flags & F_PROP == 0 && o.h > 30);
                let hs: [u8; 2] = if skyish { [1, 2] } else { [2, 1] };
                let land = self.land || self.s.objs.iter().any(|o| o.ground == G_LAND);
                let xs: Vec<i16> = self.s.objs.iter().map(|o| o.x).collect();
                let mut best: Option<(u8, State, u8)> = None;
                for hi in hs {
                    self.s.blockout = hi * 2 + u8::from(land);
                    self.fill(0);
                    self.fill(1);
                    self.s.dets.clear();
                    for (i, &x) in xs.iter().enumerate().take(self.s.objs.len()) {
                        if self.is_dependent(i) {
                            continue;
                        }
                        if self.s.objs[i].ground == G_SKY {
                            self.s.objs[i].y = 12;
                        }
                        if !self.move_group(i, x) {
                            self.place_all();
                        }
                    }
                    self.scatter(0, 0);
                    let sc = self.critic().0;
                    if best.as_ref().is_none_or(|b| sc > b.0) {
                        best = Some((sc, self.s.clone(), hi));
                    }
                    self.s = save.clone();
                }
                let (_, s, hi) = best.unwrap();
                self.s = s;
                Action::Horizon(hi)
            }
            I_GROUND | I_EDGE | I_OVERLAP => {
                let mut i = usize::from(issue.obj);
                if self.is_dependent(i) {
                    i = self.root_of(i);
                }
                let w = self.s.objs[i].w();
                let x0 = self.s.objs[i].x.clamp(4, 256 - w - 4);
                let mut dx = 0;
                while dx < 240 {
                    for x in [x0 + dx, x0 - dx] {
                        if x < 2 || x + w > 254 {
                            continue;
                        }
                        if self.move_group(i, x) {
                            let clash = (0..self.s.objs.len()).any(|j| {
                                let oj = self.s.objs[j];
                                j != i
                                    && !self.related(i, j)
                                    && !(oj.flags & F_BG != 0 && oj.ground == G_WALL)
                                    && self.overlap(i, j) > 0
                                    && !(oj.flags & F_PROP != 0 && oj.flags & F_TC == 0)
                            });
                            if !clash {
                                return Action::Move(self.s.objs[i].key, x);
                            }
                        }
                        self.s = save.clone();
                    }
                    dx += 8;
                }
                Action::NoGround
            }
            I_RELATION => {
                let i = usize::from(issue.obj);
                if let Some(&(a, r, b)) = self.rels.iter().find(|r| usize::from(r.0) == i) {
                    self.apply_rel(usize::from(a), r, usize::from(b));
                } else if let Some(&(a, r)) = self.srels.iter().find(|r| usize::from(r.0) == i) {
                    self.apply_srel(usize::from(a), r);
                    self.place_dependents(usize::from(a));
                }
                Action::Redo(self.s.objs[i].key)
            }
            I_SEAM | I_REPEAT => {
                let l = usize::from(issue.cell >> 8);
                let c = usize::from(issue.cell & 0xff);
                let region: Vec<usize> = if issue.kind == I_REPEAT {
                    [c as i16, c as i16 - 1, c as i16 + 1].into_iter().filter(|&v| (0..160).contains(&v)).map(|v| v as usize).collect()
                } else {
                    let (cx, cy) = ((c % 16) as i16, (c / 16) as i16);
                    let mut v = Vec::new();
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let (x, y) = (cx + dx, cy + dy);
                            if (0..16).contains(&x) && (0..10).contains(&y) {
                                v.push((y * 16 + x) as usize);
                            }
                        }
                    }
                    v
                };
                let seed = self.seed.wrapping_add(self.tried_total.wrapping_mul(7919));
                self.solve(l, &region, seed);
                self.refresh_mats();
                Action::Resolve(region.len() as u8, l as u8)
            }
            _ => {
                let (mut l, mut r) = (0u16, 0u16);
                for o in &self.s.objs {
                    let m = self.opaque(o.voff);
                    if o.cx() < 128 { l = l.wrapping_add(m) } else { r = r.wrapping_add(m) }
                }
                let left = l < r;
                let n = self.scatter(if left { 1 } else { 2 }, 2);
                Action::Scatter(n, left)
            }
        }
    }

    /// The whole run, returning the final score.
    pub fn run(&mut self) -> u8 {
        self.build_objects();
        self.dress();
        self.log(S_PLAN, 0, 0, 0, 0, 0);
        self.s.blockout = match self.plan.kit {
            COAST => u8::from(self.land),
            POND => 0,
            _ => u8::from(self.plan.gallery),
        };
        self.log(S_BLOCK, 0, 0, 0, 0, 0);
        self.fill_placed = 0;
        self.fill_backtracks = 0;
        self.fill(0);
        self.log(S_FAR, 0, 0, 0, 0, 0);
        self.fill_placed = 0;
        self.fill_backtracks = 0;
        self.fill(1);
        self.log(S_NEAR, 0, 0, 0, 0, 0);
        self.place_all();
        let (s0, _) = self.critic();
        self.score = s0;
        self.log(S_PLACE, 0, 0, 0, s0, s0);
        self.added = self.scatter(0, 0);
        let (s1, _) = self.critic();
        self.score = s1;
        self.log(S_SCATTER, 0, self.added, 0, s1, s1);
        let mut tried: Vec<(u8, u8, u16)> = Vec::new();
        for _ in 0..10 {
            let (score, issues) = self.critic();
            let mut pick: Option<Issue> = None;
            for i in &issues {
                if i.pen >= 5 && !tried.contains(&(i.kind, i.obj, i.cell)) && pick.is_none_or(|p| i.pen > p.pen) {
                    pick = Some(*i);
                }
            }
            let Some(issue) = pick else { break };
            self.tried_total = self.tried_total.wrapping_add(1);
            let save = self.s.clone();
            let action = self.revise(&issue, &save);
            let (s2, _) = self.critic();
            let kept = s2 > score;
            if kept {
                self.kept += 1;
                tried.clear();
                self.score = s2;
            } else {
                self.s = save;
                tried.push((issue.kind, issue.obj, issue.cell));
                self.score = score;
            }
            self.last = Some((issue, action));
            self.log(S_CRITIC, issue.kind, issue.obj, u8::from(kept), score, s2);
        }
        let score = self.score;
        self.log(S_FINAL, 0, 0, 0, score, score);
        score
    }
}

pub(crate) fn ground_ok(m: u8, g: u8) -> bool {
    match g {
        G_LAND => m == LAND,
        G_WATER => m == WATER,
        G_FLOOR => m == FLOOR,
        G_WALL => m == WALL,
        _ => m == E,
    }
}
