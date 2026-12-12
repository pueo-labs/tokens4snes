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
pub const GRAMMAR: &str = "t4s-scenes-6";
/// Version of the keep/reject rules applied to teacher output.
pub const FILTER: &str = "t4s-filter-2";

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

/// One tone of 16-bit console writing. Console games of the period were
/// written for every age: cozy villages sit beside wars, curses, murders,
/// ruined futures and grief. Each document draws one tone, and the tone
/// brings its own settings, casts, conflicts and endings, mixed with the
/// shared lists above.
struct Tone {
    name: &'static str,
    /// Percent of documents drawn with this tone; the table sums to 100.
    weight: usize,
    /// How the teacher should sound.
    voice: &'static str,
    /// One adjective for short game text, as in "a {adj} console adventure".
    adj: &'static str,
    styles: &'static [&'static str],
    settings: &'static [&'static str],
    cast: &'static [&'static str],
    problems: &'static [&'static str],
    endings: &'static [&'static str],
    events: &'static [&'static str],
    items: &'static [&'static str],
}

const TONES: &[Tone] = &[
    Tone {
        name: "cozy",
        weight: 18,
        voice: "warm, gentle and cozy, the voice of a good picture book or a gentle adventure game",
        adj: "friendly",
        styles: STYLES,
        settings: SETTINGS,
        cast: KINDS,
        problems: PROBLEMS,
        endings: ENDINGS,
        events: EVENTS,
        items: ITEMS,
    },
    Tone {
        name: "adventure",
        weight: 22,
        voice: "a heroic adventure with real danger, courage and cost, written for teens and adults",
        adj: "heroic",
        styles: &["a heroic quest", "a sea voyage", "a treasure hunt in ruins", "a journey across a dangerous land", "a tale of a small band against a large army", "an escape from a fortress", "a sky pirate adventure", "a rescue mission", "a tournament story", "a dungeon delve"],
        settings: &["a burning border fort", "a mountain pass held by bandits", "a sunken temple full of traps", "a sky harbor under attack", "a desert city behind high walls", "a ruined bridge over a gorge", "a pirate cove at low tide", "a fortress prison on a rock", "an ancient tower above the clouds", "a frozen battlefield", "a mine overrun by monsters", "a jungle river at night", "the deck of a warship in a storm", "a cave where a dragon sleeps", "a city gate at the last hour before it closes"],
        cast: &["sellsword", "young squire", "disgraced knight", "sky pirate captain", "thief with a conscience", "royal guard", "wandering swordswoman", "old soldier", "exiled prince", "ranger", "treasure hunter", "war mage", "ship's gunner", "blacksmith's daughter", "deserter", "bounty hunter"],
        problems: &["an army will reach the town by dawn", "the crown has been stolen", "a friend has been taken prisoner", "the only map is in enemy hands", "the bridge must be held until the others escape", "a monster blocks the only pass", "the ship is sinking far from shore", "the hero is badly wounded", "a traitor is among the crew", "the treasure is guarded by something old", "the gate key was lost in the river", "the band must split up to survive"],
        endings: &["a victory that costs something", "triumphant and loud", "a last stand that holds", "with the band riding on toward a bigger fight", "hopeful, with wounds that will heal slowly", "with a friend lost and a promise kept", "with the enemy driven back for now"],
        events: &["smoke rises from the mainland", "warships pass without lights", "a wounded soldier rows to the rocks", "signal fires burn along the coast", "the beam catches a sail that should not be there", "cannon sounds far out at sea"],
        items: &["Iron Sword", "Oak Shield", "Healing Salve", "Smoke Bomb", "Grappling Hook", "Rope Bridge Kit", "Fire Arrows", "War Horn", "Sealed Orders", "Dragon Scale", "Climbing Spikes", "Bandage Roll"],
    },
    Tone {
        name: "mystery",
        weight: 14,
        voice: "a tense, eerie mystery where clues add up and something is wrong, written for teens and adults",
        adj: "eerie",
        styles: &["a murder mystery in a closed house", "a ghost story", "a detective case", "a tale of a missing person", "a mystery on a stranded train", "a haunted manor story", "a cursed village tale", "a story of a secret society"],
        settings: &["a manor cut off by snow", "a stranded night train", "an abandoned asylum on a hill", "a fog-bound fishing town where everyone lies", "a theater where the lead actor vanished", "a lighthouse whose keeper is missing", "a museum after a robbery", "a village that will not talk about the old well", "a ship found drifting with no crew", "a graveyard at the edge of a marsh", "a hotel where the clocks all stopped at once"],
        cast: &["detective", "inspector", "nervous butler", "widow", "gravedigger", "medium", "doctor with a secret", "reporter", "heir to the house", "night porter", "priest", "stranger in a long coat"],
        problems: &["a body is found in a locked room", "someone in the house is lying", "the same stranger appears in old photographs", "a letter arrives from someone long dead", "a guest disappears during the night", "the footprints lead in but not out", "the will has been changed", "the town forgets something every night", "a bell rings in a tower with no bell"],
        endings: &["with the truth revealed and no one happy about it", "with one question left unanswered", "with the culprit caught by a small clue", "chilling, with the danger not quite over", "with a twist that changes an earlier scene", "quiet, with the case closed and a grave visited"],
        events: &["a voice on a dead channel", "a ship that will not answer", "lights moving under the water", "footsteps on the stairs when no one is there", "the relief keeper does not arrive", "the log has a page that someone tore out"],
        items: &["Brass Lantern", "Torn Letter", "Locket", "Skeleton Key", "Magnifier", "Old Photograph", "Diary Page", "Silver Bullet", "Black Candle", "Train Ticket", "Bloody Glove", "Grave Map"],
    },
    Tone {
        name: "drama",
        weight: 14,
        voice: "a serious drama about loss, duty, regret and hard choices; sad things may happen and stay sad; written for teens and adults",
        adj: "serious",
        styles: &["a war story", "a tragedy", "a story of a family split by a choice", "a tale of an old hero's last journey", "a story of exile", "a story about a promise between two rivals", "a story of a town after a disaster"],
        settings: &["a field hospital behind the lines", "a village rebuilt after a flood", "a refugee camp at the border", "a throne room during a coup", "a mining town after the mine closed", "an empty house the morning after a funeral", "a prison camp in winter", "a ship carrying soldiers home", "a castle under siege for a year"],
        cast: &["widowed farmer", "veteran", "medic", "young queen", "general who lost the war", "orphan", "former friend turned enemy", "priestess", "exile", "dying king", "soldier going home", "mother searching for her son"],
        problems: &["a friend must be left behind", "an old crime comes to light", "the war has taken someone dear", "the town must choose who leaves on the last ship", "a promise made long ago must now be broken or kept", "the hero is not welcome at home", "a sibling joined the other side", "an illness has no cure", "the kingdom will fall either way"],
        endings: &["bittersweet, with grief and a small hope", "tragic but meaningful", "quiet, with a goodbye", "with forgiveness that comes too late", "with a sacrifice that saves others", "with a new life begun among ruins"],
        events: &["the supply boat brings a list of the dead", "a soldier on leave asks to send a letter home", "the war ends on the radio and no one cheers", "a grave is dug on the hill", "an old friend arrives under guard"],
        items: &["Dog Tags", "Last Letter", "Wedding Ring", "Medal of Valor", "Faded Flag", "Field Kit", "Pressed Flower", "Officer's Coat", "Burned Map", "Child's Drawing"],
    },
    Tone {
        name: "comedy",
        weight: 10,
        voice: "dry, witty comedy for older players, with sharp lines and absurd situations, never silly baby talk",
        adj: "comic",
        styles: &["a comedy of errors", "a heist that goes wrong", "a story about a terrible hero", "a farce at a royal dinner", "a tale of a con artist", "a story about very bad wizards"],
        settings: &["a royal banquet where everything goes wrong", "a wizard school during exams", "a tavern after a brawl", "a heist in a bank run by goblins", "a cursed castle where the curse is mostly rude", "a hero guild that never gets jobs", "a merchant ship full of the wrong cargo"],
        cast: &["useless hero", "sarcastic familiar", "con artist", "overworked innkeeper", "pompous wizard", "bored dragon", "tax collector", "bard who cannot sing", "goblin accountant", "retired villain"],
        problems: &["the hero has been paid to do nothing", "the prophecy named the wrong person", "the spell turned the king into a chair", "two thieves rob the same house the same night", "the monster wants a refund", "the ship carries ten thousand chickens", "the villain has retired and wants peace"],
        endings: &["with a punchline that pays off an early detail", "warm and funny", "with everyone worse off and laughing", "with the fool somehow winning", "with a smug character getting what they deserve"],
        events: &["a duck lands on the lens and refuses to leave", "the radio picks up a cooking show from far away", "the inspector arrives on the wrong day", "the fog horn is used to win an argument"],
        items: &["Rubber Sword", "Fake Mustache", "Cursed Spoon", "Fake Map", "Royal Pardon", "Very Old Cheese", "Talking Hat", "Unpaid Bill", "Hero License", "Spare Crown"],
    },
    Tone {
        name: "dark fantasy",
        weight: 11,
        voice: "dark fantasy: curses, fallen kingdoms, cruel bargains and grim courage, written for teens and adults; grim but never gory",
        adj: "dark fantasy",
        styles: &["a dark fantasy tale", "a tale of a curse and its price", "a story of a fallen kingdom", "a vampire hunter's tale", "a story of a bargain with a demon", "a witch trial story", "a tale of the last knight of a dead order"],
        settings: &["a kingdom where the sun has not risen in a year", "a cathedral taken by the dead", "a black forest where the trees whisper", "a castle built on a sealed gate", "a plague city behind closed walls", "a battlefield of fallen giants", "a witch's tower above a drowned village", "a crypt beneath the royal palace", "a frozen throne room"],
        cast: &["vampire hunter", "cursed knight", "witch", "necromancer's apprentice", "fallen paladin", "plague doctor", "demon in human form", "last priest of a dead god", "grave keeper", "masked queen", "werewolf who hides it"],
        problems: &["a demon has come to collect a debt", "the dead are rising in the old city", "the curse spreads to anyone who touches the sword", "the king made a pact that his children must pay", "a holy relic was a lie", "the hero is slowly turning into the thing they hunt", "the seal on the gate is breaking"],
        endings: &["grim, with the evil held back at a terrible price", "with the curse passed to someone new", "with a cruel bargain kept", "with dawn returning to a ruined land", "with the hero walking alone into the dark"],
        events: &["a black ship anchors without a sound", "the beam shows figures walking on the water", "every bird on the island leaves at once", "a bell tolls from the drowned village", "a stranger asks for shelter and casts no shadow"],
        items: &["Silver Dagger", "Holy Water", "Bone Charm", "Cursed Ring", "Black Grimoire", "Plague Mask", "Ward Candle", "Blood Moon Gem", "Iron Stake", "Soul Lantern"],
    },
    Tone {
        name: "science fiction",
        weight: 11,
        voice: "science fiction: lonely stations, machines with minds, ruined future cities and strange worlds, written for teens and adults",
        adj: "science fiction",
        styles: &["a space adventure", "a tale of a robot who wakes up", "a story of a colony on a far world", "a cyber city mystery", "a story after the end of the old world", "a time travel story", "a story aboard a damaged starship"],
        settings: &["a mining colony on a frozen moon", "a starship drifting with its engines dead", "a neon city under endless rain", "a robot factory that never stopped", "a desert of rusted war machines", "a research base under the sea", "a space station orbiting a dying star", "a city ruled by one computer", "a crashed ship on a jungle planet", "a train that runs across a ruined continent"],
        cast: &["android", "starship pilot", "salvager", "colony doctor", "rogue AI", "cyborg soldier", "hacker", "mechanic", "last scientist", "smuggler", "clone", "station commander"],
        problems: &["the air on the station is running out", "the ship's computer is hiding something", "a signal from a dead world is getting closer", "the colony's reactor is failing", "an android must decide whom to obey", "the crew wakes up with years missing", "the machines have stopped following orders", "the rescue ship will only take ten"],
        endings: &["hopeful, with a new signal answering", "lonely and strange", "with a machine choosing to be kind", "with the ship limping home", "with a sacrifice no one will ever know about", "with the colony saved and the cost hidden"],
        events: &["a satellite falls burning into the sea", "the radio picks up a machine voice counting down", "the beam lights a ship made of no known metal", "the stars in the north go out one by one", "a drone lands on the gallery and waits"],
        items: &["Power Cell", "Keycard", "Med Kit", "Laser Cutter", "Ration Pack", "Data Chip", "Oxygen Tank", "Repair Drone", "Signal Beacon", "Plasma Pistol", "Star Map", "Memory Core"],
    },
];

