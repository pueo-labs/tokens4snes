//! Teacher data generation from project-authored scene specs.
//!
//! Every document is generated from a spec drawn deterministically from
//! (seed, index), so a run can resume and any document can be traced back to
//! the spec that asked for it. The teacher is a local OpenAI-compatible
//! server (mistral.rs, a pinned Rust binary run as external tooling like
//! ca65). No hosted service is called: the server address must be loopback.
//!
//! Output, per run directory:
//! - `manifest.tsv`: teacher, revision, license, runtime, quantization,
//!   sampling and spec-grammar digest. Checked on resume.
//! - `gen.tsv`: index, kind, family, spec digest, then the escaped text.
//! - `rejects.tsv`: the same for outputs the filter refused, with the reason.

use crate::flag;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bump when any list or template below changes, so a resumed run with a
/// different grammar is refused.
pub const GRAMMAR: &str = "t4s-scenes-5";
/// Version of the keep/reject rules applied to teacher output.
pub const FILTER: &str = "t4s-filter-3";

/// Exact layout and glyph budget of an existing English cartridge dialogue box.
/// Kept separate from #80 Japanese kana screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogueBox {
    pub name: &'static str,
    /// Visible tile columns per row (30 cells in src/terminal_output.inc).
    pub cols: usize,
    /// Maximum wrapped rows in the short reply box (4 rows in src/chat_desk.inc CHAT_REPLY_MAP).
    pub rows: usize,
}

impl DialogueBox {
    /// T4S Chat v1 short reply box (`CHAT_REPLY_MAP` in src/chat_desk.inc,
    /// `reading_wrap` in src/transcript.inc, `chat_font` in tools/tokens4snes-cli/src/chat_font.rs).
    pub const CHAT_REPLY_BOX: Self = Self {
        name: "chat-reply-30x4",
        cols: 30,
        rows: 4,
    };

    /// Matches tools/tokens4snes-cli/src/chat_font.rs `tile()`.
    /// Characters outside this set collapse to the fallback `?` glyph on the SNES.
    pub fn supports_glyph(ch: char) -> bool {
        matches!(
            ch.to_ascii_uppercase(),
            ' ' | 'A'..='Z' | '0'..='9' | ',' | '.' | '\'' | ':' | '!' | '?'
        )
    }

