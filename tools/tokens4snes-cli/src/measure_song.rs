//! The rule-based songwriter and the song compiler, as an integer reference.
//!
//! The 65816 runs the same stages from the same ROM tables. This module is
//! the host oracle: the console bench compares the cartridge's 48-byte song
//! recipe and its compiled SPC700 song image against these functions.
//!
//! Nothing here is learned. A seeded 16-bit LFSR picks among authored
//! options, and fixed music rules check and revise the draft. A future
//! songwriter model (issue #83) can replace any stage that fills a recipe
//! field, because the recipe, not the stage, is what the compiler reads.
use super::words::{self, TOPICS};

pub(super) const RECIPE_BYTES: usize = 48;
pub(super) const RECIPE_VERSION: u8 = 1;
/// Song image layout shared with the SPC700 driver and the 65816 compiler.
pub(super) const HEADER: usize = 16;
pub(super) const PHRASES: usize = 0x120;
pub(super) const PHRASE_BYTES: usize = 16;
pub(super) const PHRASE_COUNT: usize = 17;
pub(super) const LINE_MAP: usize = PHRASES + PHRASE_COUNT * PHRASE_BYTES;
pub(super) const IMAGE_BYTES: usize = LINE_MAP + PHRASE_COUNT + 1;
pub(super) const MAX_BARS: usize = (PHRASES - HEADER) / 4;
/// Melody degrees index the major pentatonic over two octaves.
pub(super) const PENTA: [u8; 9] = [0, 2, 4, 7, 9, 12, 14, 16, 19];
pub(super) const TOP_DEGREE: u8 = 8;