/// Extra names for the older tones, drawn alongside the shared names.
const NAMES_OLDER: &[&str] = &[
    "Kael", "Serra", "Vance", "Doran", "Ysolde", "Corvin", "Mireille", "Hask", "Talia", "Brenna", "Garrick", "Lyra",
    "Edric", "Nadia", "Silas", "Varo", "Imre", "Zofia", "Cassius", "Orla", "Desmond", "Rhea", "Toma", "Unit Nine",
];

/// Story features for the older tones.
const FEATURES_OLDER: &[&str] = &[
    "a betrayal by someone trusted", "a sacrifice", "a reveal that changes an earlier scene", "a hard choice with no clean answer",
    "a line of dialogue that is a lie", "an enemy who is right about something", "a death that matters", "a quiet moment before a fight",
    "a clue hidden in plain sight", "a joke in a dark moment", "a promise that cannot be kept", "an old wound that still hurts",
];

/// Counted caption things for the older tones; plurals are formed with "s".
const THINGS_OLDER: &[&str] = &["sword", "shield", "banner", "cannon", "crystal", "robot", "tombstone", "campfire", "skull", "crow", "helmet", "spear"];

fn pick_tone(r: &mut Rng) -> &'static Tone {
    let mut roll = r.below(100);
    for t in TONES {
        if roll < t.weight {
            return t;
        }
        roll -= t.weight;
    }
    &TONES[0]
}