    /// Runs one English dialogue line through the cartridge 30-column word wrap
    /// (`reading_wrap` / `chat_wrap`) and glyph-set check. Returns wrapped rows.
    pub fn check_line(&self, line: &str) -> Result<usize, &'static str> {
        for ch in line.chars() {
            if !Self::supports_glyph(ch) {
                return Err("box-glyph");
            }
        }
        let mut rows_used = 1usize;
        let mut col = 0usize;
        for word in line.split_whitespace() {
            let wlen = word.len();
            if wlen > self.cols {
                return Err("box-overflow");
            }
            if col == 0 {
                col = wlen;
            } else if col + 1 + wlen <= self.cols {
                col += 1 + wlen;
            } else {
                rows_used += 1;
                if rows_used > self.rows {
                    return Err("box-overflow");
                }
                col = wlen;
            }
        }
        Ok(rows_used)
    }
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64, index: u64) -> Self {
        let mut h = Sha256::new();
        h.update(GRAMMAR.as_bytes());
        h.update(seed.to_le_bytes());
        h.update(index.to_le_bytes());
        let d = h.finalize();
        Rng(u64::from_le_bytes(d[0..8].try_into().unwrap()) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

const SETTINGS: &[&str] = &[
    "a lighthouse on a foggy island", "a busy harbor at dawn", "a small signal station on a cliff",
    "a market square on a rainy morning", "a stone gatehouse at the edge of a town", "an old wooden wharf",
    "a castle kitchen before a feast", "a pine forest after the first snow", "a farm at harvest time",
    "a desert caravan camp at night", "a narrow mountain pass", "a snowy village with one bakery",
    "a quiet train station in the hills", "a river ferry crossing", "a library with a leaking roof",
    "a windmill on a windy hill", "a ship's deck during a calm night", "a garden behind a tall wall",
    "a toy workshop in winter", "a fishing village during a storm", "a clock tower above a town square",
    "an orchard in spring", "a cave behind a waterfall", "a bridge over a wide river",
    "a schoolhouse on the last day of term", "a night market full of lanterns", "a beach covered in shells",
    "a forest path at sunset", "a post office in a small town", "a hot air balloon over green fields",
    "an island with one tall palm tree", "a museum after closing time", "a frozen lake with a skating rink",
    "a radio room at midnight", "a greenhouse full of tomatoes", "a mine cart track inside a hill",
    "a cliff village joined by rope bridges", "a tea shop at the top of a tower", "a canal town at festival time", "a ruined castle full of birds", "a sheep farm in thick fog", "a lighthouse school for young keepers", "an observatory on a cold night", "a riverboat carrying a circus", "a desert well with one palm", "a bamboo grove after rain", "a whaling museum in winter", "a seaside fair at closing time", "a coal town with one bright window", "a kite festival on the dunes", "a sunken garden under glass", "a stone circle on a moor", "a lumber camp by a lake", "an airship dock above the clouds", "a bell foundry by the sea", "a quiet inn on a mountain road", "a frozen harbor waiting for spring", "a puppet theater before the show", "a salt marsh at low tide", "a tunnel market under the city", "a pumpkin field the night before the fair", "a weather station on a glacier", "a monastery kitchen with a stubborn oven", "a cargo train stuck in the snow", "an island post office with one boat a week", "a watchtower over a sleeping valley",
];

const NAMES: &[&str] = &[
    "Mara", "Tom", "Lily", "Ben", "Rosa", "Finn", "Ada", "Leo", "Nell", "Sam", "Ivy", "Jack", "Ruth", "Otto",
    "Mina", "Hugo", "Tess", "Kai", "Elsa", "Max", "June", "Ned", "Pia", "Abe", "Cora", "Gus", "Wren", "Theo",
    "Zara", "Milo", "Bea", "Jonah", "Lena", "Rex", "Dot", "Eli", "Hana", "Ravi", "Yuki", "Omar", "Sofia", "Amos",
    "Iris", "Fern", "Odo", "Pell", "Sage", "Bram", "Lark", "Moss", "Rook", "Tilda", "Arlo", "Juno", "Kip", "Nia", "Ossie", "Quill", "Rina", "Sol", "Tam", "Vera", "Wade", "Ezra", "Ines", "Kenji", "Malia", "Nils", "Priya", "Ronan", "Saba", "Tobin",
];

const KINDS: &[&str] = &[
    "girl", "boy", "old keeper", "baker", "fisherman", "young sailor", "mail carrier", "farmer", "guard",
    "inventor", "radio operator", "ferryman", "shopkeeper", "grandmother", "grandfather", "painter",
    "small grey gull", "brave little mouse", "sleepy cat", "curious fox", "loyal dog", "old tortoise",
    "tiny robot", "young dragon", "patient owl", "busy beaver", "lost duckling", "clever crow",
    "apprentice clockmaker", "retired pirate", "young knight", "traveling musician", "village healer", "night watchman", "goatherd", "lamp lighter", "street sweeper", "weather watcher", "stubborn mule", "shy hedgehog", "talking kettle", "snow hare", "harbor seal", "old ship cat", "young witch", "stone giant", "river otter", "marsh frog",
];

const OBJECTS: &[&str] = &[
    "a brass bell", "a red kite", "a silver key", "a map with a torn corner", "a lantern", "a wooden box",
    "a blue scarf", "a jar of honey", "a pocket watch", "a paper boat", "a spyglass", "a loaf of warm bread",
    "a music box", "a basket of apples", "a compass", "a letter with no name on it", "a pair of red boots",
    "a smooth white stone", "a fishing net", "a toy drum", "a little green seed", "an old radio",
    "a feather", "a kettle", "a rope ladder", "a bag of coins", "a painted shell", "a glass bottle",
    "a cracked hourglass", "a bundle of letters tied with string", "a lantern that will not light", "a crown made of paper", "a wooden flute", "a jar of fireflies", "a heavy iron key", "a recipe with one step missing", "a map drawn on cloth", "a bottle of blue ink", "a lucky button", "a snow globe", "a broken compass", "a kite with no string", "a tin soldier", "a sack of seeds", "a cooking pot", "a ship in a bottle", "a small brass telescope", "a quilt with a star on it",
];

const PROBLEMS: &[&str] = &[
    "something important is lost", "a storm is coming", "a friend is sad", "two friends want the same thing",
    "someone is scared of the dark", "a promise is hard to keep", "a path is blocked", "the light goes out",
    "a message must arrive before night", "a new friend does not speak the same way", "something breaks",
    "someone tells a small lie", "a gift goes missing", "the boat will not start", "nobody listens",
    "a job is too big for one", "a secret must be kept", "the way home is forgotten",
    "the bridge washed away in the night", "the bakery oven will not heat", "a festival needs one more song", "the bell rings at the wrong time", "the river is too high to cross", "the mail is mixed up", "a rival says it cannot be done", "the lighthouse lens is cracked", "a guest arrives who nobody expected", "the map leads somewhere strange", "the snow buries the only road", "the animals will not come home", "an old friend has moved away", "a test must be passed by sunset", "the clock tower has stopped", "someone must say sorry", "the last boat is full", "a stranger needs a place to sleep", "the well has gone dry", "the music box plays a song nobody knows", "a plan goes wrong in a funny way", "a small creature is stuck somewhere high",
];

const FEATURES: &[&str] = &[
    "two lines of dialogue", "a surprise near the end", "a small lesson that is shown, not told",
    "a phrase that repeats three times", "a hint early on that matters at the end", "a hard choice",
    "a funny moment", "a kind act from a stranger", "a mistake that gets fixed", "a counting game",
    "a sound word like clang or splash", "a wish that comes true in an unexpected way",
    "a clever trick", "a character who changes their mind", "a moment of quiet before the turn", "a rule that matters later", "a list of three tries, the last one working", "an object passed from hand to hand", "a misunderstanding cleared up", "a helper who is not what they seem", "a race against the clock", "a gentle joke at the end", "a song or rhyme of two lines", "a promise kept at a cost", "an animal who helps in its own way", "a map or sign that is read aloud", "a small brave act by the smallest character", "weather that changes the plan",
];

const ENDINGS: &[&str] = &["calm and happy", "warm and funny", "quiet and sleepy", "proud and bright", "gentle and hopeful",
    "bittersweet but kind", "triumphant and loud", "cozy, with everyone eating together", "surprising and clever", "tender and still", "with a new friendship", "with a lesson the reader can feel", "with a celebration in the square", "with the first light of morning", "with a door left open for another adventure",
];

const STYLES: &[&str] = &[
    "a classic fairy tale", "a seaside mystery", "a cozy adventure", "a fable with animals", "a tall tale told by an old sailor",
    "a bedtime story", "a gentle comedy", "a quest tale", "a festival story", "a winter's tale", "a ghost story that turns out kind",
    "a travel diary story", "a legend the villagers tell", "a story told by a lighthouse keeper", "a friendship story",
];

const ITEMS: &[&str] = &[
    "Sea Lantern", "Brass Key", "Storm Cloak", "Honey Bread", "Old Map", "Signal Flare", "Rope Ladder", "Lucky Shell",
    "Owl Feather", "Iron Kettle", "Spyglass", "Fog Bell", "Silver Whistle", "Tide Chart", "Warm Mittens", "Lamp Oil",
    "Ferry Ticket", "Music Box", "Pocket Watch", "Herb Tea", "Star Chart", "Snow Boots", "Glass Float", "Copper Coin",
];

const ROLES: &[&str] = &[
    "harbor master", "gate guard", "lighthouse keeper", "shopkeeper", "ferryman", "old sailor", "baker",
    "radio operator", "innkeeper", "librarian", "farmer", "blacksmith", "station master", "fisher",
    "mapmaker", "tailor", "beekeeper", "captain",
    "fortune teller", "ship's cook", "toll keeper", "museum guard", "retired adventurer", "postmistress", "weaver", "glassblower", "mushroom forager", "tram driver", "night nurse", "stable hand", "bell ringer", "street musician", "lantern maker", "cartographer's apprentice", "ferry cook", "old witch at the crossroads",
];

const SITUATIONS: &[&str] = &[
    "the traveler asks for directions", "the traveler wants to buy something", "a storm warning",
    "the traveler asks about a lost item", "the traveler asks when the boat leaves", "a trade of two items",
    "the traveler asks about a strange light", "the gate is closed for the night", "a request for help",
    "the traveler returns with good news", "a rumor about the old tower", "the traveler asks for a room",
    "the traveler needs a key that someone else has", "the shop is out of the item the traveler wants", "the traveler asks about the person in the portrait", "someone has mistaken the traveler for a thief", "the traveler brings the wrong package", "a festival game the traveler can join", "the traveler asks for a story about the town", "the traveler needs a password", "a gift the traveler should give to someone else", "the traveler asks how to cross the river", "a warning about the forest at night", "the traveler finds the speaker's lost pet", "the speaker wants the traveler to keep a secret", "the speaker is closing up for the day", "the traveler asks where everyone has gone", "a job offer with an odd condition",
];

const PLACES: &[&str] = &[
    "under the blue stone", "behind the bakery", "on the top shelf", "at the end of the pier",
    "inside the bell tower", "next to the well", "in the red boat", "under the old bridge",
    "by the north gate", "in the cellar", "on the hill with one tree", "inside the lighthouse",
    "under the loose floorboard", "in the clock tower", "behind the waterfall", "in the old oak's hollow", "on the lighthouse stairs", "beneath the market stall", "inside the music box", "on the ship's mast", "in the hay loft", "beside the frozen fountain", "in the empty birdcage", "at the bottom of the tea chest",
];

const TIMES: &[&str] = &["at dawn", "at noon", "at dusk", "at midnight", "after the rain", "on market day", "when the bell rings twice",
    "at first frost", "before the festival", "when the tide is out", "at the second bell", "on the full moon", "before sunrise", "after supper", "on the last day of the month",
];

const COLORS: &[&str] = &["red", "blue", "green", "yellow", "white", "black", "brown", "grey", "orange", "purple",
    "gold", "silver", "pink", "cream", "dark blue", "pale green", "rust red", "sky blue",
];

const THINGS: &[&str] = &[
    "boat", "house", "tree", "cat", "dog", "lamp", "cart", "tower", "flag", "barrel", "horse", "bird", "fence",
    "bench", "kite", "tent", "well", "wagon", "sheep", "door", "window", "chair", "basket", "ladder",
    "windmill", "lantern", "statue", "fountain", "bridge", "sign", "cow", "goat", "duck", "bucket", "crate", "sailboat", "umbrella", "bell", "clock", "mailbox", "cart wheel", "haystack", "flower pot", "scarecrow", "lamp post", "rowboat", "birdhouse", "wheelbarrow",
];

const RELATIONS: &[&str] = &[
    "to the left of", "to the right of", "in front of", "behind", "on top of", "under", "next to", "far from",
    "beside", "just above", "leaning on", "inside", "on the far side of", "between the trees and",
];

const STATIONS: &[&str] = &[
    "Gull Point", "North Light", "Harbor Nine", "Ridge Station", "Lantern Rock", "Mill Bay", "Grey Cove",
    "Bell Island", "Station Six", "Cedar Watch",
    "Frost Point", "Owl Reach", "Saltmarsh Light", "Harbor Two", "Kestrel Head", "Lantern Hill", "Whale Rock", "South Signal",
];

const EVENTS: &[&str] = &[
    "a ship's lamp seen far out", "the fog horn sounds", "a strange signal on the radio", "a storm passes",
    "the beam turns slower than usual", "a lost boat asks for the way", "the batteries run low",
    "birds circle the tower", "a message in a bottle washes up", "the sea goes very still",
    "the mail boat is late", "music on an empty channel",
    "a child visits with a question", "snow covers the windows", "the radio plays an old song", "a seal sleeps on the rocks", "a supply boat brings a letter", "the clock stops for an hour", "a lantern answers from another island", "the keeper fixes the lens", "a flock of geese passes south", "a stranger knocks and asks for tea", "the stars are very bright", "the tide leaves a strange shell",
];

pub struct Spec {
    pub kind: &'static str,
    /// Paired documents share a family; the facts kind flips one fact.
    pub family: u64,
    pub prompt: String,
    /// A word the output must contain, such as the caption's stated count.
    pub need: &'static str,
    /// For line-based kinds: exact line count and a per-line word cap (0 = unchecked).
    pub lines: usize,
    pub max_words: usize,
    /// Exact closing question line for paired-fact briefs.
    pub expected_question: Option<String>,
    /// Exact closing answer line for paired-fact briefs.
    /// Exact answer matching does not prove prose support; audit support separately.
    pub expected_answer: Option<String>,
    /// Exact first-line title for item-menu briefs.
    pub expected_title: Option<String>,
    /// Existing English cartridge dialogue box for wrapping and glyph-budget checks.
    pub dialogue_box: Option<DialogueBox>,
}

const RULES: &str = "Use plain ASCII text only: straight quotes, no dashes longer than a hyphen, no emoji, \
no markdown, no title, no headings, no lists unless asked. Output only the requested text.";

pub fn spec(seed: u64, index: u64) -> Spec {
    // The facts kind works in pairs: even and odd index share a family.
    let slot = Rng::new(seed, index / 2).next() % 100;
    let mut r = Rng::new(seed, index);
    if slot < 12 {
        return facts(seed, index);
    }
    let roll = r.below(88) + 12;
    let family = index;
    if (60..84).contains(&roll) {
        return game_text(roll, family, &mut r);
    }
    if roll < 42 {
        let name = r.pick(NAMES);
        let who = r.pick(KINDS);
        let mut other = r.pick(NAMES);
        while other == name {
            other = r.pick(NAMES);
        }
        let other_kind = r.pick(KINDS);
        let two = r.below(2) == 0;
        let words = [120, 180, 250, 320][r.below(4)];
        let cast = if two {
            format!("{name}, a {who}, and {other}, a {other_kind}")
        } else {
            format!("{name}, a {who}")
        };
        let style = r.pick(STYLES);
        let prompt = format!(
            "Write {style}, about {words} words, in the voice of a good picture book or the story text of \
             a gentle adventure game: plain everyday words, but natural sentences of varied length, never choppy. \
             Setting: {}. Characters: {cast}. Important object: {}. Problem: {}. Include {}. The ending should be \
             {}. Plan the story first in your head: a clear start, a middle where someone tries something and it \
             changes things, and an end that resolves the problem. Every event must be caused by an earlier one, \
             objects stay where they were put, and characters want things and act on them. No sentence may be \
             there only to fill space. {RULES}",
            r.pick(SETTINGS),
            r.pick(OBJECTS),
            r.pick(PROBLEMS),
            r.pick(FEATURES),
            r.pick(ENDINGS),
        );
        Spec {
            kind: "story",
            family,
            prompt,
            need: "",
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: None,
        }
    } else if roll < 60 {
        let role = r.pick(ROLES);
        let name = r.pick(NAMES);
        let lines = 4 + r.below(7);
        let fact_a = format!("the {} is {}", r.pick(&["key", "map", "boat", "letter", "lamp", "bell", "coin purse"]), r.pick(PLACES));
        let fact_b = format!("the {} leaves {}", r.pick(&["ferry", "mail boat", "caravan", "night train"]), r.pick(TIMES));
        let prompt = format!(
            "Write a short scene of dialogue from a friendly adventure video game. The speakers are {name}, a \
             {role}, and the Traveler (the player). Setting: {}. Situation: {}. These facts are true and any line \
             that mentions them must agree: {fact_a}; {fact_b}. Write exactly {lines} lines. Each line starts with \
             the speaker's name and a colon, like \"{name}: \" or \"Traveler: \", and has at most 15 words. Simple \
             words, warm tone, a little personality. {RULES}",
            r.pick(SETTINGS),
            r.pick(SITUATIONS),
        );
        Spec {
            kind: "dialogue",
            family,
            prompt,
            need: "",
            lines,
            max_words: 15,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: Some(DialogueBox::CHAT_REPLY_BOX),
        }
    } else if roll < 92 {
        let n = 2 + r.below(3);
        // Three different things: two placed objects and one counted kind.
        let ta = r.pick(THINGS);
        let mut tb = r.pick(THINGS);
        while tb == ta {
            tb = r.pick(THINGS);
        }
        let mut tc = r.pick(THINGS);
        while tc == ta || tc == tb {
            tc = r.pick(THINGS);
        }
        let a = format!("a {} {ta}", r.pick(COLORS));
        let b = format!("a {} {tb}", r.pick(COLORS));
        let count = ["two", "three", "four", "five"][r.below(4)];
        let prompt = format!(
            "Write the caption for a single picture, like the text under a scene in a storybook or a game. Use \
             exactly {n} sentences. Setting: {}. The picture shows {a} {} {b}. There are exactly {count} {}s in \
             the scene; write the word \"{count}\" once when you mention them and never give a different number. \
             Say where things are and what color they are, in plain words. Say only what can be seen, nothing \
             about sounds, smells or feelings. {RULES}",
            r.pick(SETTINGS),
            r.pick(RELATIONS),
            tc,
        );
        Spec {
            kind: "caption",
            family,
            prompt,
            need: count,
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: None,
        }
    } else {
        let station = r.pick(STATIONS);
        let entries = 3 + r.below(4);
        let night = 1 + r.below(30);
        let prompt = format!(
            "Write the logbook of the night keeper at {station}, a lonely radio and lighthouse station. Write \
             {entries} short entries, starting with night {night} and counting up. Each entry starts with \
             \"Night N.\" and has two to four short sentences. Events to include, in any order: {}; {}. The tone \
             is quiet, curious and kind, never scary. Keep details consistent between entries. {RULES}",
            r.pick(EVENTS),
            r.pick(EVENTS),
        );
        Spec {
            kind: "log",
            family,
            prompt,
            need: "",
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: None,
        }
    }
}

/// Short game text: townsfolk remarks, item descriptions, signs and quest
/// log entries, the kinds of lines a console adventure shows in a text box.
fn game_text(roll: usize, family: u64, r: &mut Rng) -> Spec {
    let setting = r.pick(SETTINGS);
    if roll < 68 {
        let name = r.pick(NAMES);
        let role = r.pick(ROLES);
        let lines = 1 + r.below(3);
        let prompt = format!(
            "Write what {name}, a {role} in {setting}, says when the player talks to them in a friendly console \
             adventure game. Write {lines} line(s), each starting with \"{name}: \" and at most 14 words. Give the \
             character a clear personality and mention one concrete detail of the place: {}. {RULES}",
            r.pick(EVENTS),
        );
        Spec {
            kind: "townsfolk",
            family,
            prompt,
            need: "",
            lines,
            max_words: 14,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: Some(DialogueBox::CHAT_REPLY_BOX),
        }
    } else if roll < 74 {
        let item = r.pick(ITEMS);
        let prompt = format!(
            "Write the description shown in a console adventure game's item menu for the {item}. The first line is \
             exactly \"{item}\". Then one or two short sentences, at most 24 words in total, saying what it is and \
             hinting at a use, with a little charm. {RULES}"
        );
        Spec {
            kind: "item",
            family,
            prompt,
            need: item,
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: Some(item.to_string()),
            dialogue_box: None,
        }
    } else if roll < 78 {
        let prompt = format!(
            "Write the text of a sign, note or notice the player reads in {setting} in a friendly console adventure \
             game. Two to four short lines. It should be useful or funny and fit the place, for example {}. {RULES}",
            r.pick(SITUATIONS),
        );
        Spec {
            kind: "sign",
            family,
            prompt,
            need: "",
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: None,
        }
    } else {
        let name = r.pick(NAMES);
        let prompt = format!(
            "Write a quest log entry from a friendly console adventure game. The first line starts with \"Quest: \" \
             and a short title. Then two or three short sentences: who asked ({name}, a {}), what is needed ({}), \
             and where to look ({}). {RULES}",
            r.pick(ROLES),
            r.pick(OBJECTS),
            r.pick(PLACES),
        );
        Spec {
            kind: "quest",
            family,
            prompt,
            need: "",
            lines: 0,
            max_words: 0,
            expected_question: None,
            expected_answer: None,
            expected_title: None,
            dialogue_box: None,
        }
    }
}

/// A paired fact family: both members share every choice except one fact,
/// so a model must read the passage to answer the closing question.
fn facts(seed: u64, index: u64) -> Spec {
    let family = index / 2;
    let mut r = Rng::new(seed ^ 0xFAC7, family);
    let name = r.pick(NAMES);
    let item = r.pick(&["key", "map", "lantern", "letter", "kite", "compass", "bell", "basket"]);
    let a = r.below(PLACES.len());
    let mut b = r.below(PLACES.len());
    while b == a {
        b = r.below(PLACES.len());
    }
    let place = PLACES[if index.is_multiple_of(2) { a } else { b }];
    let setting = r.pick(SETTINGS);
    let words = [80, 120, 160][r.below(3)];
    let expected_question = format!("Q: Where is the {item}?");
    let expected_answer = format!("A: {}.", capitalize(place));
    let prompt = format!(
        "Write a short passage of about {words} words for a young reader. Setting: {setting}. {name} puts the \
         {item} {place} early in the passage, then other small things happen. Mention where the {item} is only \
         once. End with these two lines exactly:\n{expected_question}\n{expected_answer}\n{RULES}",
    );
    Spec {
        kind: "facts",
        family: family | (1 << 63),
        prompt,
        need: "",
        lines: 0,
        max_words: 0,
        expected_question: Some(expected_question),
        expected_answer: Some(expected_answer),
        expected_title: None,
        dialogue_box: None,
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
}

/// Map common typographic characters to ASCII; refuse anything else.
pub fn clean(text: &str) -> Result<String, &'static str> {
    let mut out = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        match ch {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            '\u{2013}' | '\u{2014}' => out.push_str(", "),
            '\u{2026}' => out.push_str("..."),
            '\u{00A0}' => out.push(' '),
            '\r' => {}
            '\n' | ' '..='~' => out.push(ch),
            _ => return Err("non-ascii"),
        }
    }
    let mut out = out.replace(" ,", ",").replace(",,", ",");
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    if out.contains("<think>") || out.contains("</think>") {
        return Err("thinking");
    }
    if out.contains('*') || out.contains('#') || out.contains('_') || out.contains('`') {
        return Err("markdown");
    }
    if out.len() < 40 {
        return Err("short");
    }
    Ok(out)
}

/// Full `t4s-filter-3` specification check: format, line count, word cap,
/// exact typed Q/A and item-title expectations, and English dialogue-box fit.
/// Note: exact Q/A checking does not verify that the prose body is internally
/// consistent with the answer; audit prose support separately.
pub fn check_spec(spec: &Spec, text: &str) -> Result<(), &'static str> {
    let body: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if spec.lines > 0 && body.len() != spec.lines {
        return Err("line-count");
    }
    if spec.max_words > 0
        && body
            .iter()
            .any(|l| l.split_once(": ").map_or(*l, |(_, t)| t).split_whitespace().count() > spec.max_words)
    {
        return Err("line-too-long");
    }
    if !spec.need.is_empty() && !text.to_ascii_lowercase().contains(&spec.need.to_ascii_lowercase()) {
        return Err("missing-need");
    }
    match spec.kind {
        "dialogue" => {
            if !body.iter().all(|l| l.contains(": ")) {
                return Err("dialogue-format");
            }
        }
        "log" => {
            if !text.starts_with("Night ") {
                return Err("log-format");
            }
        }
        "townsfolk" => {
            if !body.iter().all(|l| l.contains(": ")) {
                return Err("townsfolk-format");
            }
        }
        "quest" => {
            if !text.starts_with("Quest: ") {
                return Err("quest-format");
            }
        }
        "item" => {
            if body.len() < 2 {
                return Err("item-format");
            }
            if let Some(title) = &spec.expected_title
                && body[0].trim() != title.as_str()
            {
                return Err("item-title");
            }
        }
        "facts" => {
            let n = body.len();
            if n < 3 || !body[n - 2].starts_with("Q: ") || !body[n - 1].starts_with("A: ") {
                return Err("facts-format");
            }
            if let Some(expected_q) = &spec.expected_question
                && body[n - 2].trim() != expected_q.as_str()
            {
                return Err("facts-question");
            }
            if let Some(expected_a) = &spec.expected_answer
                && body[n - 1].trim() != expected_a.as_str()
            {
                return Err("facts-answer");
            }
        }
        _ => {}
    }
    if let Some(dialogue_box) = spec.dialogue_box {
        for line in &body {
            dialogue_box.check_line(line)?;
        }
    }
    Ok(())
}

