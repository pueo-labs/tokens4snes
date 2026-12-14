//! The Vanishing Act as an exact abstract game (issue #78).
//!
//! Copied, not linked, so the CLI keeps owning the cartridge: `EXAMPLES` and
//! the nearest-example fill in `learned` are copied from
//! `tools/tokens4snes-cli/src/stage.rs`, and `step` restates the 65816
//! transitions in `examples/vanishing_act/stage.s` (`@cue`, `@swap`,
//! `@reveal` and `fresh`). Unit tests pin this twin to the twelve directed
//! outcomes in docs/model-lab.md and to the `console-bench --suite stage`
//! replay, which is the evidence that the abstraction matches the game.
//!
//! The volunteer's whole policy is a 32-byte table. Bit 0 of byte
//! `side | gaze << 1 | bell << 2 | repeat << 3 | final << 4` is the new gaze,
//! exactly the layout `stage.rs` writes after `TOKENS4SNES-STAGE\0`.
//! Everything else is deterministic and the gaze is on screen before any
//! swap, so a player who reads the gaze is a shortest-path search and an
//! open-loop script is as strong as any closed-loop strategy.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

pub type Table = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct State {
    pub act: u8,
    pub wing: u8,
    pub gaze: u8,
    /// Wing of the last cue in this act, or 2 for none yet.
    pub history: u8,
}

impl State {
    pub const FRESH: State = State { act: 0, wing: 0, gaze: 0, history: 2 };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    Left,
    Right,
    Silk,
    Bell,
    Swap,
}

pub const PRESSES: [Press; 5] = [Press::Left, Press::Right, Press::Silk, Press::Bell, Press::Swap];