impl Tone {
    fn cozy(&self) -> bool {
        self.name == "cozy"
    }
    /// A tone list most of the time, the shared list otherwise.
    fn mix<'a>(&self, r: &mut Rng, own: &[&'a str], shared: &[&'a str]) -> &'a str {
        if self.cozy() || r.below(10) < 7 { r.pick(own) } else { r.pick(shared) }
    }
    /// Settings carry the tone, so the older tones borrow a shared one rarely.
    fn setting(&self, r: &mut Rng) -> &'static str {
        if self.cozy() || r.below(10) > 0 { r.pick(self.settings) } else { r.pick(SETTINGS) }
    }
    fn name(&self, r: &mut Rng) -> &'static str {
        if self.cozy() || r.below(2) == 0 { r.pick(NAMES) } else { r.pick(NAMES_OLDER) }
    }
    fn role(&self, r: &mut Rng) -> &'static str {
        self.mix(r, self.cast, ROLES)
    }
    fn feature(&self, r: &mut Rng) -> &'static str {
        if self.cozy() { r.pick(FEATURES) } else { self.mix(r, FEATURES_OLDER, FEATURES) }
    }
    fn thing(&self, r: &mut Rng) -> &'static str {
        if self.cozy() || r.below(3) > 0 { r.pick(THINGS) } else { r.pick(THINGS_OLDER) }
    }
}

