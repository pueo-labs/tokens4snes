//! Original lyric line families for A Good Measure. Every line was written
//! for this project. A slash marks a syllable break inside a word, and every
//! space is also a syllable break, so the karaoke highlight can follow the
//! melody one sung syllable at a time.
//!
//! Each topic has 23 lines in a fixed order:
//! - 0..=3 free verse lines, 4..=6 verse rhyme set A, 7..=9 verse rhyme set B;
//! - 10..=11 free chorus lines, 12..=13 chorus rhyme set C, 14..=15 set D;
//! - 16..=17 bridge rhyme set E, 18..=19 bridge rhyme set F;
//! - 20..=22 the chorus hook line for each of the three titles.

pub(crate) struct Topic {
    /// The single word on the idea card.
    pub word: &'static str,
    /// The notebook's topic line.
    pub name: &'static str,
    /// Two feels the songwriter may choose between: 0 steel, 1 clean, 2 driven.
    pub feels: [u8; 2],
    pub titles: [&'static str; 3],
    pub lines: [&'static str; 23],
}

pub(crate) const TOPICS: [Topic; 6] = [
    Topic {
        word: "RAIN",
        name: "RAIN ON THE PORCH ROOF",
        feels: [0, 1],
        titles: ["TIN ROOF SERENADE", "PUDDLE LIGHT", "COUNTING THE DROPS"],
        lines: [
            "THE GUT/TERS TALK ALL NIGHT",
            "MY COF/FEE COOL/ING SLOW",
            "STREET/LIGHTS BLUR TO GOLD",
            "A RA/DI/O PLAYS LOW",
            "IT KEEPS ON COM/ING DOWN",
            "THE QUI/ET SIDE OF TOWN",
            "THE MA/PLE LEAVES GONE BROWN",
            "I THINK I MIGHT JUST STAY",
            "THE SKY A SOFT/ER GRAY",
            "LET THE WORK/DAY WASH A/WAY",
            "THE WHOLE HOUSE HUMS A/LONG",
            "EV/ERY DROP A LIT/TLE SONG",
            "STAY WHILE YOU ARE HERE",
            "THE ON/LY SOUND I HEAR",
            "LET IT RAIN LET IT RAIN",
            "TAP/PING ON THE WIN/DOW/PANE",
            "AF/TER THE STORM IS GONE",
            "I WILL KEEP THE LAMP ON",
            "BARE FEET ON THE STREET",
            "THE AIR SO CLEAN AND SWEET",
            "OH A TIN ROOF SE/RE/NADE",
            "DAN/CING IN THE PUD/DLE LIGHT",
            "COUNT/ING THE DROPS FOR YOU",
        ],
    },
    Topic {
        word: "ROAD",
        name: "A LONG DRIVE AT DUSK",
        feels: [2, 1],
        titles: [
            "MILE MARKER NINE",
            "HEADLIGHTS ON THE CORN",
            "GRAVEL AND GOLD",
        ],
        lines: [
            "THE DASH/BOARD GLOW/ING GREEN",
            "A COUN/TY ROAD NO NAME",
            "THE WIND/SHIELD FULL OF BUGS",
            "MY HAND OUT IN THE WIND",
            "THE RA/DI/O ON MY SIDE",
            "NO/WHERE LEFT FOR ME TO HIDE",
            "THE FIELDS ARE O/PEN WIDE",
            "THE SI/LOS IN A ROW",
            "WITH NO/WHERE ELSE TO GO",
            "THE EN/GINE HUM/MING LOW",
            "ROLL THE WIN/DOWS DOWN",
            "THE WHOLE WORLD SLID/ING BY",
            "NO MAT/TER WHERE YOU ARE",
            "FOL/LOW THE EVE/NING STAR",
            "JUST THE O/PEN ROAD AND ME",
            "AS FAR AS I CAN SEE",
            "I NEV/ER DID LOOK BACK",
            "THE MOON A/BOVE THE TRACK",
            "THE YEL/LOW CEN/TER LINE",
            "WE WILL BE DO/ING FINE",
            "MILE MAR/KER NINE TO/NIGHT",
            "HEAD/LIGHTS ON THE CORN",
            "ALL MY GRAV/EL AND GOLD",
        ],
    },
    Topic {
        word: "HOME",
        name: "THE PORCH AT HOME",
        feels: [0, 0],
        titles: ["PORCH LIGHT ON", "SCREEN DOOR SONG", "SWING SET EVENING"],
        lines: [
            "THE KET/TLE START/ING UP",
            "THE DOG A/SLEEP BY THE DOOR",
            "THE CRICK/ETS IN THE GRASS",
            "MY BOOTS BE/SIDE THE STEP",
            "THE SUP/PER RUN/NING LATE",
            "THE SQUEAK/ING OF THE GATE",
            "I DO NOT MIND THE WAIT",
            "THE PIC/TURES ON THE WALL",
            "MY MOTH/ER DOWN THE HALL",
            "THE LEAVES BE/GIN TO FALL",
            "THE NIGHT IS SOFT AND LONG",
            "WE KNOW WHERE WE BE/LONG",
            "WHER/EV/ER YOU MIGHT ROAM",
            "THIS OLD HOUSE IS STILL HOME",
            "A LIT/TLE YEL/LOW LIGHT",
            "TO GUIDE YOU HOME TO/NIGHT",
            "THE KIDS ARE GROWN I KNOW",
            "BUT SOME THINGS NEV/ER GO",
            "AN EMP/TY ROCK/ING CHAIR",
            "I SWEAR I SEE YOU THERE",
            "I LEFT THE PORCH LIGHT ON",
            "HUM ME THAT SCREEN DOOR SONG",
            "ON A SWING SET EVE/NING",
        ],
    },
    Topic {
        word: "RIVER",
        name: "AN AFTERNOON BY THE RIVER",
        feels: [1, 0],
        titles: ["SLOW WATER", "SKIPPING STONES", "THE FAR BANK"],
        lines: [
            "THE WIL/LOWS LEAN/ING IN",
            "A HER/ON ON ONE LEG",
            "THE CUR/RENT CAR/RIES LEAVES",
            "MY LINE OUT IN THE DEEP",
            "I SAT ON A WARM STONE",
            "I WAS NEV/ER QUITE A/LONE",
            "THE BEST DAYS I HAVE KNOWN",
            "THE GLIT/TER OF THE SUN",
            "THE DAY WAS NEAR/LY DONE",
            "THE WA/TER LIKES TO RUN",
            "AND THE RIV/ER KNOWS THE WAY",
            "CAR/RY ME DOWN/STREAM",
            "THE WA/TER RUN/NING COLD",
            "A STO/RY NEV/ER TOLD",
            "WE DRIFT/ED SIDE BY SIDE",
            "THE RIV/ER RUN/NING WIDE",
            "THE RIV/ER KEEPS THE YEARS",
            "IT WASH/ES OUT THE TEARS",
            "I TAKE YOU BY THE HAND",
            "WE WADE BACK UP TO LAND",
            "LET IT RUN LIKE SLOW WA/TER",
            "SKIP/PING STONES ALL DAY",
            "MEET ME ON THE FAR BANK",
        ],
    },
    Topic {
        word: "STARS",
        name: "STARS OVER THE BACKYARD",
        feels: [1, 2],
        titles: ["BIG DIPPER BLUES", "SATELLITE SLOW", "COUNTING LIGHT YEARS"],
        lines: [
            "THE BACK/YARD GO/ING BLUE",
            "A BLAN/KET ON THE LAWN",
            "THE PORCH LIGHT SWITCHED OFF",
            "THE NEIGH/BORS DOGS ALL STILL",
            "THE FIRE/FLIES TAKE FLIGHT",
            "A COLD AND CLEAR/ER NIGHT",
            "THE OLD SCOPE AIMED RIGHT",
            "YOU POINT/ED AT A STAR",
            "I WON/DER WHERE YOU ARE",
            "IT IS NOT REAL/LY FAR",
            "LOOK UP LOOK UP TO/NIGHT",
            "THE WHOLE SKY SPIL/LING O/VER",
            "YOUR LIT/TLE HAND IN MINE",
            "WE WATCH THE OLD STARS SHINE",
            "A BIL/LION MILES OF BLUE",
            "AND EV/ERY ONE FOR YOU",
            "THE LIGHT WE SEE TO/DAY",
            "LEFT HOME SO FAR A/WAY",
            "IT TRAV/ELED ALL A/LONE",
            "TO FIND A PLACE ITS OWN",
            "SING THOSE BIG DIP/PER BLUES",
            "WAVE AT THE SAT/EL/LITE SLOW",
            "COUNT/ING LIGHT YEARS TO YOU",
        ],
    },
    Topic {
        word: "KITCHEN",
        name: "SUNDAY IN THE KITCHEN",
        feels: [0, 1],
        titles: ["COFFEE ON THE STOVE", "SUNDAY RADIO", "ALL OF US HERE"],
        lines: [
            "WIN/DOWS FOGGED WITH STEAM",
            "THE ON/IONS ON THE BOARD",
            "MY SIS/TER WITH THE PLATES",
            "A DISH TOW/EL ON MY ARM",
            "THE OV/EN TIM/ER RINGS",
            "MY FATH/ER HUMS AND SINGS",
            "THE SMELL OF SIM/PLE THINGS",
            "THE BUT/TER AND THE BREAD",
            "THE SAME OLD GRACE IS SAID",
            "A KISS UP/ON YOUR HEAD",
            "PASS THE SALT AND THE PIE",
            "EV/ERY/ONE TALK/ING AT ONCE",
            "SUCH A FA/MIL/IAR PLACE",
            "A SMILE ON EV/ERY FACE",
            "LET THE DISH/ES WAIT A DAY",
            "NO/BOD/Y GOES A/WAY",
            "THE TA/BLE HAS ITS YEARS",
            "A LIT/TLE LAUGH SOME TEARS",
            "THE EMP/TY CHAIR SITS STILL",
            "AND AL/WAYS AL/WAYS WILL",
            "STILL COF/FEE ON THE STOVE",
            "TURN UP THE SUN/DAY RA/DI/O",
            "ALL OF US HERE A/GAIN",
        ],
    },
];

/// Rhyme class of a local line id: 0 for free lines, otherwise the set.
pub(super) const fn rhyme_class(local: usize) -> u8 {
    match local {
        4..=6 => 1,
        7..=9 => 2,
        12..=13 => 3,
        14..=15 => 4,
        16..=17 => 5,
        18..=19 => 6,
        _ => 0,
    }
}

/// Display text and the character index that ends each syllable.
pub(crate) fn syllables(line: &str) -> (String, Vec<u8>) {
    let mut text = String::new();
    let mut ends = Vec::new();
    for ch in line.chars() {
        match ch {
            '/' => ends.push(text.len() as u8),
            ' ' => {
                ends.push(text.len() as u8);
                text.push(' ');
            }
            c => text.push(c),
        }
    }
    ends.push(text.len() as u8);
    (text, ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn tail(word: &str) -> &str {
        // The rhyme sets were written so their stressed final vowels and
        // codas agree. Compare the last word's ending after its last vowel
        // group, ignoring a silent trailing E.
        let w = word.trim_end_matches('E');
        let bytes = w.as_bytes();
        let mut i = bytes.len();
        while i > 0 && !b"AEIOUY".contains(&bytes[i - 1]) {
            i -= 1;
        }
        while i > 0 && b"AEIOUY".contains(&bytes[i - 1]) {
            i -= 1;
        }
        &w[i..]
    }

    #[test]
    fn every_line_fits_the_panel_and_a_rhythm() {
        let mut seen = BTreeSet::new();
        for topic in &TOPICS {
            assert!(topic.name.len() <= 28 && topic.word.len() <= 8);
            for title in topic.titles {
                assert!(title.len() <= 26);
            }
            for (i, line) in topic.lines.iter().enumerate() {
                let (text, ends) = syllables(line);
                assert!(text.len() <= 28, "{line} is too wide");
                assert!(
                    (5..=11).contains(&ends.len()),
                    "{line} has {} syllables",
                    ends.len()
                );
                assert!(
                    text.bytes().all(|b| b.is_ascii_uppercase() || b == b' '),
                    "{line}"
                );
                assert!(seen.insert(text.clone()), "repeated line {line}");
                if i >= 20 {
                    let title = topic.titles[i - 20];
                    let first = title.split(' ').find(|w| w.len() > 3).unwrap();
                    assert!(text.contains(first), "{line} lacks its title word {first}");
                }
            }
        }
    }

    #[test]
    fn rhyme_sets_share_their_endings() {
        // Slant rhymes are allowed only where the written sets were checked
        // by ear. The test keeps accidental edits from breaking a set.
        let slant = [
            ("DOWN", "TOWN"),
            ("DOWN", "BROWN"),
            ("GONE", "ON"),
            ("STONE", "ALONE"),
            ("ALONE", "KNOWN"),
            ("STONE", "KNOWN"),
            ("ROAM", "HOME"),
            ("ALONE", "OWN"),
            ("BLUE", "YOU"),
            ("SIDE", "HIDE"),
            ("SIDE", "WIDE"),
            ("HIDE", "WIDE"),
            ("TIDE", "WIDE"),
            ("ARE", "STAR"),
            ("ARE", "FAR"),
            ("STAR", "FAR"),
            ("ME", "SEE"),
            ("HERE", "HEAR"),
            ("DAY", "AWAY"),
            ("STAY", "GRAY"),
            ("STAY", "AWAY"),
            ("GRAY", "AWAY"),
            ("YEARS", "TEARS"),
            ("RAIN", "WINDOWPANE"),
            ("BACK", "TRACK"),
            ("LINE", "FINE"),
            ("MINE", "SHINE"),
            ("TODAY", "AWAY"),
            ("FACE", "PLACE"),
            ("BREAD", "SAID"),
            ("BREAD", "HEAD"),
            ("SAID", "HEAD"),
            ("STILL", "WILL"),
            ("KNOW", "GO"),
            ("LIGHT", "TONIGHT"),
            ("CHAIR", "THERE"),
            ("FALL", "WALL"),
            ("WALL", "HALL"),
            ("FALL", "HALL"),
            ("LATE", "GATE"),
            ("LATE", "WAIT"),
            ("GATE", "WAIT"),
            ("SUN", "DONE"),
            ("SUN", "RUN"),
            ("DONE", "RUN"),
            ("COLD", "TOLD"),
            ("HAND", "LAND"),
            ("FLIGHT", "NIGHT"),
            ("FLIGHT", "RIGHT"),
            ("NIGHT", "RIGHT"),
            ("ROW", "GO"),
            ("ROW", "LOW"),
            ("GO", "LOW"),
            ("RINGS", "SINGS"),
            ("RINGS", "THINGS"),
            ("SINGS", "THINGS"),
            ("STREET", "SWEET"),
        ];
        for topic in &TOPICS {
            for set in [4..7, 7..10, 12..14, 14..16, 16..18, 18..20] {
                let words: Vec<&str> = set
                    .map(|i| syllables(topic.lines[i]).0)
                    .map(|t| t.rsplit(' ').next().unwrap().to_string())
                    .map(|w| Box::leak(w.into_boxed_str()) as &str)
                    .collect();
                for a in &words {
                    for b in &words {
                        if a == b {
                            continue;
                        }
                        let ok = tail(a) == tail(b)
                            || slant.contains(&(*a, *b))
                            || slant.contains(&(*b, *a));
                        assert!(ok, "{} and {} in {}", a, b, topic.word);
                    }
                }
            }
        }
    }
}