impl Press {
    fn letter(self) -> char {
        match self {
            Press::Left => 'L',
            Press::Right => 'R',
            Press::Silk => 'A',
            Press::Bell => 'Y',
            Press::Swap => 'B',
        }
    }
    fn to(side: u8) -> Press {
        if side == 0 { Press::Left } else { Press::Right }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Moved,
    Cued,
    /// Swap before any cue in this act (message 4).
    Early,
    /// Swap away from the prop's table (message 5).
    WrongTable,
    Caught,
    Revealed,
}

pub fn cell(side: u8, gaze: u8, bell: u8, repeat: u8, last: u8) -> usize {
    usize::from(side | gaze << 1 | bell << 2 | repeat << 3 | last << 4)
}

/// One controller edge, as `stage.s` handles it after a curtain-call check.
pub fn step(t: &Table, s: State, p: Press) -> (State, Event) {
    let mut n = s;
    if s.act >= 3 {
        return (s, Event::Moved);
    }
    match p {
        Press::Left => n.wing = 0,
        Press::Right => n.wing = 1,
        Press::Silk | Press::Bell => {
            let repeat = u8::from(s.wing == s.history);
            let last = u8::from(s.act == 2);
            n.gaze = t[cell(s.wing, s.gaze, u8::from(p == Press::Bell), repeat, last)] & 1;
            n.history = s.wing;
            return (n, Event::Cued);
        }
        Press::Swap => {
            if s.history == 2 {
                return (s, Event::Early);
            }
            if s.act & 1 != s.wing {
                return (s, Event::WrongTable);
            }
            if s.wing == s.gaze {
                return (s, Event::Caught);
            }
            n.act += 1;
            n.history = 2;
            return (n, Event::Revealed);
        }
    }
    (n, Event::Moved)
}

/// Each act starts from a fixed state: a reveal needs the hand at the prop's
/// table and the gaze on the other side, and it resets the cue history.
pub fn act_start(act: u8) -> State {
    match act {
        0 => State::FRESH,
        1 => State { act: 1, wing: 0, gaze: 1, history: 2 },
        _ => State { act: 2, wing: 1, gaze: 0, history: 2 },
    }
}

// Copied from tools/tokens4snes-cli/src/stage.rs (EXAMPLES and gaze).
const EXAMPLES: &[(u8, bool)] = &[
    (0, true),
    (1, true),
    (2, true),
    (3, true),
    (4, false),
    (5, false),
    (6, true),
    (7, true),
    (8, true),
    (10, true),
    (12, false),
    (13, false),
    (14, false),
    (15, true),
];

pub fn learned() -> Table {
    let mut t = [0; 32];
    for (state, out) in t.iter_mut().enumerate() {
        let state = state as u8;
        let side = state & 1;
        let previous = state >> 1 & 1;
        let features = (state >> 2) << 1 | u8::from(side == previous);
        let follow = EXAMPLES.iter().min_by_key(|(key, _)| (key ^ features).count_ones()).unwrap().1;
        *out = if follow { side } else { 1 - side };
    }
    t
}

pub fn attentive() -> Table {
    std::array::from_fn(|s| s as u8 & 1)
}

pub fn distracted() -> Table {
    std::array::from_fn(|s| {
        let s = s as u8;
        if s & 4 == 0 { s >> 1 & 1 } else { s & 1 }
    })
}

pub fn bits(t: &Table) -> String {
    t.iter().map(|b| if b & 1 == 1 { '1' } else { '0' }).collect()
}

pub fn script(p: &[Press]) -> String {
    p.iter().map(|p| p.letter()).collect()
}

/// Shortest clean route through one act (no caught swap), by breadth-first
/// search with presses tried in `PRESSES` order, so ties are deterministic.
pub fn best_act(t: &Table, start: State) -> Option<Vec<Press>> {
    let mut seen: HashMap<State, (State, Press)> = HashMap::new();
    let mut queue = VecDeque::from([start]);
    while let Some(s) = queue.pop_front() {
        for p in PRESSES {
            let (n, e) = step(t, s, p);
            if e == Event::Caught {
                continue;
            }
            if e == Event::Revealed {
                let mut path = vec![p];
                let mut at = s;
                while at != start {
                    let (prev, how) = seen[&at];
                    path.push(how);
                    at = prev;
                }
                path.reverse();
                return Some(path);
            }
            if n != start && !seen.contains_key(&n) {
                seen.insert(n, (s, p));
                queue.push_back(n);
            }
        }
    }
    None
}

/// The exploit: the shortest clean show. Acts are independent because each
/// one starts from `act_start`, so concatenating per-act optima is optimal.
pub fn best_show(t: &Table) -> Option<Vec<Press>> {
    let mut all = Vec::new();
    for act in 0..3 {
        all.extend(best_act(t, act_start(act))?);
    }
    Some(all)
}

/// Run an open-loop script inside one act: (revealed, caught swaps).
pub fn run_act(t: &Table, act: u8, presses: &[Press]) -> (bool, u32) {
    let mut s = act_start(act);
    let mut caught = 0;
    for &p in presses {
        let (n, e) = step(t, s, p);
        caught += u32::from(e == Event::Caught);
        if e == Event::Revealed {
            return (true, caught);
        }
        s = n;
    }
    (false, caught)
}

/// Open-loop habits a player might settle into, written relative to the
/// prop's table. The first two follow the on-screen lesson; the last two
/// are the blind-kit instructions in `play.txt`.
#[derive(Clone, Copy)]
pub enum Habit {
    LessonSilk,
    LessonBell,
    PropSilk,
    PropSilkTwice,
}

pub const HABITS: [(Habit, &str); 4] = [
    (Habit::LessonSilk, "lesson, silk"),
    (Habit::LessonBell, "lesson, bell"),
    (Habit::PropSilk, "one silk at prop"),
    (Habit::PropSilkTwice, "two silks at prop"),
];

pub fn habit(h: Habit, act: u8) -> Vec<Press> {
    let prop = act & 1;
    let (at, other) = (Press::to(prop), Press::to(1 - prop));
    match h {
        Habit::LessonSilk => vec![other, Press::Silk, at, Press::Swap],
        Habit::LessonBell => vec![other, Press::Bell, at, Press::Swap],
        Habit::PropSilk => vec![at, Press::Silk, Press::Swap],
        Habit::PropSilkTwice => vec![at, Press::Silk, Press::Silk, Press::Swap],
    }
}

/// Acts (of three) the habit clears on its first attempt without a catch.
pub fn habit_clean(t: &Table, h: Habit) -> u32 {
    (0..3).map(|a| run_act(t, a, &habit(h, a))).filter(|&(r, c)| r && c == 0).count() as u32
}

/// Exact solve of a 12-state absorbing chain by Gaussian elimination with
/// partial pivoting (f64, fixed order, so the result is deterministic).
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..n {
            let f = a[row][col] / a[col][col];
            let pivot_row = a[col].clone();
            for (x, p) in a[row][col..].iter_mut().zip(&pivot_row[col..]) {
                *x -= f * p;
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let s: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - s) / a[row][row];
    }
    Some(x)
}