pub struct Spec {
    pub kind: &'static str,
    /// The tone drawn for this document.
    pub tone: &'static str,
    /// Paired documents share a family; the facts kind flips one fact.
    pub family: u64,
    pub prompt: String,
    /// A word the output must contain, such as the caption's stated count.
    pub need: &'static str,
    /// For line-based kinds: exact line count and a per-line word cap (0 = unchecked).
    pub lines: usize,
    pub max_words: usize,
}

const RULES: &str = "Use plain ASCII text only: straight quotes, no dashes longer than a hyphen, no emoji, \
no markdown, no title, no headings, no lists unless asked. Content fits a teen-rated 16-bit console game: danger, \
fights, fear, grief and death may happen, but no gore, no sexual content and no slurs. Invent everything: no real \
people, brands or existing games. Output only the requested text.";

/// Plain wording for a small model, without writing down to the reader.
const PLAIN: &str = "Use plain, common words, since the reader is a very small model, but write natural adult \
sentences of varied length, never choppy and never babyish.";

pub fn spec(seed: u64, index: u64) -> Spec {
    // The facts kind works in pairs: even and odd index share a family.
    let slot = Rng::new(seed, index / 2).next() % 100;
    let mut r = Rng::new(seed, index);
    if slot < 12 {
        return facts(seed, index);
    }
    let roll = r.below(88) + 12;
    let tone = pick_tone(&mut r);
    let family = index;
    if (60..84).contains(&roll) {
        return game_text(roll, family, tone, &mut r);
    }
    let base = Spec { kind: "", tone: tone.name, family, prompt: String::new(), need: "", lines: 0, max_words: 0 };
    if roll < 42 {
        let name = tone.name(&mut r);
        let who = tone.role(&mut r);
        let mut other = tone.name(&mut r);
        while other == name {
            other = tone.name(&mut r);
        }
        let other_kind = tone.role(&mut r);
        let two = r.below(2) == 0;
        let words = [120, 180, 250, 320][r.below(4)];
        let cast = if two {
            format!("{name}, a {who}, and {other}, a {other_kind}")
        } else {
            format!("{name}, a {who}")
        };
        let style = r.pick(tone.styles);
        let prompt = format!(
            "Write {style}, about {words} words, as the story text of a 16-bit console game. Tone: {}. {PLAIN} \
             Setting: {}. Characters: {cast}. Important object: {}. Problem: {}. Include {}. The ending should be \
             {}. Plan the story first in your head: a clear start, a middle where someone tries something and it \
             changes things, and an end that resolves the problem. Every event must be caused by an earlier one, \
             objects stay where they were put, and characters want things and act on them. No sentence may be \
             there only to fill space. {RULES}",
            tone.voice,
            tone.setting(&mut r),
            r.pick(OBJECTS),
            r.pick(tone.problems),
            tone.feature(&mut r),
            r.pick(tone.endings),
        );
        Spec { kind: "story", prompt, ..base }
    } else if roll < 60 {
        let role = tone.role(&mut r);
        let name = tone.name(&mut r);
        let lines = 4 + r.below(7);
        let fact_a = format!("the {} is {}", r.pick(&["key", "map", "boat", "letter", "lamp", "bell", "coin purse"]), r.pick(PLACES));
        let fact_b = format!("the {} leaves {}", r.pick(&["ferry", "mail boat", "caravan", "night train"]), r.pick(TIMES));
        let prompt = format!(
            "Write a short scene of dialogue from a {} console adventure game. Tone: {}. The speakers are {name}, a \
             {role}, and the Traveler (the player). Setting: {}. Situation: {}. These facts are true and any line \
             that mentions them must agree: {fact_a}; {fact_b}. Write exactly {lines} lines. Each line starts with \
             the speaker's name and a colon, like \"{name}: \" or \"Traveler: \", and has at most 15 words. Plain \
             words and a clear personality. {RULES}",
            tone.adj,
            tone.voice,
            tone.setting(&mut r),
            r.pick(SITUATIONS),
        );
        Spec { kind: "dialogue", prompt, lines, max_words: 15, ..base }
    } else if roll < 92 {
        let n = 2 + r.below(3);
        // Three different things: two placed objects and one counted kind.
        let ta = tone.thing(&mut r);
        let mut tb = tone.thing(&mut r);
        while tb == ta {
            tb = tone.thing(&mut r);
        }
        let mut tc = tone.thing(&mut r);
        while tc == ta || tc == tb {
            tc = tone.thing(&mut r);
        }
        let a = format!("a {} {ta}", r.pick(COLORS));
        let b = format!("a {} {tb}", r.pick(COLORS));
        let count = ["two", "three", "four", "five"][r.below(4)];
        let prompt = format!(
            "Write the caption for a single picture, like the text under a scene in a {} console game. Use \
             exactly {n} sentences. Setting: {}. The picture shows {a} {} {b}. There are exactly {count} {}s in \
             the scene; write the word \"{count}\" once when you mention them and never give a different number. \
             Say where things are and what color they are, in plain words. Say only what can be seen, nothing \
             about sounds, smells or feelings. {RULES}",
            tone.adj,
            tone.setting(&mut r),
            r.pick(RELATIONS),
            tc,
        );
        Spec { kind: "caption", prompt, need: count, ..base }
    } else {
        let station = r.pick(STATIONS);
        let entries = 3 + r.below(4);
        let night = 1 + r.below(30);
        let prompt = format!(
            "Write the logbook of the night keeper at {station}, a lonely radio and lighthouse station. Write \
             {entries} short entries, starting with night {night} and counting up. Each entry starts with \
             \"Night N.\" and has two to four short sentences. Events to include, in any order: {}; {}. Tone: {}. \
             Keep details consistent between entries. {RULES}",
            tone.mix(&mut r, tone.events, EVENTS),
            tone.mix(&mut r, tone.events, EVENTS),
            tone.voice,
        );
        Spec { kind: "log", prompt, ..base }
    }
}