/// Chord as semitones above the key and triad quality (0 major, 1 minor).
#[derive(Clone, Copy)]
pub(super) struct Chord(pub u8, pub u8);
const fn ch(semi: u8, minor: u8) -> Chord {
    Chord(semi, minor)
}
/// Global progression table. Four chords, one per bar.
pub(super) const PROGRESSIONS: [[Chord; 4]; 12] = [
    [ch(0, 0), ch(7, 0), ch(9, 1), ch(5, 0)],  // 0 I V vi IV
    [ch(0, 0), ch(9, 1), ch(5, 0), ch(7, 0)],  // 1 I vi IV V
    [ch(9, 1), ch(5, 0), ch(0, 0), ch(7, 0)],  // 2 vi IV I V
    [ch(0, 0), ch(5, 0), ch(9, 1), ch(7, 0)],  // 3 I IV vi V
    [ch(5, 0), ch(0, 0), ch(7, 0), ch(9, 1)],  // 4 IV I V vi
    [ch(0, 0), ch(4, 1), ch(5, 0), ch(7, 0)],  // 5 I iii IV V
    [ch(2, 1), ch(7, 0), ch(0, 0), ch(9, 1)],  // 6 ii V I vi
    [ch(0, 0), ch(10, 0), ch(5, 0), ch(0, 0)], // 7 I bVII IV I
    [ch(9, 1), ch(7, 0), ch(5, 0), ch(7, 0)],  // 8 vi V IV V
    [ch(9, 1), ch(5, 0), ch(7, 0), ch(7, 0)],  // 9 bridge vi IV V V
    [ch(5, 0), ch(7, 0), ch(4, 1), ch(9, 1)],  // 10 bridge IV V iii vi
    [ch(2, 1), ch(5, 0), ch(7, 0), ch(7, 0)],  // 11 bridge ii IV V V
];
pub(super) const VERSE_PROGS: [[u8; 4]; 3] = [[0, 1, 3, 5], [1, 2, 5, 6], [7, 2, 8, 0]];
pub(super) const CHORUS_PROGS: [[u8; 4]; 3] = [[4, 0, 3, 1], [4, 0, 8, 3], [4, 7, 0, 8]];
pub(super) const BRIDGE_PROGS: [u8; 3] = [9, 10, 11];
/// Guitar-friendly keys by feel, as pitch classes (C = 0).
pub(super) const KEYS: [[u8; 5]; 3] = [[7, 2, 0, 9, 4], [4, 9, 2, 7, 0], [4, 9, 2, 7, 4]];
/// Ticks of 2 ms per sixteenth note: the first value plus a draw over the span.
pub(super) const TEMPO: [[u8; 2]; 3] = [[92, 13], [80, 11], [66, 9]];
pub(super) const VERSE_CONTOURS: [[u8; 12]; 4] = [
    [2, 2, 3, 2, 1, 0, 1, 2, 2, 1, 0, 1],
    [0, 1, 2, 2, 3, 3, 2, 1, 2, 3, 2, 1],
    [3, 3, 2, 1, 2, 3, 4, 3, 2, 1, 1, 0],
    [1, 2, 3, 4, 3, 2, 1, 2, 3, 2, 1, 0],
];
pub(super) const CHORUS_CONTOURS: [[u8; 12]; 4] = [
    [5, 5, 4, 3, 4, 5, 6, 5, 4, 3, 4, 5],
    [3, 4, 5, 5, 6, 5, 4, 3, 4, 5, 4, 3],
    [7, 6, 5, 4, 5, 6, 5, 4, 3, 4, 5, 4],
    [4, 5, 6, 7, 6, 5, 4, 5, 6, 5, 4, 3],
];
pub(super) const BRIDGE_CONTOURS: [[u8; 12]; 2] = [
    [4, 4, 3, 2, 3, 4, 5, 4, 3, 2, 2, 1],
    [6, 5, 4, 3, 4, 3, 2, 3, 4, 3, 2, 1],
];
/// Sung rhythm over two bars of sixteenths, one onset per syllable.
/// Verses start after the downbeat; choruses land on it. Beat four of the
/// second bar stays empty so the band can answer.
pub(super) const VERSE_RHYTHMS: [[u8; 11]; 7] = [
    [2, 6, 8, 16, 24, 0, 0, 0, 0, 0, 0],
    [2, 4, 8, 12, 16, 24, 0, 0, 0, 0, 0],
    [2, 4, 6, 8, 12, 16, 24, 0, 0, 0, 0],
    [2, 4, 6, 8, 10, 12, 16, 24, 0, 0, 0],
    [2, 4, 6, 8, 10, 12, 16, 20, 24, 0, 0],
    [2, 4, 6, 8, 10, 12, 14, 16, 18, 24, 0],
    [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 24],
];
pub(super) const CHORUS_RHYTHMS: [[u8; 11]; 7] = [
    [0, 4, 8, 16, 24, 0, 0, 0, 0, 0, 0],
    [0, 4, 8, 12, 16, 24, 0, 0, 0, 0, 0],
    [0, 2, 4, 8, 12, 16, 24, 0, 0, 0, 0],
    [0, 2, 4, 8, 10, 12, 16, 24, 0, 0, 0],
    [0, 2, 4, 8, 10, 12, 16, 20, 24, 0, 0],
    [0, 2, 4, 6, 8, 10, 12, 16, 20, 24, 0],
    [0, 2, 4, 6, 8, 10, 12, 16, 18, 20, 24],
];
/// One-bar lick rhythms for the songwriter's own hook.
pub(super) const LICK_RHYTHMS: [u16; 3] = [0x1555, 0x0d55, 0x1515];
/// For a lick from the pad: rising, falling or level picks a topic pair.
pub(super) const LICK_TOPICS: [[u8; 2]; 3] = [[4, 1], [0, 3], [2, 5]];
/// Strum, drum, bass pattern and dynamic for each feel and section kind:
/// intro, verse, chorus, bridge, solo, outro.
pub(super) const ARRANGEMENT: [[[u8; 4]; 6]; 3] = [
    [
        [3, 0, 0, 0],
        [1, 4, 1, 1],
        [2, 1, 2, 2],
        [10, 4, 1, 1],
        [1, 1, 2, 1],
        [3, 0, 1, 0],
    ],
    [
        [11, 0, 0, 0],
        [4, 4, 2, 1],
        [5, 2, 4, 2],
        [11, 4, 1, 1],
        [5, 2, 4, 2],
        [4, 0, 1, 0],
    ],
    [
        [6, 0, 3, 1],
        [6, 3, 3, 1],
        [7, 3, 3, 2],
        [6, 4, 1, 1],
        [9, 3, 3, 2],
        [7, 3, 3, 2],
    ],
];
pub(super) const FILL: [u8; 3] = [7, 7, 5];
/// Ticks between neighbouring strings in a strum.
pub(super) const STAGGER: [u8; 3] = [3, 2, 2];
pub(super) const CRASH: [u8; 3] = [1, 6, 6];
pub(super) const FEEL_NAMES: [&str; 3] = [
    "STEEL STRING STRUM",
    "CLEAN ELECTRIC PICKING",
    "DRIVEN ELECTRIC CHUGS",
];
/// Section kinds in the form, with bar counts.
const INTRO: u8 = 0;
const VERSE: u8 = 1;
const CHORUS: u8 = 2;
const BRIDGE: u8 = 3;
const SOLO: u8 = 4;
const OUTRO: u8 = 5;

pub(super) struct Lfsr(pub u16);
impl Lfsr {
    pub fn next(&mut self) -> u16 {
        let lsb = self.0 & 1;
        self.0 >>= 1;
        if lsb != 0 {
            self.0 ^= 0xb400;
        }
        self.0
    }
    /// A value in 0..n from the low byte, as the 65816 multiplier computes it.
    pub fn draw(&mut self, n: u8) -> u8 {
        ((u16::from(self.next() as u8) * u16::from(n)) >> 8) as u8
    }
}

/// Where the idea came from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Idea {
    Own,
    Word(u8),
    /// Up to eight pentatonic degrees and their onset steps in one bar.
    Lick(Vec<(u8, u8)>),
}

/// One notebook page, shown in order on the cartridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Topic,
    Title,
    Feel,
    Chords,
    Melody,
    Lyrics,
    /// A failed check and its fix. Codes: 1..=4 rhyme in verse one, verse
    /// two, chorus, bridge; 5 a chorus that sat too low. `line` is the slot
    /// rewritten (record offset) or zero for the lift.
    Critique {
        check: u8,
        slot: u8,
    },
    Clean,
    Ready,
}