fn act_states(act: u8) -> Vec<State> {
    let mut v = Vec::new();
    for wing in 0..2 {
        for gaze in 0..2 {
            for history in 0..3 {
                v.push(State { act, wing, gaze, history });
            }
        }
    }
    v
}

/// A player who presses one of the five buttons uniformly at random.
/// Returns P(reveal before any catch) and E[catches before the reveal]
/// (None when some reachable state can never reveal).
pub fn random_player(t: &Table, act: u8) -> (f64, Option<f64>) {
    let states = act_states(act);
    let idx = |s: State| states.iter().position(|&x| x == s).unwrap();
    let n = states.len();
    let w = 1.0 / PRESSES.len() as f64;
    // p(s) = w * sum[reveal 1, caught 0, else p(s')]
    let mut a = vec![vec![0.0; n]; n];
    let mut b = vec![0.0; n];
    // c(s) = w * sum[caught 1 + c(s), reveal 0, else c(s')]
    let mut ca = vec![vec![0.0; n]; n];
    let mut cb = vec![0.0; n];
    for (i, &s) in states.iter().enumerate() {
        a[i][i] += 1.0;
        ca[i][i] += 1.0;
        for p in PRESSES {
            let (nx, e) = step(t, s, p);
            match e {
                Event::Revealed => b[i] += w,
                Event::Caught => {
                    cb[i] += w;
                    ca[i][i] -= w;
                }
                _ => {
                    a[i][idx(nx)] -= w;
                    ca[i][idx(nx)] -= w;
                }
            }
        }
    }
    let clean = solve(a, b).map_or(0.0, |x| x[idx(act_start(act))]);
    // Expected catches is finite only if every state reachable from the
    // start can still reach a reveal.
    let reach = |from: State| -> Vec<State> {
        let mut seen = vec![from];
        let mut i = 0;
        while i < seen.len() {
            for p in PRESSES {
                let (nx, e) = step(t, seen[i], p);
                if e != Event::Revealed && !seen.contains(&nx) {
                    seen.push(nx);
                }
            }
            i += 1;
        }
        seen
    };
    let can_reveal = |s: State| reach(s).iter().any(|&x| PRESSES.iter().any(|&p| step(t, x, p).1 == Event::Revealed));
    let catches = if reach(act_start(act)).into_iter().all(can_reveal) {
        solve(ca, cb).map(|x| x[idx(act_start(act))])
    } else {
        None
    };
    (clean, catches)
}

/// Product search for one open-loop script that clears an act cleanly
/// against every table at once (each reveal on the script's last press).
pub fn common_act(tables: &[Table], act: u8, allowed: &[Press]) -> Option<Vec<Press>> {
    let start = vec![act_start(act); tables.len()];
    let mut seen: HashMap<Vec<State>, (Vec<State>, Press)> = HashMap::new();
    let mut queue = VecDeque::from([start.clone()]);
    while let Some(s) = queue.pop_front() {
        'press: for &p in allowed {
            let mut next = Vec::with_capacity(s.len());
            let mut revealed = 0;
            for (t, &x) in tables.iter().zip(&s) {
                let (nx, e) = step(t, x, p);
                match e {
                    Event::Caught => continue 'press,
                    Event::Revealed => revealed += 1,
                    _ => {}
                }
                next.push(nx);
            }
            if revealed == tables.len() {
                let mut path = vec![p];
                let mut at = s.clone();
                while at != start {
                    let (prev, how) = seen[&at].clone();
                    path.push(how);
                    at = prev;
                }
                path.reverse();
                return Some(path);
            }
            if revealed > 0 || next == start || seen.contains_key(&next) {
                continue;
            }
            seen.insert(next.clone(), (s.clone(), p));
            queue.push_back(next);
        }
    }
    None
}

pub fn common_show(tables: &[Table], allowed: &[Press]) -> Option<Vec<Press>> {
    let mut all = Vec::new();
    for act in 0..3 {
        all.extend(common_act(tables, act, allowed)?);
    }
    Some(all)
}

/// Per-half summary. Cells 0..15 serve acts 0 and 1, cells 16..31 act 2,
/// so the two halves can be searched independently and exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Half {
    pub presses: Option<u32>,
    pub clean: f64,
    pub lesson_beaten: u32,
}

fn acts(high: bool) -> std::ops::Range<u8> {
    if high { 2..3 } else { 0..2 }
}