/// Short game text: townsfolk remarks, item descriptions, signs and quest
/// log entries, the kinds of lines a console adventure shows in a text box.
fn game_text(roll: usize, family: u64, tone: &Tone, r: &mut Rng) -> Spec {
    let setting = tone.setting(r);
    let adj = tone.adj;
    let base = Spec { kind: "", tone: tone.name, family, prompt: String::new(), need: "", lines: 0, max_words: 0 };
    if roll < 68 {
        let name = tone.name(r);
        let role = tone.role(r);
        let lines = 1 + r.below(3);
        let prompt = format!(
            "Write what {name}, a {role} in {setting}, says when the player talks to them in a {adj} console \
             adventure game. Write {lines} line(s), each starting with \"{name}: \" and at most 14 words. Give the \
             character a clear personality and mention one concrete detail of the place: {}. {RULES}",
            tone.mix(r, tone.events, EVENTS),
        );
        Spec { kind: "townsfolk", prompt, lines, max_words: 14, ..base }
    } else if roll < 74 {
        let item = tone.mix(r, tone.items, ITEMS);
        let prompt = format!(
            "Write the description shown in a {adj} console adventure game's item menu for the {item}. The first \
             line is exactly \"{item}\". Then one or two short sentences, at most 24 words in total, saying what it \
             is and hinting at a use, with a little character. {RULES}"
        );
        Spec { kind: "item", prompt, need: item, ..base }
    } else if roll < 78 {
        let prompt = format!(
            "Write the text of a sign, note or notice the player reads in {setting} in a {adj} console adventure \
             game. Two to four short lines. It should be useful, funny or unsettling and fit the place, for \
             example {}. {RULES}",
            r.pick(SITUATIONS),
        );
        Spec { kind: "sign", prompt, ..base }
    } else {
        let name = tone.name(r);
        let prompt = format!(
            "Write a quest log entry from a {adj} console adventure game. The first line starts with \"Quest: \" \
             and a short title. Then two or three short sentences: who asked ({name}, a {}), what is needed ({}), \
             and where to look ({}). {RULES}",
            tone.role(r),
            r.pick(OBJECTS),
            r.pick(PLACES),
        );
        Spec { kind: "quest", prompt, ..base }
    }
}