/// Legacy signature helper for format checks without typed spec expectations.
#[cfg(test)]
pub fn check_lines(kind: &str, need: &str, text: &str, lines: usize, max_words: usize) -> Result<(), &'static str> {
    let sp = Spec {
        kind: match kind {
            "story" => "story",
            "dialogue" => "dialogue",
            "caption" => "caption",
            "log" => "log",
            "townsfolk" => "townsfolk",
            "item" => "item",
            "sign" => "sign",
            "quest" => "quest",
            "facts" => "facts",
            _ => "other",
        },
        family: 0,
        prompt: String::new(),
        need: "",
        lines,
        max_words,
        expected_question: None,
        expected_answer: None,
        expected_title: None,
        dialogue_box: matches!(kind, "dialogue" | "townsfolk").then_some(DialogueBox::CHAT_REPLY_BOX),
    };
    if !need.is_empty() && !text.to_ascii_lowercase().contains(&need.to_ascii_lowercase()) {
        return Err("missing-need");
    }
    check_spec(&sp, text)
}

pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Read the JSON string value that follows `key` (searched from `from`).
fn json_field(body: &str, key: &str, from: usize) -> Option<String> {
    let at = body[from..].find(&format!("\"{key}\""))? + from + key.len() + 2;
    let rest = body[at..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut it = rest.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' | 'f' => {}
                'u' => {
                    let hex: String = (&mut it).take(4).collect();
                    let mut cp = u32::from_str_radix(&hex, 16).ok()?;
                    if (0xD800..0xDC00).contains(&cp) {
                        let lo: String = (&mut it).skip(2).take(4).collect();
                        let lo = u32::from_str_radix(&lo, 16).ok()?;
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                    }
                    out.push(char::from_u32(cp)?);
                }
                o => out.push(o),
            },
            c => out.push(c),
        }
    }
    None
}