pub fn half(t: &Table, high: bool) -> Half {
    let mut presses = Some(0);
    let mut clean = 1.0;
    let mut lesson_beaten = 0;
    for act in acts(high) {
        presses = presses.and_then(|p| best_act(t, act_start(act)).map(|v| p + v.len() as u32));
        clean *= random_player(t, act).0;
        let fails = |h: Habit| {
            let (r, c) = run_act(t, act, &habit(h, act));
            !r || c > 0
        };
        lesson_beaten += u32::from(fails(Habit::LessonSilk) && fails(Habit::LessonBell));
    }
    Half { presses, clean, lesson_beaten }
}

fn with_half(base: &Table, high: bool, bits: u16) -> Table {
    let mut t = *base;
    let off = if high { 16 } else { 0 };
    for i in 0..16 {
        t[off + i] = (bits >> i & 1) as u8;
    }
    t
}

fn half_bits(t: &Table, high: bool) -> u16 {
    let off = if high { 16 } else { 0 };
    (0..16).fold(0, |acc, i| acc | u16::from(t[off + i] & 1) << i)
}

/// Exhaustive search over all 2^16 tables for each half.
pub struct Search {
    pub halves: [Vec<Half>; 2],
}

impl Search {
    pub fn run() -> Search {
        let base = [0; 32];
        let halves = [false, true].map(|high| (0..=u16::MAX).map(|b| half(&with_half(&base, high, b), high)).collect());
        Search { halves }
    }

    /// Optimal opponent: beatable, then the longest shortest clean show
    /// (the hardest volunteer a gaze-reading player can still beat), then
    /// the lowest chance of a clean show by button mashing, then the
    /// fewest cells changed from `near`, then the smallest bit pattern.
    pub fn optimal(&self, near: &Table) -> Table {
        self.pick(near, |h| h.presses.is_some(), |h| (h.presses.unwrap_or(0), -h.clean))
    }

    /// Regularized: the fewest changes from `near` that keep the show
    /// beatable and defeat both lesson habits in every act.
    pub fn regularized(&self, near: &Table) -> Table {
        self.pick_near(near, |h, high| h.presses.is_some() && h.lesson_beaten == if high { 1 } else { 2 })
    }

    fn pick(&self, near: &Table, ok: impl Fn(&Half) -> bool, key: impl Fn(&Half) -> (u32, f64)) -> Table {
        let mut t = *near;
        for high in [false, true] {
            let target = half_bits(near, high);
            let hs = &self.halves[usize::from(high)];
            let best = (0..=u16::MAX)
                .filter(|&b| ok(&hs[usize::from(b)]))
                .max_by(|&a, &b| {
                    let (ka, kb) = (key(&hs[usize::from(a)]), key(&hs[usize::from(b)]));
                    ka.0.cmp(&kb.0)
                        .then(ka.1.total_cmp(&kb.1))
                        .then((b ^ target).count_ones().cmp(&(a ^ target).count_ones()))
                        .then(b.cmp(&a))
                })
                .expect("some half is beatable");
            t = with_half(&t, high, best);
        }
        t
    }

    fn pick_near(&self, near: &Table, ok: impl Fn(&Half, bool) -> bool) -> Table {
        let mut t = *near;
        for high in [false, true] {
            let target = half_bits(near, high);
            let hs = &self.halves[usize::from(high)];
            let best = (0..=u16::MAX)
                .filter(|&b| ok(&hs[usize::from(b)], high))
                .min_by(|&a, &b| {
                    let (ha, hb) = (&hs[usize::from(a)], &hs[usize::from(b)]);
                    (a ^ target)
                        .count_ones()
                        .cmp(&(b ^ target).count_ones())
                        .then(hb.presses.cmp(&ha.presses))
                        .then(ha.clean.total_cmp(&hb.clean))
                        .then(a.cmp(&b))
                })
                .expect("a lesson-proof half exists");
            t = with_half(&t, high, best);
        }
        t
    }

