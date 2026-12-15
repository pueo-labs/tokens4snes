//! Japanese authored text and original 8 by 8 BG3 lettering for Cape Orion.
use crate::{emu::RgbImage, scene_tiles};
use std::fmt::Write;

const SCRIPT: &[(&str, &str)] = &[
    ("MIDNIGHT SIGNAL", "マヨナカノ シンゴウ"),
    ("CAPE ORION IS CALLING", "オリオンミサキ カラ ヨビダシ"),
    ("MODEL OFF   ARCHIVE REEL", "モデル オフ  キロクテープ"),
    ("A  TAKE THE NIGHT WATCH", "A  ヨルノ トウバン ニ ツク"),
    ("SELECT  PAST NIGHTS", "SELECT  コレマデノ キロク"),
    ("CAPE ORION", "オリオンミサキ"),
    (
        "A DEAD RELAY IS ON THE AIR",
        "トマッタ ハズノ ムセンガ ナル",
    ),
    ("X  ANSWER THE DAY WATCH", "X  ヒルノ トウバンニ コタエル"),
    ("WE MOVED THE CHART DATE", "カイズノ ヒヅケヲ ナオシタ"),
    ("THAT VOICE WAS LAST WINTER", "アノ コエハ マエノ フユノ モノ"),
    ("CHANNEL MARKED AS OLD TAPE", "ムセンハ テープダト キロクシタ"),
    ("THE NIGHT BOAT CAN USE IT", "ヨルノ フネモ ツカエルヨ"),
    ("WE PLAYED THE VOICE FOR MIRA", "ミラニ アノ コエヲ キカセタ"),
    ("SHE KNEW WHO WAS ON WATCH", "ダレノ トウバンカ ワカッタヨ"),
    ("WE SLOWED YOUR TAPE BY HALF", "テープヲ ユックリ マワシタ"),
    ("A BREATH AFTER PULSE THREE", "ミッツメノ アトニ イキガ キコエル"),
    ("CHECK THE VOICE STAMP", "コエノ ニチジヲ シラベル"),
    ("COUNT THE SERVICE PULSES", "テンケンノ パルスヲ カゾエル"),
    (
        "PAD  TUNE  A  LOG  B  BACK",
        "ジュウジ  エラブ  A  キロク  B  モドル",
    ),
    ("WATCH LOG", "トウバン ニッシ"),
    ("FILE A CORRECTION", "テイセイヲ キロク"),
    ("KEEP THE RAW ENTRY", "ソノママ ノコス"),
    (
        "PAD  PICK  A  FILE  B  BACK",
        "ジュウジ  エラブ  A  ケッテイ  B  モドル",
    ),
    (
        "THE VOICE STAMP PREDATES YOU",
        "コエノ キロクハ キミノ チャクニンマエ",
    ),
    (
        "THREE PULSES ON AN OLD TAPE",
        "フルイ テープカラ パルスガ ミッツ",
    ),
    ("MODEL ON   Y  SWITCH TO TAPE", "エイゴAI オン  Y  テープヘ"),
    ("MODEL OFF  Y  SWITCH TO LIVE", "モデル オフ  Y  エイゴAIヘ"),
    ("X  HEAR THE ARCHIVE", "X  テープヲ キク"),
    ("TAPE  I KEPT THE LAMP LIT", "テープ  アカリハ ケサナカッタ"),
    (
        "TAPE  THREE BELLS THEN HOME",
        "テープ  カネガ ミッツ ナッタラ カエロウ",
    ),
    ("CORRECTION FILED", "テイセイヲ キロクシタ"),
    (
        "DAY WATCH CHANGES THE CHART",
        "ヒルノ トウバンガ カイズヲ ナオス",
    ),
    ("THE TAPE STAYS IN THE LOG", "テープハ ニッシニ ノコル"),
    ("A OR B  ANOTHER NIGHT", "A マタハ B  ツギノ ヨルヘ"),
    ("RAW ENTRY KEPT", "ソノママ キロクシタ"),
    (
        "THE DAY CREW CAN HEAR IT ALL",
        "ヒルノ トウバンニ ゼンブ キコエル",
    ),
    ("YOUR QUESTION STAYS OPEN", "ナゾハ マダ トケナイ"),
    ("PAST NIGHTS", "コレマデノ キロク"),
    ("A OR B  RETURN TO TITLE", "A マタハ B  タイトルヘ"),
    ("VOICE STAMP   CORRECTED", "コエノ ニチジ  テイセイ"),
    ("THREE PULSES  CORRECTED", "ミッツノ パルス  テイセイ"),
    ("VOICE STAMP   KEPT RAW", "コエノ ニチジ  ソノママ"),
    ("THREE PULSES  KEPT RAW", "ミッツノ パルス  ソノママ"),
    ("NO NIGHTS FILED", "キロクハ マダ ナイ"),
    ("X  TUNE TO THE BEAM", "X  ヒカリニ アワセテ キク"),
    ("X  HEAR THE RELAY", "X  エイゴAIヲ キク"),
    ("Y  LOW HIGH LOW HIGH  LAMP", "Y  シタ ウエ シタ ウエ         アカリ"),
    (
        "PAD  PICK  A  FILE  B  SKIP",
        "ジュウジ  エラブ  A  ケッテイ  B  トバス",
    ),
    ("RECEIVING  B SKIP", "ジュシンチュウ  B  トバス"),
    ("LIVE", "LIVE"),
    ("NO LINE RECEIVED", "ヘンジハ ナカッタ"),
    ("RELAY SKIPPED", "ジュシンヲ チュウシ"),
];