pub(crate) struct Song {
    pub recipe: [u8; RECIPE_BYTES],
    pub stages: Vec<Stage>,
    /// The generator state after writing: the next song's seed.
    pub next: u16,
}

impl Stage {
    /// The page code the cartridge stores: 0..=5 the drafting pages, 16 plus
    /// the check for a fix, 7 a clean read, 8 ready.
    pub fn code(&self) -> [u8; 2] {
        match *self {
            Stage::Topic => [0, 0],
            Stage::Title => [1, 0],
            Stage::Feel => [2, 0],
            Stage::Chords => [3, 0],
            Stage::Melody => [4, 0],
            Stage::Lyrics => [5, 0],
            Stage::Critique { check, slot } => [16 + check, slot],
            Stage::Clean => [7, 0],
            Stage::Ready => [8, 0],
        }
    }
}

// Recipe byte offsets.
pub(super) const R_SOURCE: usize = 1;
pub(super) const R_SEED: usize = 2;
pub(super) const R_TOPIC: usize = 4;
pub(super) const R_TITLE: usize = 5;
pub(super) const R_FEEL: usize = 6;
pub(super) const R_KEY: usize = 7;
pub(super) const R_TEMPO: usize = 8;
pub(super) const R_VPROG: usize = 9;
pub(super) const R_CPROG: usize = 10;
pub(super) const R_BPROG: usize = 11;
pub(super) const R_VCON: usize = 12;
pub(super) const R_CCON: usize = 13;
pub(super) const R_BCON: usize = 14;
pub(super) const R_LIFT: usize = 15;
pub(super) const R_LICK_N: usize = 16;
pub(super) const R_LICK_MASK: usize = 17;
pub(super) const R_LICK: usize = 19;
pub(super) const R_VERSE1: usize = 27;
pub(super) const R_VERSE2: usize = 31;
pub(super) const R_CHORUS: usize = 35;
pub(super) const R_BRIDGE: usize = 38;
pub(super) const R_REVISIONS: usize = 40;
pub(super) const R_LAST_FIX: usize = 41;

fn pick(rng: &mut Lfsr, used: &mut [bool; 23], range: std::ops::Range<usize>) -> u8 {
    let free: Vec<usize> = range.filter(|&i| !used[i]).collect();
    let k = rng.draw(free.len() as u8) as usize;
    used[free[k]] = true;
    free[k] as u8
}

fn peak(values: &[u8]) -> u8 {
    values.iter().copied().max().unwrap_or(0)
}

/// The chorus melody degrees: the hook lick first, then the contour.
pub(super) fn chorus_degrees(recipe: &[u8]) -> [u8; 12] {
    let mut out = CHORUS_CONTOURS[usize::from(recipe[R_CCON])];
    let n = usize::from(recipe[R_LICK_N]);
    out[..n].copy_from_slice(&recipe[R_LICK..R_LICK + n]);
    for d in &mut out {
        *d = (*d + recipe[R_LIFT]).min(TOP_DEGREE);
    }
    out
}