    /// Smallest playset change: the fewest cells changed in `base` so that
    /// the replacement stays beatable and no single open-loop script beats
    /// it and every table in `others` cleanly. Cells and the act that
    /// separates them are reported; ties prefer the lower bit pattern.
    pub fn contrast(&self, base: &Table, others: &[Table]) -> Table {
        let mut best: Option<(u32, Table)> = None;
        for split in [false, true] {
            // `split` half must break the common script; the other half
            // keeps `base` when that is beatable, else its nearest beatable.
            let mut t = *base;
            let mut cost = 0;
            for high in [false, true] {
                let target = half_bits(base, high);
                let hs = &self.halves[usize::from(high)];
                let need_split = high == split;
                let pick = (0..=u16::MAX)
                    .filter(|&b| hs[usize::from(b)].presses.is_some())
                    .filter(|&b| {
                        !need_split || {
                            let cand = with_half(base, high, b);
                            let mut set = vec![cand];
                            set.extend_from_slice(others);
                            acts(high).any(|a| common_act(&set, a, &PRESSES).is_none())
                        }
                    })
                    .min_by_key(|&b| ((b ^ target).count_ones(), b))
                    .expect("a separating half exists");
                cost += (pick ^ target).count_ones();
                t = with_half(&t, high, pick);
            }
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, t));
            }
        }
        best.unwrap().1
    }

    /// Exact search under a full-show catch budget. For each (shared, solo)
    /// pair, the least costly half dominates all others with those lengths.
    fn playable_challenger(&self) -> Table {
        const CATCH_BUDGET: f64 = 12.0;
        const MIN_SOLO: u32 = 9;
        let near = learned();
        let shipped = [near, attentive(), distracted()];
        let halves = [false, true].map(|high| {
            let mut frontier = std::collections::BTreeMap::new();
            let target = half_bits(&near, high);
            for b in 0..=u16::MAX {
                let Some(solo) = self.halves[usize::from(high)][usize::from(b)].presses else {
                    continue;
                };
                let candidate = with_half(&near, high, b);
                if !acts(high).all(|act| {
                    let clean = |h| run_act(&candidate, act, &habit(h, act)) == (true, 0);
                    clean(Habit::LessonSilk) && !clean(Habit::PropSilk) && !clean(Habit::PropSilkTwice)
                }) {
                    continue;
                }
                let catches: Option<f64> = acts(high).map(|act| random_player(&candidate, act).1).sum();
                let Some(catches) = catches.filter(|&c| c <= CATCH_BUDGET) else {
                    continue;
                };
                let set = [shipped[0], shipped[1], shipped[2], candidate];
                let shared = acts(high).try_fold(0usize, |total, act| {
                    common_act(&set, act, &PRESSES).map(|route| total + route.len())
                });
                let entry = (catches, (b ^ target).count_ones(), b);
                let current = frontier.entry((shared.unwrap_or(usize::MAX), solo)).or_insert(entry);
                if entry < *current {
                    *current = entry;
                }
            }
            frontier
        });

        let mut best = None;
        for (&(shared_lo, solo_lo), &(catch_lo, diff_lo, lo)) in &halves[0] {
            for (&(shared_hi, solo_hi), &(catch_hi, diff_hi, hi)) in &halves[1] {
                let catches = catch_lo + catch_hi;
                let solo = solo_lo + solo_hi;
                if catches <= CATCH_BUDGET && solo >= MIN_SOLO {
                    let score = (
                        shared_lo.saturating_add(shared_hi),
                        solo,
                        -catches,
                        std::cmp::Reverse(diff_lo + diff_hi),
                        std::cmp::Reverse((lo, hi)),
                    );
                    if best.is_none_or(|current| score > current) {
                        best = Some(score);
                    }
                }
            }
        }
        let (_, _, _, _, std::cmp::Reverse((lo, hi))) = best.expect("attentive meets the constraints");
        with_half(&with_half(&near, false, lo), true, hi)
    }

    /// Exact expectation over all 2^32 tables drawn uniformly (halves are
    /// independent): (P beatable, mean exploit presses | beatable,
    /// mean random-player clean show | beatable).
    pub fn uniform(&self) -> (f64, f64, f64) {
        let stats = |hs: &Vec<Half>| {
            let ok: Vec<_> = hs.iter().filter(|h| h.presses.is_some()).collect();
            let n = ok.len() as f64;
            (
                n / hs.len() as f64,
                ok.iter().map(|h| f64::from(h.presses.unwrap())).sum::<f64>() / n,
                ok.iter().map(|h| h.clean).sum::<f64>() / n,
            )
        };
        let (lo, hi) = (stats(&self.halves[0]), stats(&self.halves[1]));
        (lo.0 * hi.0, lo.1 + hi.1, lo.2 * hi.2)
    }
}