/// A paired fact family: both members share every choice except one fact,
/// so a model must read the passage to answer the closing question.
fn facts(seed: u64, index: u64) -> Spec {
    let family = index / 2;
    let mut r = Rng::new(seed ^ 0xFAC7, family);
    let tone = pick_tone(&mut r);
    let name = tone.name(&mut r);
    let item = r.pick(&["key", "map", "lantern", "letter", "kite", "compass", "bell", "basket"]);
    let a = r.below(PLACES.len());
    let mut b = r.below(PLACES.len());
    while b == a {
        b = r.below(PLACES.len());
    }
    let place = PLACES[if index.is_multiple_of(2) { a } else { b }];
    let setting = tone.setting(&mut r);
    let words = [80, 120, 160][r.below(3)];
    let prompt = format!(
        "Write a short passage of about {words} words from a console game's story text. Tone: {}. {PLAIN} \
         Setting: {setting}. {name} puts the {item} {place} early in the passage, then other things happen. \
         Mention where the {item} is only once, and nobody moves it afterwards. End with these two lines exactly:\nQ: Where is the {item}?\nA: {cap}.\n{RULES}",
        tone.voice,
        cap = capitalize(place),
    );
    Spec { kind: "facts", tone: tone.name, family: family | (1 << 63), prompt, need: "", lines: 0, max_words: 0 }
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

/// Format checks, plus exact line count and per-line word cap when given.
/// Word counts exclude the "Name:" speaker prefix.
pub fn check_lines(kind: &str, need: &str, text: &str, lines: usize, max_words: usize) -> Result<(), &'static str> {
    let body: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines > 0 && body.len() != lines {
        return Err("line-count");
    }
    if max_words > 0 && body.iter().any(|l| l.split_once(": ").map_or(*l, |(_, t)| t).split_whitespace().count() > max_words) {
        return Err("line-too-long");
    }
    if !need.is_empty() && !text.to_ascii_lowercase().contains(&need.to_ascii_lowercase()) {
        return Err("missing-need");
    }
    match kind {
        "dialogue" => {
            if text.lines().filter(|l| !l.trim().is_empty()).all(|l| l.contains(": ")) {
                Ok(())
            } else {
                Err("dialogue-format")
            }
        }
        "log" => if text.starts_with("Night ") { Ok(()) } else { Err("log-format") },
        "townsfolk" => {
            if text.lines().filter(|l| !l.trim().is_empty()).all(|l| l.contains(": ")) { Ok(()) } else { Err("townsfolk-format") }
        }
        "quest" => if text.starts_with("Quest: ") { Ok(()) } else { Err("quest-format") },
        "item" => if text.lines().count() >= 2 { Ok(()) } else { Err("item-format") },
        "facts" => {
            let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
            let n = lines.len();
            if n >= 3 && lines[n - 2].starts_with("Q: ") && lines[n - 1].starts_with("A: ") { Ok(()) } else { Err("facts-format") }
        }
        _ => Ok(()),
    }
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
            return Err(format!("{}: {}", head.lines().next().unwrap_or(""), &text[..text.len().min(300)]));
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
        let msg = resp.find("\"message\"").ok_or_else(|| format!("no message in {}", &resp[..resp.len().min(300)]))?;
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
        Ok(old) if old != man => return Err(format!("{} differs from this run's settings; use a new --out", man_path.display())),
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
                    Ok((raw, toks)) => match clean(&raw).and_then(|t| check_lines(sp.kind, sp.need, &t, sp.lines, sp.max_words).map(|_| t)) {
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
    let mut tones = std::collections::BTreeMap::new();
    for i in start..start + count {
        let s = spec(seed, i);
        *kinds.entry(s.kind).or_insert(0u64) += 1;
        *tones.entry(s.tone).or_insert(0u64) += 1;
        if count <= 50 {
            out.push_str(&format!("[{i} {} {} {}]\n{}\n\n", s.kind, s.tone, s.family, s.prompt));
        }
    }
    out.push_str(&format!("{kinds:?}\n{tones:?}"));
    Ok(out)
}

/// Join the kept documents of one or more runs into a plain-text file with
/// `<|endoftext|>` separators, the input `corpus --text` reads.
pub fn export(args: &[String]) -> Result<String, String> {
    let out = PathBuf::from(flag(args, "--out").ok_or("--out <file> is required")?);
    let runs: Vec<&String> = args.iter().skip_while(|a| *a != "--runs").skip(1).take_while(|a| !a.starts_with("--")).collect();
    if runs.is_empty() {
        return Err("--runs <dir>... is required".into());
    }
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
    let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut n = 0u64;
    for run in runs {
        let man = std::fs::read_to_string(Path::new(run).join("manifest.tsv")).map_err(|e| format!("{run}: {e}"))?;
        let seed = man.lines().find_map(|l| l.strip_prefix("seed\t")).ok_or("manifest has no seed")?;
        let grammar = man.lines().find_map(|l| l.strip_prefix("grammar\t")).ok_or("manifest has no grammar")?;
        let run_key = format!("{grammar}/{seed}");
        let kept = std::fs::File::open(Path::new(run).join("gen.tsv")).map_err(|e| format!("{run}: {e}"))?;
        for line in BufReader::new(kept).lines() {
            let line = line.map_err(|e| e.to_string())?;
            let cols: Vec<&str> = line.splitn(5, '\t').collect();
            let [_, _, family, _, text] = cols[..] else { return Err("short gen.tsv row".into()) };
            // The family key carries the run and the seed, so two runs never share one by accident.
            let key = format!("{run_key}/{family}");
            match want {
                None => write!(f, "<|family:{key}|>\n{}\n<|endoftext|>\n", unescape(text)),
                Some(keep) if keep(crate::corpus::family_bucket(&key)) => write!(f, "{}\n<|endoftext|>\n", unescape(text)),
                Some(_) => continue,
            }
            .map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(format!("{}: {n} documents", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            }
        }
    }

    #[test]
    fn tones_cover_every_age_and_pairs_share_one() {
        assert_eq!(TONES.iter().map(|t| t.weight).sum::<usize>(), 100);
        let mut seen = HashSet::new();
        for i in 0..4000u64 {
            let s = spec(7, i);
            seen.insert(s.tone);
            if s.kind == "facts" {
                assert_eq!(s.tone, spec(7, i ^ 1).tone);
            }
        }
        assert_eq!(seen.len(), TONES.len());
    }

    #[test]
    fn captions_must_state_their_count() {
        let cap = (0..400).map(|i| spec(7, i)).find(|s| s.kind == "caption").unwrap();
        assert!(!cap.need.is_empty() && cap.prompt.contains(cap.need));
        let ok = format!("A red kite sits by a blue door. There are {} shells on the sand.", cap.need);
        assert_eq!(check_lines("caption", cap.need, &ok, 0, 0), Ok(()));
        assert_eq!(check_lines("caption", cap.need, "A red kite sits by a blue door.", 0, 0), Err("missing-need"));
        assert!((0..400).map(|i| spec(7, i)).filter(|s| !matches!(s.kind, "caption" | "item")).all(|s| s.need.is_empty()));
        let item = (0..400).map(|i| spec(7, i)).find(|s| s.kind == "item").unwrap();
        assert_eq!(check_lines("item", item.need, &format!("{}\nA fine thing.", item.need.to_uppercase()), 0, 0), Ok(()));
    }

    #[test]
    fn line_kinds_enforce_count_and_width() {
        let ok = "Ada: The lamp is lit.\nTraveler: Thank you, Ada.";
        assert_eq!(check_lines("dialogue", "", ok, 2, 15), Ok(()));
        assert_eq!(check_lines("dialogue", "", ok, 3, 15), Err("line-count"));
        assert_eq!(check_lines("dialogue", "", ok, 2, 3), Err("line-too-long"));
        assert_eq!(check_lines("dialogue", "", "Ada: one two three four", 1, 4), Ok(()));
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