pub(crate) fn write(seed: u16, idea: &Idea) -> Song {
    let mut r = [0u8; RECIPE_BYTES];
    let mut stages = Vec::new();
    let mut rng = Lfsr(seed);
    r[0] = RECIPE_VERSION;
    r[R_SEED..R_SEED + 2].copy_from_slice(&seed.to_le_bytes());
    // Topic. A lick that rises, falls or stays level chooses a topic pair.
    r[R_SOURCE] = match idea {
        Idea::Own => 0,
        Idea::Word(_) => 1,
        Idea::Lick(_) => 2,
    };
    if let Idea::Lick(notes) = idea {
        r[R_LICK_N] = notes.len() as u8;
        let mut mask = 0u16;
        for (i, &(degree, step)) in notes.iter().enumerate() {
            r[R_LICK + i] = degree;
            mask |= 1 << step;
        }
        r[R_LICK_MASK..R_LICK_MASK + 2].copy_from_slice(&mask.to_le_bytes());
    }
    r[R_TOPIC] = match idea {
        Idea::Own => rng.draw(6),
        Idea::Word(t) => *t,
        Idea::Lick(_) => {
            let first = r[R_LICK];
            let last = r[R_LICK + usize::from(r[R_LICK_N]) - 1];
            let group = if last > first {
                0
            } else if last < first {
                1
            } else {
                2
            };
            LICK_TOPICS[group][usize::from(rng.draw(2))]
        }
    };
    stages.push(Stage::Topic);
    r[R_TITLE] = rng.draw(3);
    stages.push(Stage::Title);
    let topic = &TOPICS[usize::from(r[R_TOPIC])];
    let feel = topic.feels[usize::from(rng.draw(2))];
    r[R_FEEL] = feel;
    r[R_KEY] = KEYS[usize::from(feel)][usize::from(rng.draw(5))];
    let [lo, span] = TEMPO[usize::from(feel)];
    r[R_TEMPO] = lo + rng.draw(span);
    stages.push(Stage::Feel);
    r[R_VPROG] = VERSE_PROGS[usize::from(feel)][usize::from(rng.draw(4))];
    r[R_CPROG] = CHORUS_PROGS[usize::from(feel)][usize::from(rng.draw(4))];
    r[R_BPROG] = BRIDGE_PROGS[usize::from(rng.draw(3))];
    stages.push(Stage::Chords);
    r[R_VCON] = rng.draw(4);
    r[R_CCON] = rng.draw(4);
    r[R_BCON] = rng.draw(2);
    if r[R_LICK_N] == 0 {
        let mask = LICK_RHYTHMS[usize::from(rng.draw(3))];
        let n = mask.count_ones() as usize;
        r[R_LICK_N] = n as u8;
        r[R_LICK_MASK..R_LICK_MASK + 2].copy_from_slice(&mask.to_le_bytes());
        let contour = CHORUS_CONTOURS[usize::from(r[R_CCON])];
        r[R_LICK..R_LICK + n].copy_from_slice(&contour[..n]);
    }
    stages.push(Stage::Melody);
    // Draft lyrics: free lines for the odd slots and rhyme-set lines for
    // the even slots, drawn without checking that they rhyme.
    let mut used = [false; 23];
    for base in [R_VERSE1, R_VERSE2] {
        r[base] = pick(&mut rng, &mut used, 0..4);
        r[base + 1] = pick(&mut rng, &mut used, 4..10);
        r[base + 2] = pick(&mut rng, &mut used, 0..4);
        r[base + 3] = pick(&mut rng, &mut used, 4..10);
    }
    r[R_CHORUS] = pick(&mut rng, &mut used, 12..16);
    r[R_CHORUS + 1] = pick(&mut rng, &mut used, 10..12);
    r[R_CHORUS + 2] = pick(&mut rng, &mut used, 12..16);
    r[R_BRIDGE] = pick(&mut rng, &mut used, 16..20);
    r[R_BRIDGE + 1] = pick(&mut rng, &mut used, 16..20);
    stages.push(Stage::Lyrics);
    // Read it back. Each failed check is fixed by the smallest rewrite.
    let rhyme_checks = [
        (1, R_VERSE1 + 1, R_VERSE1 + 3, 4..10),
        (2, R_VERSE2 + 1, R_VERSE2 + 3, 4..10),
        (3, R_CHORUS, R_CHORUS + 2, 12..16),
        (4, R_BRIDGE, R_BRIDGE + 1, 16..20),
    ];
    for (check, a, b, range) in rhyme_checks {
        let class = |i: u8| words::rhyme_class(usize::from(i));
        if class(r[a]) == class(r[b]) {
            continue;
        }
        let target = class(r[a]);
        let slot = if let Some(i) = range
            .clone()
            .find(|&i| !used[i] && words::rhyme_class(i) == target)
        {
            used[usize::from(r[b])] = false;
            used[i] = true;
            r[b] = i as u8;
            b
        } else {
            let other = class(r[b]);
            let i = range
                .clone()
                .find(|&i| !used[i] && words::rhyme_class(i) == other)
                .expect("rhyme sets always leave a partner");
            used[usize::from(r[a])] = false;
            used[i] = true;
            r[a] = i as u8;
            a
        };
        r[R_REVISIONS] += 1;
        r[R_LAST_FIX] = check;
        stages.push(Stage::Critique {
            check,
            slot: slot as u8,
        });
    }
    let verse_peak = peak(&VERSE_CONTOURS[usize::from(r[R_VCON])]);
    let chorus_peak = peak(&chorus_degrees(&r));
    if chorus_peak <= verse_peak {
        r[R_LIFT] = (verse_peak + 1 - chorus_peak).min(TOP_DEGREE - chorus_peak);
        r[R_REVISIONS] += 1;
        r[R_LAST_FIX] = 5;
        stages.push(Stage::Critique { check: 5, slot: 0 });
    }
    if r[R_REVISIONS] == 0 {
        stages.push(Stage::Clean);
    }
    stages.push(Stage::Ready);
    Song { recipe: r, stages, next: rng.0 }
}

/// A pentatonic degree mask (bit d set) of the triad tones for a chord.
pub(super) fn chord_tones(chord: Chord) -> u16 {
    let third = if chord.1 == 1 { 3 } else { 4 };
    let tones = [chord.0 % 12, (chord.0 + third) % 12, (chord.0 + 7) % 12];
    (0..=TOP_DEGREE)
        .filter(|&d| tones.contains(&(PENTA[usize::from(d)] % 12)))
        .fold(0, |m, d| m | 1 << d)
}

/// The degree nearest `d` that is a chord tone, searching d, d-1, d+1, ...
pub(super) fn nearest(mask: u16, d: u8) -> u8 {
    for k in 0..=TOP_DEGREE {
        for c in [d.wrapping_sub(k), d + k] {
            if c <= TOP_DEGREE && mask & 1 << c != 0 {
                return c;
            }
        }
    }
    d
}

pub(super) fn melody_base(key: u8) -> u8 {
    24 + (key + 8) % 12
}
pub(super) fn chord_root(key: u8, semi: u8) -> u8 {
    12 + (key + semi + 8) % 12
}