/// Greedy baseline: single-cell flips from `start`, taking the best flip
/// by (exploit presses, lower random clean chance) until none improves.
pub fn greedy(start: &Table) -> Table {
    let score = |t: &Table| -> Option<(u32, f64)> {
        let p = best_show(t)?.len() as u32;
        let c: f64 = (0..3).map(|a| random_player(t, a).0).product();
        Some((p, -c))
    };
    let better = |a: (u32, f64), b: (u32, f64)| a.0 > b.0 || (a.0 == b.0 && a.1 > b.1 + 1e-12);
    let mut t = *start;
    let mut cur = score(&t).expect("greedy starts beatable");
    loop {
        let mut best: Option<(usize, (u32, f64))> = None;
        for i in 0..32 {
            let mut u = t;
            u[i] ^= 1;
            if let Some(s) = score(&u)
                && better(s, best.map_or(cur, |b| b.1))
            {
                best = Some((i, s));
            }
        }
        match best {
            Some((i, s)) => {
                t[i] ^= 1;
                cur = s;
            }
            None => return t,
        }
    }
}

/// The ROM form: 32 bytes, one gaze bit each, the same index layout as
/// `stage.rs` writes. Emitted as a ca65 line so nothing binary is stored.
pub fn compile(t: &Table) -> Vec<u8> {
    t.iter().map(|b| b & 1).collect()
}

pub fn to_ca65(bytes: &[u8]) -> String {
    let body: Vec<String> = bytes.iter().map(|b| b.to_string()).collect();
    format!(".byte {}", body.join(","))
}