fn json_number(body: &str, key: &str) -> Option<u64> {
    let at = body.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = body[at..].trim_start().strip_prefix(':')?.trim_start();
    rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

pub struct Server {
    pub host: String,
    pub model: String,
    pub temperature: f64,
    pub top_p: f64,
    pub max_tokens: u32,
}

impl Server {
    fn post(&self, path: &str, body: &str) -> Result<String, String> {
        let mut s = TcpStream::connect(&self.host).map_err(|e| format!("connect {}: {e}", self.host))?;
        s.set_read_timeout(Some(Duration::from_secs(900))).ok();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.host,
            body.len()
        );
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no http header")?;
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let mut payload = raw[split + 4..].to_vec();
        if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
            payload = dechunk(&payload)?;
        }
        let text = String::from_utf8(payload).map_err(|_| "response is not utf-8".to_string())?;
        if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
            let preview = &text[..text.floor_char_boundary(300)];
            return Err(format!("{}: {preview}", head.lines().next().unwrap_or("")));
        }
        Ok(text)
    }

    pub fn complete(&self, prompt: &str, seed: u64) -> Result<(String, u64), String> {
        let body = format!(
            "{{\"model\":{},\"messages\":[{{\"role\":\"user\",\"content\":{}}}],\"temperature\":{},\"top_p\":{},\
             \"max_tokens\":{},\"seed\":{seed},\"enable_thinking\":false,\"chat_template_kwargs\":{{\"enable_thinking\":false}}}}",
            json_str(&self.model),
            json_str(prompt),
            self.temperature,
            self.top_p,
            self.max_tokens
        );
        let resp = self.post("/v1/chat/completions", &body)?;
        let msg = resp.find("\"message\"").ok_or_else(|| {
            let preview = &resp[..resp.floor_char_boundary(300)];
            format!("no message in {preview}")
        })?;
        let content = json_field(&resp, "content", msg).ok_or("no content")?;
        let finish = json_field(&resp, "finish_reason", 0).unwrap_or_default();
        if finish == "length" {
            return Err("length".into());
        }
        Ok((content, json_number(&resp, "completion_tokens").unwrap_or(0)))
    }
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")?;
        let size_txt = String::from_utf8_lossy(&b[..eol]);
        let size = usize::from_str_radix(size_txt.split(';').next().unwrap().trim(), 16).map_err(|_| "bad chunk size")?;
        b = &b[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&b[..size.min(b.len())]);
        b = &b[(size + 2).min(b.len())..];
    }
}