struct Bar {
    chord: Option<Chord>,
    /// Where the chord comes from: selector (0 verse, 1 chorus, 2 bridge
    /// progression, 3 the tonic) times 16 plus the bar in the progression,
    /// or 255 for no chord.
    source: u8,
    kind: u8,
    phrase: Option<(u8, u8)>,
    last: bool,
    first: bool,
}

/// Section plan: (kind, bars, progression source).
fn form(feel: u8) -> Vec<(u8, u8)> {
    let mut f = vec![
        (INTRO, 4),
        (VERSE, 8),
        (CHORUS, 8),
        (VERSE, 8),
        (CHORUS, 8),
        (BRIDGE, 8),
        (CHORUS, 8),
    ];
    if feel == 2 {
        f.push((CHORUS, 8));
    }
    f.push((OUTRO, 4));
    f
}

/// Phrase numbers: 0 lick, 1..=4 verse one, 5..=8 chorus, 9..=12 verse two,
/// 13..=14 bridge lines, 15 solo lick, 16 solo answer.
fn bars(r: &[u8]) -> Vec<Bar> {
    let prog = |id: usize| PROGRESSIONS[usize::from(r[id])];
    let mut out = Vec::new();
    let mut verses = 0;
    for (kind, count) in form(r[R_FEEL]) {
        for i in 0..count {
            let chords = match kind {
                CHORUS => prog(R_CPROG),
                BRIDGE => prog(R_BPROG),
                _ => prog(R_VPROG),
            };
            let mut chord = Some(chords[usize::from(i % 4)]);
            let mut source = match kind {
                CHORUS => 16,
                BRIDGE => 32,
                _ => 0,
            } + i % 4;
            let phrase = match kind {
                INTRO | OUTRO if i < 2 => Some((0, i)),
                VERSE => Some((1 + 8 * verses + i / 2, i % 2)),
                CHORUS => Some((5 + i / 2, i % 2)),
                BRIDGE if i < 4 => Some((13 + i / 2, i % 2)),
                BRIDGE => Some((15 + (i - 4) / 2, i % 2)),
                _ => None,
            };
            if kind == OUTRO && i == 2 {
                chord = Some(ch(0, 0));
                source = 48;
            }
            if kind == OUTRO && i == 3 {
                chord = None;
                source = 255;
            }
            let k = if kind == BRIDGE && i >= 4 { SOLO } else { kind };
            out.push(Bar {
                chord,
                source,
                kind: k,
                phrase,
                last: i == count - 1,
                first: i == 0,
            });
        }
        if kind == VERSE {
            verses += 1;
        }
    }
    out.push(Bar {
        chord: None,
        source: 255,
        kind: OUTRO,
        phrase: None,
        last: true,
        first: false,
    });
    out
}

/// Notes for one sung line. `slot` is the line's position in its section.
fn line_phrase(
    r: &[u8],
    local: u8,
    kind: u8,
    slot: usize,
    chords: [Chord; 2],
) -> [u8; PHRASE_BYTES] {
    let (_, ends) = words::syllables(TOPICS[usize::from(r[R_TOPIC])].lines[usize::from(local)]);
    let n = ends.len();
    let contour = match kind {
        CHORUS => chorus_degrees(r),
        BRIDGE => BRIDGE_CONTOURS[usize::from(r[R_BCON])],
        _ => VERSE_CONTOURS[usize::from(r[R_VCON])],
    };
    let rhythm = if kind == CHORUS {
        CHORUS_RHYTHMS[n - 5]
    } else {
        VERSE_RHYTHMS[n - 5]
    };
    let base = melody_base(r[R_KEY]);
    let mut out = [0u8; PHRASE_BYTES];
    let mut mask = 0u32;
    let mut previous = contour[0];
    for i in 0..n {
        let step = rhythm[i];
        mask |= 1 << step;
        let tones = chord_tones(chords[usize::from(step / 16)]);
        // The last syllable holds near the previous note, except that the
        // answering lines (second and fourth) come home to the nearer tonic.
        let mut d = if i + 1 < n {
            contour[i]
        } else if slot.is_multiple_of(2) {
            previous
        } else if previous >= 3 {
            5
        } else {
            0
        };
        if step % 8 == 0 || i + 1 == n {
            d = nearest(tones, d);
        }
        previous = d;
        let slide = u8::from(i == 0 && kind == CHORUS) << 6;
        out[4 + i] = (base + PENTA[usize::from(d)]) | slide;
    }
    out[..4].copy_from_slice(&mask.to_le_bytes());
    out
}

fn lick_phrase(r: &[u8], raise: u8) -> [u8; PHRASE_BYTES] {
    let base = melody_base(r[R_KEY]);
    let mut out = [0u8; PHRASE_BYTES];
    let mask = u16::from_le_bytes([r[R_LICK_MASK], r[R_LICK_MASK + 1]]);
    out[..2].copy_from_slice(&mask.to_le_bytes());
    let mut last = 255u8;
    for i in 0..usize::from(r[R_LICK_N]) {
        let d = (r[R_LICK + i] + raise).min(TOP_DEGREE);
        let slide = r[R_FEEL] == 2 && last != 255 && d >= last + 2;
        out[4 + i] = (base + PENTA[usize::from(d)]) | u8::from(slide) << 6;
        last = d;
    }
    out
}