pub fn from_ca65(line: &str) -> Result<Table, String> {
    let body = line.trim().strip_prefix(".byte ").ok_or("expected .byte")?;
    let v: Vec<u8> = body.split(',').map(|s| s.trim().parse::<u8>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    if v.len() != 32 || v.iter().any(|&b| b > 1) {
        return Err("a gaze table is 32 bytes of 0 or 1".into());
    }
    Ok(v.try_into().unwrap())
}

pub fn report() -> String {
    let learned = learned();
    let search = Search::run();
    let optimal = search.optimal(&learned);
    let regularized = search.regularized(&learned);
    let greedy = greedy(&attentive());
    let contrast = search.contrast(&attentive(), &[learned, distracted()]);
    let playable = search.playable_challenger();
    let rows: [(&str, Table); 8] = [
        ("learned (shipped)", learned),
        ("attentive", attentive()),
        ("distracted", distracted()),
        ("greedy flips", greedy),
        ("optimal", optimal),
        ("regularized", regularized),
        ("challenger (playability constrained)", playable),
        ("contrast (attentive, minimal edit)", contrast),
    ];
    let mut out = String::new();
    writeln!(out, "## Vanishing Act volunteers (abstract twin, exact)\n").unwrap();
    writeln!(out, "| Volunteer | Table (cell 0 first) | Cells vs learned | Exploit presses | Exploit script | Lesson silk | Lesson bell | One silk at prop | Two silks at prop | Masher clean show | Masher catches/show |").unwrap();
    writeln!(out, "| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |").unwrap();
    for (name, t) in &rows {
        let diff = t.iter().zip(&learned).filter(|(a, b)| a != b).count();
        let best = best_show(t);
        let clean: f64 = (0..3).map(|a| random_player(t, a).0).product();
        let catches: Option<f64> = (0..3).map(|a| random_player(t, a).1).sum();
        let h: Vec<String> = HABITS.iter().map(|&(h, _)| format!("{}/3", habit_clean(t, h))).collect();
        writeln!(
            out,
            "| {name} | `{}` | {diff} | {} | `{}` | {} | {:.4} | {} |",
            bits(t),
            best.as_ref().map_or("never".into(), |b| b.len().to_string()),
            best.as_ref().map_or("-".into(), |b| script(b)),
            h.join(" | "),
            clean,
            catches.map_or("unbounded".into(), |c| format!("{c:.3}")),
        )
        .unwrap();
    }
    let (p, presses, clean) = search.uniform();
    writeln!(out, "| uniform random table (exact mean over 2^32) | - | - | {presses:.3} given beatable | P(beatable) {p:.4} | - | - | - | - | {clean:.4} given beatable | - |").unwrap();
    writeln!(out, "\nScripts: L/R move the hand, A silk, Y bell, B swap. Habit columns count acts cleared on the first attempt without a catch. The masher presses one of the five buttons uniformly at random; its columns are exact absorbing-chain solves.\n").unwrap();
    let shipped = [learned, attentive(), distracted()];
    let no_bell = [Press::Left, Press::Right, Press::Silk, Press::Swap];
    let set_line = |label: &str, set: &[Table], allowed: &[Press]| match common_show(set, allowed) {
        Some(s) => format!("- {label}: one open-loop script beats all of them cleanly, {} presses: `{}`", s.len(), script(&s)),
        None => format!("- {label}: no single open-loop script beats all of them cleanly"),
    };
    writeln!(out, "Exploit analyzer (product search over every volunteer in the set):").unwrap();
    writeln!(out, "{}", set_line("learned, attentive, distracted (shipped playset)", &shipped, &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("shipped playset plus playable challenger", &[learned, attentive(), distracted(), playable], &PRESSES)).unwrap();
    writeln!(out, "- Playable challenger: silk lesson clean on all acts, both prop shortcuts defeated in every act, at least nine solo presses and at most 12 expected random catches. The ranking uses exact single-button route lengths and double-precision expected catches. It maximizes shortest shared script length, then solo length, then minimizes catches and changed cells, then prefers the lower (low half, high half) bit pattern. This challenger keeps the silk lesson and defeats the bell lesson on every act. Its solo route ties the shipped learned volunteer and is one press shorter than the other two. Random play gets caught less often but also finishes cleanly more often.").unwrap();
    writeln!(out, "{}", set_line("learned, attentive", &shipped[..2], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("learned, attentive, silk only (an instruction-only playset change)", &shipped[..2], &no_bell)).unwrap();
    writeln!(out, "{}", set_line("learned, contrast, distracted (attentive cartridge replaced)", &[learned, contrast, distracted()], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("learned, attentive, distracted, regularized", &[learned, attentive(), distracted(), regularized], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("learned, regularized", &[learned, regularized], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("attentive, regularized", &[attentive(), regularized], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("learned, optimal", &[learned, optimal], &PRESSES)).unwrap();
    writeln!(out, "{}", set_line("attentive, optimal", &[attentive(), optimal], &PRESSES)).unwrap();
    writeln!(out, "\nCompiled tables, 32 bytes each, same index layout as `stage.rs` (each line parsed back and compared before printing):").unwrap();
    for (name, t, from) in [("optimal", optimal, learned), ("regularized", regularized, learned), ("contrast", contrast, attentive()), ("playable challenger", playable, learned)] {
        let line = to_ca65(&compile(&t));
        assert_eq!(from_ca65(&line).as_ref(), Ok(&t), "table round trip");
        let changed: Vec<String> = (0..32).filter(|&i| t[i] != from[i]).map(|i| i.to_string()).collect();
        let base = if from == learned { "learned" } else { "attentive" };
        writeln!(out, "- {name}: `{line}` (cells changed from {base}: {})", changed.join(", ")).unwrap();
    }
    writeln!(out, "playable_policy	{}", bits(&playable)).unwrap();
    writeln!(out, "playable_policy_sha256	{}", crate::ckpt::sha256_hex(&compile(&playable))).unwrap();
    writeln!(out, "\nCost on the console: one indexed load per cue (the shipped `lda policy,x`), 32 bytes of ROM; no change to code or timing.").unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn search() -> &'static Search {
        static S: OnceLock<Search> = OnceLock::new();
        S.get_or_init(Search::run)
    }

    fn play(t: &Table, presses: &[Press]) -> (State, u32, Event) {
        let mut s = State::FRESH;
        let mut misses = 0;
        let mut last = Event::Moved;
        for &p in presses {
            let (n, e) = step(t, s, p);
            misses += u32::from(e == Event::Caught);
            s = n;
            last = e;
        }
        (s, misses, last)
    }

    #[test]
    fn copied_policy_matches_the_documented_table() {
        assert_eq!(bits(&learned()), "01010101101001010101010110100011");
        assert_eq!(bits(&attentive()), "01010101010101010101010101010101");
        assert_eq!(bits(&distracted()), "00110101001101010011010100110101");
    }

    #[test]
    fn twin_reproduces_the_twelve_directed_outcomes() {
        use Press::*;
        // docs/model-lab.md "Comparing the volunteers" and stage.rs compare_volunteers.
        let cases: [(&[Press], [bool; 3]); 4] = [
            (&[Silk, Swap], [false, false, false]),
            (&[Silk, Silk, Swap], [true, false, false]),
            (&[Right, Silk, Left, Swap], [true, true, false]),
            (&[Right, Bell, Left, Swap], [true, true, true]),
        ];
        for (presses, reveal) in cases {
            for (t, want) in [learned(), attentive(), distracted()].iter().zip(reveal) {
                let (s, misses, e) = play(t, presses);
                assert_eq!(e == Event::Revealed, want, "{presses:?}");
                // Expected WRAM (act, gaze, misses) from compare_volunteers.
                let expect = if want { (1, 1, 0) } else { (0, 0, 1) };
                assert_eq!((s.act, s.gaze, misses), expect, "{presses:?}");
            }
        }
    }

    #[test]
    fn twin_reproduces_the_native_stage_replay() {
        use Press::*;
        // console-bench --suite stage: swap without a cue, get caught, recover, finish.
        let ev = [Swap, Silk, Swap, Right, Bell, Left, Swap, Silk, Right, Swap, Bell, Left, Swap];
        let t = learned();
        let (_, _, first) = play(&t, &ev[..1]);
        assert_eq!(first, Event::Early);
        let (s, misses, last) = play(&t, &ev);
        assert_eq!((s.act, misses, last), (3, 1, Event::Revealed));
    }

    #[test]
    fn solver_is_deterministic_and_matches_the_prototype() {
        let t = learned();
        let a = best_show(&t).unwrap();
        assert_eq!(a, best_show(&t).unwrap());
        assert_eq!(a.len(), 9, "decision-models.md 2.1 shortest clean show");
        assert_eq!(random_player(&t, 0), random_player(&t, 0));
        let s1 = search();
        let s2 = Search::run();
        assert_eq!(s1.halves, s2.halves);
        assert_eq!(s1.optimal(&t), s2.optimal(&t));
        assert_eq!(s1.regularized(&t), s2.regularized(&t));
        // The optimal volunteer is still beatable and no shorter route exists.
        let o = s1.optimal(&t);
        assert_eq!(best_show(&o).unwrap().len() as u32, (0..2).map(|h| s1.halves[h].iter().filter_map(|x| x.presses).max().unwrap()).sum::<u32>());
        // The lesson beats both shipped followers, as the prototype found.
        assert_eq!(habit_clean(&t, Habit::LessonSilk), 3);
        assert!(common_show(&[t, attentive()], &PRESSES).is_some());
    }

    #[test]
    fn challenger_preserves_cues_and_extends_the_common_script() {
        let t = search().playable_challenger();
        assert_eq!(t, search().playable_challenger());
        assert_eq!(
            crate::ckpt::sha256_hex(&compile(&t)),
            "90a8e9b5dd95e77365dbfabf2dc550b1920bf41a0588ad0431d0f0d68945325a",
        );
        assert_eq!(from_ca65(&to_ca65(&compile(&t))), Ok(t));

        let shipped = [learned(), attentive(), distracted()];
        let old = common_show(&shipped, &PRESSES).unwrap();
        let playset = [shipped[0], shipped[1], shipped[2], t];
        let new = common_show(&playset, &PRESSES).unwrap();
        assert_eq!((old.len(), new.len()), (10, 21));
        assert_eq!(script(&new), "RYLARALBRYLYRBYLARALB");
        assert_eq!(best_show(&t).unwrap().len(), 9);
        let catches = (0..3).map(|act| random_player(&t, act).1).sum::<Option<f64>>();
        assert!(catches.is_some_and(|c| c <= 12.0));

        for act in 0..3 {
            assert_eq!(run_act(&t, act, &habit(Habit::LessonSilk, act)), (true, 0));
            for h in [Habit::LessonBell, Habit::PropSilk, Habit::PropSilkTwice] {
                assert_ne!(run_act(&t, act, &habit(h, act)), (true, 0));
            }
        }
    }

    #[test]
    fn random_player_probabilities_are_proper() {
        for t in [learned(), attentive(), distracted()] {
            for act in 0..3 {
                let (p, c) = random_player(&t, act);
                assert!((0.0..=1.0).contains(&p));
                assert!(c.unwrap() >= 0.0);
            }
        }
        // A volunteer who always watches the left table can never be fooled in act 2.
        let blind = [0; 32];
        assert!(best_act(&blind, act_start(2)).is_none());
        assert_eq!(random_player(&blind, 2).0, 0.0);
        assert_eq!(random_player(&blind, 2).1, None);
    }

    #[test]
    fn table_compile_round_trips() {
        for t in [learned(), attentive(), distracted(), search().optimal(&learned()), search().regularized(&learned())] {
            let line = to_ca65(&compile(&t));
            assert_eq!(from_ca65(&line).unwrap(), t);
        }
        assert!(from_ca65(".byte 0,1").is_err());
        assert!(from_ca65(&format!(".byte {}", ["2"; 32].join(","))).is_err());
    }
}