// Five-column strokes leave two pixels on the right for voiced marks.
// Row zero is normally blank. A marked syllable keeps its own tile.
const BASE: &[(char, [u8; 7])] = &[
    ('ア', [31, 1, 5, 6, 4, 8, 16]),
    ('イ', [1, 2, 4, 12, 20, 4, 4]),
    ('ウ', [4, 31, 17, 1, 2, 4, 8]),
    ('エ', [0, 31, 4, 4, 4, 4, 31]),
    ('オ', [2, 31, 6, 10, 18, 2, 6]),
    ('カ', [8, 31, 9, 9, 9, 17, 3]),
    ('キ', [4, 30, 4, 31, 2, 2, 2]),
    ('ク', [8, 15, 17, 1, 2, 4, 8]),
    ('ケ', [8, 8, 15, 18, 2, 4, 8]),
    ('コ', [0, 31, 1, 1, 1, 1, 31]),
    ('サ', [10, 31, 10, 10, 2, 4, 8]),
    ('シ', [16, 8, 17, 9, 2, 4, 24]),
    ('ス', [0, 30, 2, 4, 4, 10, 17]),
    ('セ', [8, 31, 9, 10, 8, 8, 7]),
    ('ソ', [16, 9, 9, 1, 2, 4, 8]),
    ('タ', [8, 15, 17, 13, 2, 4, 8]),
    ('チ', [2, 12, 4, 31, 4, 4, 8]),
    ('ツ', [21, 21, 1, 2, 2, 4, 8]),
    ('テ', [14, 0, 31, 4, 4, 8, 16]),
    ('ト', [8, 8, 12, 10, 9, 8, 8]),
    ('ナ', [4, 4, 31, 4, 4, 8, 16]),
    ('ニ', [0, 14, 0, 0, 0, 31, 0]),
    ('ヌ', [0, 31, 1, 10, 4, 10, 17]),
    ('ネ', [4, 30, 2, 4, 14, 21, 4]),
    ('ノ', [1, 1, 2, 2, 4, 8, 16]),
    ('ハ', [0, 10, 10, 9, 9, 17, 17]),
    ('ヒ', [8, 9, 14, 8, 8, 8, 7]),
    ('フ', [0, 31, 1, 1, 2, 4, 24]),
    ('ヘ', [0, 0, 8, 20, 2, 1, 0]),
    ('ホ', [4, 31, 4, 14, 14, 21, 4]),
    ('マ', [0, 31, 1, 2, 12, 4, 2]),
    ('ミ', [28, 2, 0, 12, 2, 24, 6]),
    ('ム', [4, 4, 8, 8, 17, 31, 1]),
    ('メ', [2, 2, 10, 4, 6, 9, 16]),
    ('モ', [14, 8, 31, 8, 8, 8, 7]),
    ('ヤ', [8, 9, 31, 9, 6, 4, 4]),
    ('ユ', [0, 14, 2, 2, 2, 2, 31]),
    ('ヨ', [0, 31, 1, 15, 1, 1, 31]),
    ('ラ', [14, 0, 31, 1, 2, 4, 8]),
    ('リ', [9, 9, 9, 1, 2, 4, 8]),
    ('ル', [2, 10, 10, 10, 11, 11, 18]),
    ('レ', [8, 8, 8, 9, 10, 12, 8]),
    ('ロ', [0, 31, 17, 17, 17, 17, 31]),
    ('ワ', [31, 17, 17, 1, 2, 4, 8]),
    ('ヲ', [31, 1, 15, 1, 2, 4, 8]),
    ('ン', [16, 8, 1, 1, 2, 4, 24]),
    ('ー', [0, 0, 0, 31, 0, 0, 0]),
    ('ッ', [0, 0, 0, 11, 11, 2, 4]),
    ('ャ', [0, 0, 4, 15, 5, 2, 2]),
    ('ュ', [0, 0, 0, 6, 2, 2, 15]),
];
const MARKED: &[(char, char)] = &[
    ('ガ', 'カ'),
    ('ギ', 'キ'),
    ('グ', 'ク'),
    ('ゲ', 'ケ'),
    ('ゴ', 'コ'),
    ('ザ', 'サ'),
    ('ジ', 'シ'),
    ('ズ', 'ス'),
    ('ゼ', 'セ'),
    ('ゾ', 'ソ'),
    ('ダ', 'タ'),
    ('ヂ', 'チ'),
    ('ヅ', 'ツ'),
    ('デ', 'テ'),
    ('ド', 'ト'),
    ('バ', 'ハ'),
    ('ビ', 'ヒ'),
    ('ブ', 'フ'),
    ('ベ', 'ヘ'),
    ('ボ', 'ホ'),
    ('パ', 'ハ'),
    ('ピ', 'ヒ'),
    ('プ', 'フ'),
    ('ペ', 'ヘ'),
    ('ポ', 'ホ'),
];
const FIRST: usize = 30;
pub(crate) const FONT_BYTES: usize = 16 * (FIRST + BASE.len() + MARKED.len());