/// The form template for one feel, as the cartridge stores it: each bar's
/// chord source, strum and drum, phrase, and bass with dynamics. Only the
/// chord byte depends on the recipe beyond its feel.
pub(super) fn plan(feel: u8) -> Vec<[u8; 4]> {
    let mut r = [0u8; RECIPE_BYTES];
    r[R_FEEL] = feel;
    r[R_TOPIC] = 0;
    r[R_LICK_N] = 1;
    let img = compile(&r);
    bars(&r)
        .iter()
        .enumerate()
        .map(|(i, bar)| {
            let at = HEADER + 4 * i;
            [bar.source, img[at + 1], img[at + 2], img[at + 3]]
        })
        .collect()
}

/// For each sung phrase 1..=14: kind, slot, recipe offset of its line (255
/// for the title hook), chord selector and the two bars under the line.
pub(super) fn phrase_plan() -> Vec<[u8; 6]> {
    let mut out = Vec::new();
    for (base, kind, count) in [
        (R_VERSE1, VERSE, 4),
        (R_CHORUS, CHORUS, 4),
        (R_VERSE2, VERSE, 4),
        (R_BRIDGE, BRIDGE, 2),
    ] {
        for slot in 0..count {
            let offset = match (kind, slot) {
                (CHORUS, 0) => 255,
                (CHORUS, s) => (base + s - 1) as u8,
                (_, s) => (base + s) as u8,
            };
            let selector = match kind {
                CHORUS => 1,
                BRIDGE => 2,
                _ => 0,
            };
            out.push([kind, slot as u8, offset, selector, (2 * slot % 4) as u8, ((2 * slot + 1) % 4) as u8]);
        }
    }
    out
}

/// Validate every field of an untrusted 48-byte Good Measure recipe so
/// `compile(r)` can never index out of bounds or overflow.
pub(crate) fn validate_recipe(r: &[u8]) -> Result<(), String> {
    if r.len() != RECIPE_BYTES {
        return Err(format!("good-measure recipe must be {RECIPE_BYTES} bytes, got {}", r.len()));
    }
    if r[0] != RECIPE_VERSION {
        return Err(format!("good-measure recipe version {} != {RECIPE_VERSION}", r[0]));
    }
    if usize::from(r[R_TOPIC]) >= TOPICS.len() {
        return Err(format!("good-measure topic {} out of range", r[R_TOPIC]));
    }
    if r[R_TITLE] >= 3 {
        return Err(format!("good-measure title {} out of range", r[R_TITLE]));
    }
    if r[R_FEEL] >= 3 {
        return Err(format!("good-measure feel {} out of range", r[R_FEEL]));
    }
    if r[R_KEY] >= 12 {
        return Err(format!("good-measure key {} out of range", r[R_KEY]));
    }
    for (label, off) in [("vprog", R_VPROG), ("cprog", R_CPROG), ("bprog", R_BPROG)] {
        if usize::from(r[off]) >= PROGRESSIONS.len() {
            return Err(format!("good-measure {label} {} out of range", r[off]));
        }
    }
    if usize::from(r[R_VCON]) >= VERSE_CONTOURS.len() {
        return Err(format!("good-measure vcon {} out of range", r[R_VCON]));
    }
    if usize::from(r[R_CCON]) >= CHORUS_CONTOURS.len() {
        return Err(format!("good-measure ccon {} out of range", r[R_CCON]));
    }
    if usize::from(r[R_BCON]) >= BRIDGE_CONTOURS.len() {
        return Err(format!("good-measure bcon {} out of range", r[R_BCON]));
    }
    if r[R_LIFT] > TOP_DEGREE {
        return Err(format!("good-measure lift {} > {TOP_DEGREE}", r[R_LIFT]));
    }
    if r[R_LICK_N] > 8 {
        return Err(format!("good-measure lick_n {} > 8", r[R_LICK_N]));
    }
    for i in 0..8 {
        if r[R_LICK + i] > TOP_DEGREE {
            return Err(format!(
                "good-measure lick[{i}] {} > {TOP_DEGREE}",
                r[R_LICK + i]
            ));
        }
    }
    let topic = &TOPICS[usize::from(r[R_TOPIC])];
    let check_line = |label: &str, idx: u8| -> Result<(), String> {
        let Some(line) = topic.lines.get(usize::from(idx)) else {
            return Err(format!("good-measure {label} line {idx} out of range"));
        };
        let (_, ends) = words::syllables(line);
        if !(5..=11).contains(&ends.len()) {
            return Err(format!(
                "good-measure {label} line {idx} syllable count {} out of range",
                ends.len()
            ));
        }
        Ok(())
    };
    check_line("title_hook", 20 + r[R_TITLE])?;
    for (label, base, count) in [
        ("verse1", R_VERSE1, 4usize),
        ("verse2", R_VERSE2, 4usize),
        ("chorus", R_CHORUS, 3usize),
        ("bridge", R_BRIDGE, 2usize),
    ] {
        for s in 0..count {
            check_line(label, r[base + s])?;
        }
    }
    if r[42..48] != [0; 6] {
        return Err("good-measure recipe reserved tail bytes non-zero".into());
    }
    Ok(())
}