fn manifest(args: &[String], seed: u64, srv: &Server) -> Result<String, String> {
    let get = |name: &str| flag(args, name).ok_or(format!("missing {name} (teacher provenance is required)"));
    let mut all = String::new();
    for i in 0..4096u64 {
        all.push_str(&spec(seed, i).prompt);
    }
    Ok(format!(
        "grammar\t{GRAMMAR}\nfilter\t{FILTER}\ngrammar_sha256_first4096\t{}\nseed\t{seed}\nteacher\t{}\nteacher_revision\t{}\n\
         teacher_license\t{}\nruntime\t{}\nquantization\t{}\nmodel_id\t{}\ntemperature\t{}\ntop_p\t{}\nmax_tokens\t{}\n\
         thinking\toff\nrole\t{}\n",
        crate::ckpt::sha256_hex(all.as_bytes()),
        get("--teacher")?,
        get("--teacher-revision")?,
        get("--teacher-license")?,
        get("--runtime")?,
        get("--quant")?,
        srv.model,
        srv.temperature,
        srv.top_p,
        srv.max_tokens,
        get("--role")?,
    ))
}

pub fn done_indices(path: &Path) -> HashSet<u64> {
    let mut set = HashSet::new();
    if let Ok(f) = std::fs::File::open(path) {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            if let Some(i) = line.split('\t').next().and_then(|x| x.parse().ok()) {
                set.insert(i);
            }
        }
    }
    set
}