fn tile(ch: char) -> Result<usize, String> {
    match ch {
        ' ' => Ok(0),
        'A'..='Z' => Ok(ch as usize - 'A' as usize + 1),
        _ => BASE
            .iter()
            .position(|x| x.0 == ch)
            .or_else(|| {
                MARKED
                    .iter()
                    .position(|x| x.0 == ch)
                    .map(|i| BASE.len() + i)
            })
            .map(|i| FIRST + i)
            .ok_or_else(|| format!("missing night glyph {ch}")),
    }
}

fn bitmap(id: usize) -> [u8; 16] {
    if id < FIRST {
        return scene_tiles::lettering()[id];
    }
    let mut out = [0; 16];
    let (rows, marks) = if id < FIRST + BASE.len() {
        (&BASE[id - FIRST].1, [0, 0, 0])
    } else {
        let (ch, base) = MARKED[id - FIRST - BASE.len()];
        let rows = &BASE.iter().find(|x| x.0 == base).unwrap().1;
        let marks = if "パピプペポ".contains(ch) {
            [2, 5, 2]
        } else {
            [5, 2, 0]
        };
        (rows, marks)
    };
    for (y, &row) in rows.iter().enumerate() {
        out[2 * (y + 1)] = row << 3;
    }
    for (y, mark) in marks.into_iter().enumerate() {
        out[2 * y] |= mark;
    }
    out
}

pub(crate) fn bitmap_for(ch: char) -> Result<[u8; 16], String> {
    tile(ch).map(bitmap)
}

pub(crate) fn install(font: &mut [u8]) {
    for id in FIRST..FONT_BYTES / 16 {
        font[id * 16..id * 16 + 16].copy_from_slice(&bitmap(id));
    }
}

pub(crate) fn assembler() -> Result<String, String> {
    let mut text = format!("NIGHT_FONT_BYTES = {FONT_BYTES}\n.macro caption message\n");
    for (i, (english, japanese)) in SCRIPT.iter().enumerate() {
        let directive = if i == 0 { ".if" } else { ".elseif" };
        writeln!(text, "{directive} .xmatch({{message}}, {{\"{english}\"}})").unwrap();
        let bytes = japanese
            .chars()
            .map(|c| tile(c).map(|t| (64 + t).to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        writeln!(text, "    .byte {},0", bytes.join(",")).unwrap();
    }
    text.push_str(".else\n.error \"missing Japanese caption\"\n.endif\n.endmacro\n");
    Ok(text)
}

pub(crate) fn verify(frame: &RgbImage, row: usize, english: &str) -> Result<(), String> {
    if english.is_empty() || english.starts_with("LIVE ") {
        return scene_tiles::verify_caption(frame, row, english);
    }
    let ja = SCRIPT
        .iter()
        .find(|x| x.0 == english)
        .ok_or_else(|| format!("missing Japanese replay caption {english}"))?
        .1;
    if (frame.width, frame.height) != (256, 224) {
        return Err("expected 256 by 224 Japanese frame".into());
    }
    let glyphs = ja
        .chars()
        .map(|c| tile(c).map(bitmap))
        .collect::<Result<Vec<_>, _>>()?;
    for y in 0..8 {
        for x in 0usize..256 {
            let bits = (x / 8)
                .checked_sub(2)
                .and_then(|i| glyphs.get(i))
                .map_or(0, |g| g[2 * y]);
            if (bits & (0x80 >> (x % 8)) != 0) != (frame.rgb[(row * 8 + y) * 256 + x][0] > 160) {
                return Err(format!("Japanese caption {ja} differs at {x},{y}"));
            }
        }
    }
    Ok(())
}