/// Compile a recipe into the SPC700 song image.
pub(crate) fn compile(r: &[u8]) -> Vec<u8> {
    let feel = r[R_FEEL];
    let plan = bars(r);
    debug_assert!(plan.len() <= MAX_BARS);
    let mut img = vec![0u8; IMAGE_BYTES];
    img[0] = r[R_TEMPO];
    img[1] = plan.len() as u8;
    img[2] = feel;
    img[3] = 4 + feel;
    img[4] = r[R_KEY];
    img[5] = STAGGER[usize::from(feel)];
    img[6] = PHRASE_COUNT as u8;
    for (i, bar) in plan.iter().enumerate() {
        let at = HEADER + 4 * i;
        let [strum, mut drum, bass, dynamic] =
            ARRANGEMENT[usize::from(feel)][usize::from(bar.kind)];
        let (mut strum, mut bass) = (strum, bass);
        if bar.kind == INTRO && bar.first {
            (strum, drum, bass) = (0, 0, 0);
        }
        if matches!(bar.kind, VERSE | CHORUS | BRIDGE | SOLO) && bar.last {
            drum = FILL[usize::from(feel)];
        }
        if bar.kind == CHORUS && bar.first {
            drum = CRASH[usize::from(feel)];
        }
        let final_chord = bar.kind == OUTRO
            && bar.chord.is_some()
            && plan.get(i + 1).is_some_and(|b| b.chord.is_none());
        if final_chord {
            (strum, drum, bass) = (8, 0, 5);
        }
        if bar.kind == OUTRO && bar.chord.is_none() {
            (strum, drum, bass) = (0, 0, 0);
        }
        img[at] = match bar.chord {
            Some(c) => {
                let quality = if feel == 2 { 2 } else { c.1 };
                chord_root(r[R_KEY], c.0) | quality << 6
            }
            None => 0xff,
        };
        img[at + 1] = strum | drum << 4;
        img[at + 2] = bar.phrase.map_or(0xff, |(p, h)| p * 2 + h);
        img[at + 3] = bass | dynamic << 3 | u8::from(i + 1 == plan.len()) << 7;
    }
    let chord_at = |kind: u8, bar: usize| -> Chord {
        let id = match kind {
            CHORUS => R_CPROG,
            BRIDGE => R_BPROG,
            _ => R_VPROG,
        };
        PROGRESSIONS[usize::from(r[id])][bar % 4]
    };
    let mut phrases = vec![[0u8; PHRASE_BYTES]; PHRASE_COUNT];
    let mut lines = [0xfeu8; PHRASE_COUNT];
    phrases[0] = lick_phrase(r, 0);
    for (section, base, kind, first_phrase) in [
        (0, R_VERSE1, VERSE, 1),
        (1, R_VERSE2, VERSE, 9),
        (2, R_CHORUS, CHORUS, 5),
        (3, R_BRIDGE, BRIDGE, 13),
    ] {
        let count = match section {
            3 => 2,
            _ => 4,
        };
        for slot in 0..count {
            let local = match (section, slot) {
                (2, 0) => 20 + r[R_TITLE],
                (2, s) => r[base + s - 1],
                (_, s) => r[base + s],
            };
            let chords = [chord_at(kind, 2 * slot), chord_at(kind, 2 * slot + 1)];
            phrases[first_phrase + slot] = line_phrase(r, local, kind, slot, chords);
            lines[first_phrase + slot] = local;
        }
    }
    phrases[15] = lick_phrase(r, 0);
    phrases[16] = lick_phrase(r, 1);
    for (i, p) in phrases.iter().enumerate() {
        img[PHRASES + i * PHRASE_BYTES..PHRASES + (i + 1) * PHRASE_BYTES].copy_from_slice(p);
    }
    img[LINE_MAP..LINE_MAP + PHRASE_COUNT].copy_from_slice(&lines);
    img
}

/// A short audition: four bars of the verse chords at double time, one
/// strum each, or the hook lick alone.
pub(super) fn sketch(r: &[u8], lick: bool) -> Vec<u8> {
    let mut img = vec![0u8; IMAGE_BYTES];
    let feel = r[R_FEEL];
    img[2] = feel;
    img[3] = 4 + feel;
    img[4] = r[R_KEY];
    img[5] = STAGGER[usize::from(feel)];
    img[6] = 1;
    if lick {
        img[0] = r[R_TEMPO];
        img[1] = 2;
        img[HEADER..HEADER + 4].copy_from_slice(&[0xff, 0, 0, 1 << 3]);
        img[HEADER + 4..HEADER + 8].copy_from_slice(&[0xff, 0, 1, 1 << 3 | 0x80]);
        img[PHRASES..PHRASES + PHRASE_BYTES].copy_from_slice(&lick_phrase(r, 0));
    } else {
        img[0] = r[R_TEMPO] / 2;
        img[1] = 5;
        let prog = PROGRESSIONS[usize::from(r[R_VPROG])];
        for (i, c) in prog.iter().enumerate() {
            let quality = if feel == 2 { 2 } else { c.1 };
            img[HEADER + 4 * i..HEADER + 4 * i + 4].copy_from_slice(&[
                chord_root(r[R_KEY], c.0) | quality << 6,
                8,
                0xff,
                1 << 3,
            ]);
        }
        img[HEADER + 16..HEADER + 20].copy_from_slice(&[0xff, 0, 0xff, 0x80]);
    }
    img
}