fn static_manifest_lines(content: &str) -> String {
    let mut out = String::new();
    for line in content.lines() {
        if line.starts_with("kept\t")
            || line.starts_with("rejected\t")
            || line.starts_with("reject_reason.")
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Scans `gen.tsv` and `rejects.tsv` and appends deterministic kept/rejected
/// totals and per-reason counts to `manifest.tsv` without altering the static
/// provenance lines checked on resume.
fn write_manifest_counts(dir: &Path, base_manifest: &str) -> Result<(), String> {
    let kept = std::fs::File::open(dir.join("gen.tsv"))
        .map(|f| BufReader::new(f).lines().map_while(Result::ok).count())
        .unwrap_or(0);
    let mut rejected = 0usize;
    let mut reasons = std::collections::BTreeMap::<String, usize>::new();
    if let Ok(f) = std::fs::File::open(dir.join("rejects.tsv")) {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            let cols: Vec<&str> = line.splitn(5, '\t').collect();
            if cols.len() >= 4 {
                rejected += 1;
                *reasons.entry(cols[3].to_string()).or_insert(0) += 1;
            }
        }
    }
    let mut full = static_manifest_lines(base_manifest);
    full.push_str(&format!("kept\t{kept}\nrejected\t{rejected}\n"));
    for (reason, count) in reasons {
        full.push_str(&format!("reject_reason.{reason}\t{count}\n"));
    }
    std::fs::write(dir.join("manifest.tsv"), full).map_err(|e| e.to_string())
}

pub fn run(args: &[String]) -> Result<String, String> {
    let out = PathBuf::from(flag(args, "--out").ok_or("--out <dir> is required")?);
    let host = flag(args, "--server").unwrap_or("127.0.0.1:1234".into());
    let ip = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(&host);
    if !matches!(ip, "127.0.0.1" | "localhost" | "[::1]") {
        return Err("the teacher server must be on loopback; no remote services".into());
    }
    let seed: u64 = flag(args, "--seed").unwrap_or("1".into()).parse().map_err(|_| "bad --seed")?;
    let start: u64 = flag(args, "--start").unwrap_or("0".into()).parse().map_err(|_| "bad --start")?;
    let count: u64 = flag(args, "--count").ok_or("--count is required")?.parse().map_err(|_| "bad --count")?;
    let parallel: usize = flag(args, "--parallel").unwrap_or("16".into()).parse().map_err(|_| "bad --parallel")?;
    let srv = Arc::new(Server {
        host,
        model: flag(args, "--model").unwrap_or("default".into()),
        temperature: flag(args, "--temperature").unwrap_or("0.8".into()).parse().map_err(|_| "bad --temperature")?,
        top_p: flag(args, "--top-p").unwrap_or("0.95".into()).parse().map_err(|_| "bad --top-p")?,
        max_tokens: flag(args, "--max-tokens").unwrap_or("900".into()).parse().map_err(|_| "bad --max-tokens")?,
    });
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let man = manifest(args, seed, &srv)?;
    let man_path = out.join("manifest.tsv");
    match std::fs::read_to_string(&man_path) {
        Ok(old) if static_manifest_lines(&old) != man => {
            return Err(format!("{} differs from this run's settings; use a new --out", man_path.display()));
        }
        Ok(_) => {}
        Err(_) => std::fs::write(&man_path, &man).map_err(|e| e.to_string())?,
    }
    let gen_path = out.join("gen.tsv");
    let rej_path = out.join("rejects.tsv");
    let mut skip = done_indices(&gen_path);
    skip.extend(done_indices(&rej_path));
    let todo: Vec<u64> = (start..start + count).filter(|i| !skip.contains(i)).collect();
    let total = todo.len();
    let todo = Arc::new(todo);
    let next = Arc::new(AtomicU64::new(0));
    let open = |p: &Path| OpenOptions::new().create(true).append(true).open(p).map_err(|e| e.to_string());
    let keep = Arc::new(Mutex::new(open(&gen_path)?));
    let rej = Arc::new(Mutex::new(open(&rej_path)?));
    let stats = Arc::new(Mutex::new((0u64, 0u64, 0u64))); // kept, rejected, completion tokens
    let t0 = Instant::now();
    let mut handles = Vec::new();
    for _ in 0..parallel.max(1) {
        let (todo, next, keep, rej, stats, srv) = (todo.clone(), next.clone(), keep.clone(), rej.clone(), stats.clone(), srv.clone());
        handles.push(std::thread::spawn(move || -> Result<(), String> {
            loop {
                let k = next.fetch_add(1, Ordering::SeqCst) as usize;
                let Some(&index) = todo.get(k) else { return Ok(()) };
                let sp = spec(seed, index);
                let digest = crate::ckpt::sha256_hex(sp.prompt.as_bytes());
                let mut attempt = 0;
                let result = loop {
                    match srv.complete(&sp.prompt, seed.wrapping_mul(1_000_003).wrapping_add(index)) {
                        Err(e) if e != "length" && attempt < 5 => {
                            attempt += 1;
                            eprintln!("index {index}: {e}; retry {attempt}");
                            std::thread::sleep(Duration::from_secs(5 * attempt));
                        }
                        other => break other,
                    }
                };
                let (row, sink, ok, toks) = match result {
                    Ok((raw, toks)) => match clean(&raw).and_then(|t| check_spec(&sp, &t).map(|_| t)) {
                        Ok(text) => (format!("{index}\t{}\t{}\t{digest}\t{}\n", sp.kind, sp.family, escape(&text)), &keep, true, toks),
                        Err(why) => (format!("{index}\t{}\t{}\t{why}\t{}\n", sp.kind, sp.family, escape(&raw)), &rej, false, toks),
                    },
                    Err(e) if e == "length" => (format!("{index}\t{}\t{}\tlength\t\n", sp.kind, sp.family), &rej, false, 0),
                    Err(e) => return Err(format!("index {index}: {e}")),
                };
                {
                    let mut f = sink.lock().unwrap();
                    f.write_all(row.as_bytes()).map_err(|e| e.to_string())?;
                    f.flush().map_err(|e| e.to_string())?;
                }
                let mut s = stats.lock().unwrap();
                if ok { s.0 += 1 } else { s.1 += 1 }
                s.2 += toks;
                let n = s.0 + s.1;
                if n % 50 == 0 || n as usize == total {
                    let secs = t0.elapsed().as_secs_f64();
                    eprintln!("{n}/{total} kept {} rejected {} | {:.0} tok/s | {:.2} docs/s", s.0, s.1, s.2 as f64 / secs, n as f64 / secs);
                }
            }
        }));
    }
    for h in handles {
        h.join().map_err(|_| "worker panicked")??;
    }
    drop(keep);
    drop(rej);
    write_manifest_counts(&out, &man)?;
    let s = stats.lock().unwrap();
    Ok(format!("{}: kept {} rejected {} in {:.0}s ({} completion tokens)", out.display(), s.0, s.1, t0.elapsed().as_secs_f64(), s.2))
}

/// Print the specs for a range of indices, to review the grammar by eye.
pub fn specs(args: &[String]) -> Result<String, String> {
    let seed: u64 = flag(args, "--seed").unwrap_or("1".into()).parse().map_err(|_| "bad --seed")?;
    let start: u64 = flag(args, "--start").unwrap_or("0".into()).parse().map_err(|_| "bad --start")?;
    let count: u64 = flag(args, "--count").unwrap_or("10".into()).parse().map_err(|_| "bad --count")?;
    let mut out = String::new();
    let mut kinds = std::collections::BTreeMap::new();
    for i in start..start + count {
        let s = spec(seed, i);
        *kinds.entry(s.kind).or_insert(0u64) += 1;
        if count <= 50 {
            out.push_str(&format!("[{i} {} {}]\n{}\n\n", s.kind, s.family, s.prompt));
        }
    }
    out.push_str(&format!("{kinds:?}"));
    Ok(out)
}

/// Join the kept documents of one or more runs into a plain-text file with
/// `<|endoftext|>` separators, the input `corpus --text` reads.
///
/// Runs made with an older filter revision (`filter != FILTER`) are refused as
/// ineligible for the strict lane unless `--revalidate` is supplied, in which
/// case every row is rechecked against `spec(seed, index)` under `FILTER` and
/// failing rows are dropped with reason counts reported.
pub fn export(args: &[String]) -> Result<String, String> {
    let out = PathBuf::from(flag(args, "--out").ok_or("--out <file> is required")?);
    let runs: Vec<&String> = args
        .iter()
        .skip_while(|a| *a != "--runs")
        .skip(1)
        .take_while(|a| !a.starts_with("--"))
        .collect();
    if runs.is_empty() {
        return Err("--runs <dir>... is required".into());
    }
    let revalidate = args.iter().any(|a| a == "--revalidate");
    // --split dev|train writes plain documents of that split only, without
    // family tags, for `tokens4snes-cli eval --corpus`. The sealed test split
    // is never exported.
    let split = flag(args, "--split");
    let want: Option<fn(u16) -> bool> = match split.as_deref() {
        None => None,
        Some("dev") => Some(|b| b == 0),
        Some("train") => Some(|b| b >= 2),
        Some(other) => return Err(format!("--split {other}: expected dev or train (test stays sealed)")),
    };
    let mut exported = Vec::<String>::new();
    let mut dropped_reasons = std::collections::BTreeMap::<&'static str, u64>::new();
    let mut revalidated_runs = 0u64;
    for run in runs {
        let man = std::fs::read_to_string(Path::new(run).join("manifest.tsv"))
            .map_err(|e| format!("{run}: {e}"))?;
        let seed_str = man
            .lines()
            .find_map(|l| l.strip_prefix("seed\t"))
            .ok_or("manifest has no seed")?;
        let seed: u64 = seed_str.parse().map_err(|_| format!("{run}: invalid manifest seed"))?;
        let grammar = man
            .lines()
            .find_map(|l| l.strip_prefix("grammar\t"))
            .ok_or("manifest has no grammar")?;
        let run_filter = man
            .lines()
            .find_map(|l| l.strip_prefix("filter\t"))
            .unwrap_or("legacy-unversioned");
        let needs_recheck = run_filter != FILTER;
        if needs_recheck {
            if !revalidate {
                return Err(format!(
                    "{run}: filter {run_filter:?} is ineligible for the strict {FILTER} lane; pass --revalidate to recheck every row"
                ));
            }
            if grammar != GRAMMAR {
                return Err(format!(
                    "{run}: cannot revalidate grammar {grammar:?} with current build grammar {GRAMMAR:?}"
                ));
            }
            revalidated_runs += 1;
        }
        let run_key = format!("{grammar}/{seed_str}");
        let kept = std::fs::File::open(Path::new(run).join("gen.tsv"))
            .map_err(|e| format!("{run}: {e}"))?;
        for line in BufReader::new(kept).lines() {
            let line = line.map_err(|e| e.to_string())?;
            let cols: Vec<&str> = line.splitn(5, '\t').collect();
            let [index_str, _, family, spec_digest, text] = cols[..] else {
                return Err("short gen.tsv row".into());
            };
            let decoded = unescape(text);
            let final_text = if needs_recheck {
                let index: u64 = index_str
                    .parse()
                    .map_err(|_| format!("{run}: bad gen.tsv index {index_str:?}"))?;
                let sp = spec(seed, index);
                if crate::ckpt::sha256_hex(sp.prompt.as_bytes()) != spec_digest {
                    return Err(format!(
                        "{run}: index {index} spec digest disagrees with {GRAMMAR} seed {seed}"
                    ));
                }
                match clean(&decoded).and_then(|c| check_spec(&sp, &c).map(|_| c)) {
                    Ok(c) => c,
                    Err(reason) => {
                        *dropped_reasons.entry(reason).or_insert(0) += 1;
                        continue;
                    }
                }
            } else {
                decoded
            };
            // The family key carries the run and the seed, so two runs never share one by accident.
            let key = format!("{run_key}/{family}");
            match want {
                None => exported.push(format!("<|family:{key}|>\n{final_text}\n<|endoftext|>\n")),
                Some(keep) if keep(crate::corpus::family_bucket(&key)) => {
                    exported.push(format!("{final_text}\n<|endoftext|>\n"));
                }
                Some(_) => continue,
            }
        }
    }
    let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    for entry in &exported {
        f.write_all(entry.as_bytes()).map_err(|e| e.to_string())?;
    }
    let n = exported.len();
    if revalidated_runs > 0 {
        let dropped: u64 = dropped_reasons.values().sum();
        let detail = if dropped_reasons.is_empty() {
            "none".to_string()
        } else {
            dropped_reasons
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Ok(format!(
            "{}: {n} documents (revalidated {revalidated_runs} legacy run(s) under {FILTER}, dropped {dropped}: {detail})",
            out.display()
        ))
    } else {
        Ok(format!("{}: {n} documents", out.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "t4s-teach-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn specs_are_deterministic_and_pairs_share_a_family() {
        for i in 0..2000u64 {
            assert_eq!(spec(7, i).prompt, spec(7, i).prompt);
            let s = spec(7, i);
            if s.kind == "facts" {
                let twin = spec(7, i ^ 1);
                assert_eq!(twin.kind, "facts");
                assert_eq!(twin.family, s.family);
                assert_ne!(twin.prompt, s.prompt);
                assert_eq!(s.expected_question, twin.expected_question);
                assert_ne!(s.expected_answer, twin.expected_answer);
            }
        }
    }

    #[test]
    fn captions_and_items_enforce_typed_expectations() {
        let cap = (0..400).map(|i| spec(7, i)).find(|s| s.kind == "caption").unwrap();
        assert!(!cap.need.is_empty() && cap.prompt.contains(cap.need));
        let ok = format!("A red kite sits by a blue door. There are {} shells on the sand.", cap.need);
        assert_eq!(check_spec(&cap, &ok), Ok(()));
        assert_eq!(check_spec(&cap, "A red kite sits by a blue door."), Err("missing-need"));
        assert!((0..400).map(|i| spec(7, i)).filter(|s| !matches!(s.kind, "caption" | "item")).all(|s| s.need.is_empty()));

        let item = (0..400).map(|i| spec(7, i)).find(|s| s.kind == "item").unwrap();
        let title = item.expected_title.as_deref().unwrap();
        // Exact first-line title passes.
        assert_eq!(
            check_spec(&item, &format!("{title}\nA sturdy brass tool kept near the pier gate.")),
            Ok(())
        );
        // Item name appearing only in the description must be rejected.
        assert_eq!(
            check_spec(&item, &format!("Harbor Tool\nThis {title} helps guide the night boat.")),
            Err("item-title")
        );
        // Wrong case on the title line must also be rejected.
        assert_eq!(
            check_spec(&item, &format!("{}\nA sturdy tool kept near the pier.", title.to_uppercase())),
            Err("item-title")
        );
    }

    #[test]
    fn paired_facts_accept_valid_twins_and_reject_swapped_or_wrong_answers() {
        let even = (0..400u64)
            .step_by(2)
            .find(|&i| spec(7, i).kind == "facts")
            .unwrap();
        let sp_a = spec(7, even);
        let sp_b = spec(7, even + 1);
        let q = sp_a.expected_question.as_deref().unwrap();
        let ans_a = sp_a.expected_answer.as_deref().unwrap();
        let ans_b = sp_b.expected_answer.as_deref().unwrap();
        assert_ne!(ans_a, ans_b);

        let doc_a = format!("Mara walked across the quiet pier before dawn and set the item down.\n{q}\n{ans_a}");
        let doc_b = format!("Mara walked across the quiet pier before dawn and set the item down.\n{q}\n{ans_b}");
        assert_eq!(check_spec(&sp_a, &doc_a), Ok(()));
        assert_eq!(check_spec(&sp_b, &doc_b), Ok(()));
        // Swapped twin answer fails closed even though the Q:/A: prefixes are valid.
        assert_eq!(check_spec(&sp_a, &doc_b), Err("facts-answer"));
        assert_eq!(check_spec(&sp_b, &doc_a), Err("facts-answer"));
        // Wrong question fails closed.
        let bad_q = format!("Mara walked across the quiet pier.\nQ: Where is the other item?\n{ans_a}");
        assert_eq!(check_spec(&sp_a, &bad_q), Err("facts-question"));
    }

    #[test]
    fn dialogue_box_enforces_actual_wrapping_and_glyph_budget() {
        let ok = "Ada: The lamp is lit.\nTraveler: Thank you, Ada.";
        assert_eq!(check_lines("dialogue", "", ok, 2, 15), Ok(()));
        assert_eq!(check_lines("dialogue", "", ok, 3, 15), Err("line-count"));
        assert_eq!(check_lines("dialogue", "", ok, 2, 3), Err("line-too-long"));
        assert_eq!(check_lines("dialogue", "", "Ada: one two three four", 1, 4), Ok(()));

        // 9 long words pass max_words=15 easily, yet wrap to 5 rows in the
        // 30-column CHAT_REPLY_BOX (4-row budget) and must be rejected.
        let long_words = "Ada: uncharacteristically miscommunication straightforwardly counterclockwise misunderstanding troubleshooting disproportionately enthusiastically acknowledgements";
        let words_after_speaker = long_words.split_once(": ").unwrap().1.split_whitespace().count();
        assert!(words_after_speaker <= 15, "word count {words_after_speaker} must pass the word cap");
        assert_eq!(
            check_lines("dialogue", "", long_words, 1, 15),
            Err("box-overflow")
        );

        // Single word wider than 30 cells forces a hard break in reading_wrap.
        assert_eq!(
            check_lines("townsfolk", "", "Ada: supercalifragilisticexpialidocious", 1, 14),
            Err("box-overflow")
        );

        // Characters outside chat_font (like brackets or semicolons) collapse to `?`.
        assert_eq!(
            check_lines("dialogue", "", "Ada: Check the gate; it opens soon.", 1, 15),
            Err("box-glyph")
        );
        assert_eq!(
            check_lines("townsfolk", "", "Ada: Look at [this] lamp.", 1, 14),
            Err("box-glyph")
        );
    }

    #[test]
    fn export_guards_legacy_filter_and_revalidates_with_reason_counts() {
        let root = temp_dir("legacy-export");
        let run_dir = root.join("run-legacy");
        std::fs::create_dir_all(&run_dir).unwrap();
        let seed = 7u64;

        let fact_idx = (0..400u64).step_by(2).find(|&i| spec(seed, i).kind == "facts").unwrap();
        let item_idx = (0..400u64).find(|&i| spec(seed, i).kind == "item").unwrap();
        let dial_idx = (0..400u64).find(|&i| spec(seed, i).kind == "dialogue").unwrap();

        let sp_fact_ok = spec(seed, fact_idx);
        let sp_fact_bad = spec(seed, fact_idx + 1);
        let sp_item_bad = spec(seed, item_idx);
        let sp_dial_bad = spec(seed, dial_idx);

        let good_fact = format!(
            "The keeper walked across the harbor wall before dusk and hid it safely.\n{}\n{}",
            sp_fact_ok.expected_question.as_deref().unwrap(),
            sp_fact_ok.expected_answer.as_deref().unwrap(),
        );
        // Swapped answer for the odd twin.
        let swapped_fact = format!(
            "The keeper walked across the harbor wall before dusk and hid it safely.\n{}\n{}",
            sp_fact_bad.expected_question.as_deref().unwrap(),
            sp_fact_ok.expected_answer.as_deref().unwrap(),
        );
        // Item title placed only in description.
        let bad_item = format!(
            "Harbor Gear\nThis {} is kept dry in the stone shed near the pier.",
            sp_item_bad.expected_title.as_deref().unwrap()
        );
        // Dialogue with exact line count and <= 15 words/line, but line 0 overflows 30x4 box.
        let mut bad_dial = String::from(
            "Ada: uncharacteristically miscommunication straightforwardly counterclockwise misunderstanding troubleshooting disproportionately enthusiastically acknowledgements",
        );
        for _ in 1..sp_dial_bad.lines {
            bad_dial.push_str("\nTraveler: Understood, I will check the pier right away.");
        }

        std::fs::write(
            run_dir.join("manifest.tsv"),
            format!("grammar\t{GRAMMAR}\nfilter\tt4s-filter-2\nseed\t{seed}\n"),
        )
        .unwrap();
        let mut gen_rows = String::new();
        for (idx, sp, text) in [
            (fact_idx, &sp_fact_ok, &good_fact),
            (fact_idx + 1, &sp_fact_bad, &swapped_fact),
            (item_idx, &sp_item_bad, &bad_item),
            (dial_idx, &sp_dial_bad, &bad_dial),
        ] {
            let digest = crate::ckpt::sha256_hex(sp.prompt.as_bytes());
            writeln!(gen_rows, "{idx}\t{}\t{}\t{digest}\t{}", sp.kind, sp.family, escape(text)).unwrap();
        }
        std::fs::write(run_dir.join("gen.tsv"), gen_rows).unwrap();

        let out_file = root.join("export.txt");
        // Without --revalidate, the legacy run is explicitly refused as ineligible.
        let err = export(&[
            "--out".into(),
            out_file.to_string_lossy().into_owned(),
            "--runs".into(),
            run_dir.to_string_lossy().into_owned(),
        ])
        .unwrap_err();
        assert!(err.contains("ineligible") && err.contains("t4s-filter-2"), "{err}");
        assert!(!out_file.exists());

        // With --revalidate, only the valid row survives and all 3 rejection reasons are reported.
        let msg = export(&[
            "--out".into(),
            out_file.to_string_lossy().into_owned(),
            "--revalidate".into(),
            "--runs".into(),
            run_dir.to_string_lossy().into_owned(),
        ])
        .unwrap();
        assert!(msg.contains("1 documents"), "{msg}");
        assert!(msg.contains("dropped 3"), "{msg}");
        assert!(msg.contains("box-overflow=1"), "{msg}");
        assert!(msg.contains("facts-answer=1"), "{msg}");
        assert!(msg.contains("item-title=1"), "{msg}");
        let exported = std::fs::read_to_string(&out_file).unwrap();
        assert!(exported.contains(sp_fact_ok.expected_answer.as_deref().unwrap()));
        assert!(!exported.contains("Harbor Gear"));

        // Manifest counts helper writes deterministic totals and reason counts.
        std::fs::write(
            run_dir.join("rejects.tsv"),
            "10\tfacts\t5\tfacts-answer\tbad\n11\titem\t6\titem-title\tbad\n12\titem\t7\titem-title\tbad\n",
        )
        .unwrap();
        let base_man = format!("grammar\t{GRAMMAR}\nfilter\t{FILTER}\nseed\t{seed}\n");
        write_manifest_counts(&run_dir, &base_man).unwrap();
        let updated = std::fs::read_to_string(run_dir.join("manifest.tsv")).unwrap();
        assert!(updated.contains("filter\tt4s-filter-3\n"), "{updated}");
        assert!(updated.contains("kept\t4\nrejected\t3\n"), "{updated}");
        assert!(updated.contains("reject_reason.facts-answer\t1\n"), "{updated}");
        assert!(updated.contains("reject_reason.item-title\t2\n"), "{updated}");
        assert_eq!(static_manifest_lines(&updated), base_man);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clean_maps_typography_and_refuses_markdown() {
        assert_eq!(clean("\u{201C}Hi,\u{201D} she said \u{2014} softly. And then she went home to bed.").unwrap(),
            "\"Hi,\" she said, softly. And then she went home to bed.");
        assert_eq!(clean("**Title**\nOnce upon a time there was a cat who sat."), Err("markdown"));
        assert_eq!(clean("Caf\u{00E9} was the name of the little shop by the sea."), Err("non-ascii"));
    }

    #[test]
    fn json_field_reads_escapes_and_surrogates() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"a\"b\nc \u00e9 \ud83d\ude00"},"finish_reason":"stop"}]}"#;
        let at = body.find("\"message\"").unwrap();
        assert_eq!(json_field(body, "content", at).unwrap(), "a\"b\nc \u{e9} \u{1F600}");
        assert_eq!(json_field(body, "finish_reason", 0).unwrap(), "stop");
    }

    #[test]
    fn escape_roundtrips() {
        let s = "a\tb\nc\\d";
        assert_eq!(unescape(&escape(s)), s);
    }

    #[test]
    fn dechunk_joins_chunks() {
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(), b"abcde");
    }
}