/// Performance length in seconds, from the tempo and bar count.
pub(super) fn seconds(img: &[u8]) -> f64 {
    f64::from(img[0]) * 0.002 * 16.0 * f64::from(img[1])
}

pub(super) const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub(super) fn chord_name(key: u8, c: Chord, feel: u8) -> String {
    let root = NOTE_NAMES[usize::from((key + c.0) % 12)];
    match (feel, c.1) {
        (2, _) => format!("{root}5"),
        (_, 1) => format!("{root}m"),
        _ => root.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeds() -> impl Iterator<Item = u16> {
        let mut s = Lfsr(0xace1);
        (0..400).map(move |_| s.next())
    }

    #[test]
    fn every_song_is_two_to_four_minutes_and_fits_the_image() {
        for seed in seeds() {
            let song = write(seed, &Idea::Own);
            let img = compile(&song.recipe);
            let secs = seconds(&img);
            assert!((120.0..=240.0).contains(&secs), "seed {seed:04x}: {secs} s");
            assert!(usize::from(img[1]) <= MAX_BARS);
            assert_eq!(img.len() % 2, 0);
        }
    }

    #[test]
    fn every_sung_line_has_one_note_per_syllable_on_chord_tones() {
        for seed in seeds() {
            let song = write(seed, &Idea::Own);
            let r = &song.recipe;
            let img = compile(r);
            let base = melody_base(r[R_KEY]);
            for p in 1..15 {
                let at = PHRASES + p * PHRASE_BYTES;
                let mask = u32::from_le_bytes(img[at..at + 4].try_into().unwrap());
                let local = img[LINE_MAP + p];
                let (_, ends) =
                    words::syllables(TOPICS[usize::from(r[R_TOPIC])].lines[usize::from(local)]);
                assert_eq!(mask.count_ones() as usize, ends.len());
                for n in &img[at + 4..at + 4 + ends.len()] {
                    let semis = (n & 0x3f) - base;
                    assert!(PENTA.contains(&semis), "seed {seed:04x} phrase {p}");
                    assert!((n & 0x3f) <= 54, "lead above its sample zone");
                }
            }
        }
    }

    #[test]
    fn revised_drafts_rhyme_and_the_chorus_lifts() {
        let mut revised = 0;
        for seed in seeds() {
            let song = write(seed, &Idea::Own);
            let r = &song.recipe;
            let class = |i: u8| words::rhyme_class(usize::from(i));
            assert_eq!(class(r[R_VERSE1 + 1]), class(r[R_VERSE1 + 3]));
            assert_eq!(class(r[R_VERSE2 + 1]), class(r[R_VERSE2 + 3]));
            assert_eq!(class(r[R_CHORUS]), class(r[R_CHORUS + 2]));
            assert_eq!(class(r[R_BRIDGE]), class(r[R_BRIDGE + 1]));
            let mut all: Vec<u8> =
                [&r[R_VERSE1..R_VERSE1 + 8], &r[R_CHORUS..R_CHORUS + 5]].concat();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), 13, "a line was used twice");
            assert!(peak(&chorus_degrees(r)) > peak(&VERSE_CONTOURS[usize::from(r[R_VCON])]));
            revised += usize::from(r[R_REVISIONS] > 0);
        }
        // Drafts are drawn without looking, so the critique has real work.
        assert!(revised > 200, "only {revised} of 400 drafts needed a fix");
    }

    #[test]
    fn a_pad_lick_becomes_the_hook_and_names_the_topic() {
        let lick = Idea::Lick(vec![(2, 0), (3, 2), (4, 4), (5, 8)]);
        let song = write(0x1234, &lick);
        let r = &song.recipe;
        assert!(
            [4, 1].contains(&r[R_TOPIC]),
            "a rising lick looks up or down the road"
        );
        assert_eq!(&r[R_LICK..R_LICK + 4], &[2, 3, 4, 5]);
        let img = compile(r);
        assert_eq!(
            u16::from_le_bytes([img[PHRASES], img[PHRASES + 1]]),
            0b1_0001_0101
        );
        let falling = write(0x1234, &Idea::Lick(vec![(5, 0), (2, 4)]));
        assert!([0, 3].contains(&falling.recipe[R_TOPIC]));
    }

    #[test]
    fn seeds_give_distinct_songs() {
        let mut titles = std::collections::BTreeSet::new();
        for seed in seeds().take(60) {
            let r = write(seed, &Idea::Own).recipe;
            titles.insert((r[R_TOPIC], r[R_TITLE], r[R_KEY], r[R_VPROG], r[R_VERSE1]));
        }
        assert!(titles.len() > 50);
    }
}
