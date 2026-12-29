//! Wave 17B (#140, #141, #138):
//! - Wire Format v2 codec (`#140`, aligned with `#136`'s 63 reserved IDs): speaker, tool,
//!   typed slot (`N1..N4`, `W1..W4`, `R1..R2`, `C1`, `F1..F3`), result status, reply mode,
//!   and `END`/`END_UNSURE` with reversible delexicalization, malformed/overflow rejection,
//!   and X3 token-count compression vs raw ASCII.
//! - Closed Tool Catalog P0 (`#141`): explicit effect classes (`Pure`, `Read`, `Session`,
//!   `ConfirmPersist`), exact Rust references for decimal arithmetic (`add`, `sub`, `mul`,
//!   `div`), unit conversion (`m -> cm`), unbiased LFSR dice (`#188`), date arithmetic,
//!   session timers, notes (`save`/`get`), lists (`add`), card `define`/`lookup`, `spell`,
//!   and Action Desk station actions (`SEE`, `SAY`, `HOLD`, `PLAY`, `WANT`), plus fail-closed
//!   validation and idempotent commit sequencing.
//! - Execution-First Verified Trace Generator (`#138`): samples typed calls from project-owned
//!   generators, executes Rust references FIRST, verifies wire round-trip and slot recovery,
//!   splits template-disjoint train/dev sets with negative families, and checks zero overlap
//!   with sealed manifests (`test/sealed-manifest.tsv`).
//!
//! 100% original Apache-2.0 Rust code.

use crate::sfc;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(crate) mod wave24;

// ----------------------------------------------------------------- Wire Format v2 (#140, #136)

/// Reserved wire token IDs in `0..63` (`#136` / `#140`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WireTok {
    Usr = 0,
    Sys = 1,
    Ast = 2,
    Call = 3,
    ResOk = 4,
    ResErr = 5,
    Reply = 6,
    End = 7,
    EndUnsure = 8,
    // Closed P0 + Station tool IDs (10..29)
    CalcAdd = 10,
    CalcSub = 11,
    CalcMul = 12,
    CalcDiv = 13,
    ConvMCm = 14,
    Dice = 15,
    DateAdd = 16,
    TimerSet = 17,
    NoteSave = 18,
    NoteGet = 19,
    ListAdd = 20,
    Define = 21,
    Lookup = 22,
    Spell = 23,
    StationSee = 24,
    StationSay = 25,
    StationHold = 26,
    StationPlay = 27,
    StationWant = 28,
    // Typed slot placeholders (32..45)
    N1 = 32,
    N2 = 33,
    N3 = 34,
    N4 = 35,
    W1 = 36,
    W2 = 37,
    W3 = 38,
    W4 = 39,
    R1 = 40,
    R2 = 41,
    C1 = 42,
    F1 = 43,
    F2 = 44,
    F3 = 45,
}

impl WireTok {
    pub(crate) fn from_u8(v: u8) -> Result<Self, String> {
        match v {
            0 => Ok(Self::Usr),
            1 => Ok(Self::Sys),
            2 => Ok(Self::Ast),
            3 => Ok(Self::Call),
            4 => Ok(Self::ResOk),
            5 => Ok(Self::ResErr),
            6 => Ok(Self::Reply),
            7 => Ok(Self::End),
            8 => Ok(Self::EndUnsure),
            10 => Ok(Self::CalcAdd),
            11 => Ok(Self::CalcSub),
            12 => Ok(Self::CalcMul),
            13 => Ok(Self::CalcDiv),
            14 => Ok(Self::ConvMCm),
            15 => Ok(Self::Dice),
            16 => Ok(Self::DateAdd),
            17 => Ok(Self::TimerSet),
            18 => Ok(Self::NoteSave),
            19 => Ok(Self::NoteGet),
            20 => Ok(Self::ListAdd),
            21 => Ok(Self::Define),
            22 => Ok(Self::Lookup),
            23 => Ok(Self::Spell),
            24 => Ok(Self::StationSee),
            25 => Ok(Self::StationSay),
            26 => Ok(Self::StationHold),
            27 => Ok(Self::StationPlay),
            28 => Ok(Self::StationWant),
            32 => Ok(Self::N1),
            33 => Ok(Self::N2),
            34 => Ok(Self::N3),
            35 => Ok(Self::N4),
            36 => Ok(Self::W1),
            37 => Ok(Self::W2),
            38 => Ok(Self::W3),
            39 => Ok(Self::W4),
            40 => Ok(Self::R1),
            41 => Ok(Self::R2),
            42 => Ok(Self::C1),
            43 => Ok(Self::F1),
            44 => Ok(Self::F2),
            45 => Ok(Self::F3),
            other => Err(format!("unknown wire token id {other}")),
        }
    }

    pub(crate) fn is_tool(self) -> bool {
        (10..=28).contains(&(self as u8))
    }

    pub(crate) fn is_slot(self) -> bool {
        (32..=45).contains(&(self as u8))
    }

    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Usr => "<USR>",
            Self::Sys => "<SYS>",
            Self::Ast => "<AST>",
            Self::Call => "<CALL>",
            Self::ResOk => "<OK>",
            Self::ResErr => "<ERR>",
            Self::Reply => "<REPLY>",
            Self::End => "<END>",
            Self::EndUnsure => "<END_UNSURE>",
            Self::CalcAdd => "CALC_ADD",
            Self::CalcSub => "CALC_SUB",
            Self::CalcMul => "CALC_MUL",
            Self::CalcDiv => "CALC_DIV",
            Self::ConvMCm => "CONV_M_CM",
            Self::Dice => "DICE",
            Self::DateAdd => "DATE_ADD",
            Self::TimerSet => "TIMER_SET",
            Self::NoteSave => "NOTE_SAVE",
            Self::NoteGet => "NOTE_GET",
            Self::ListAdd => "LIST_ADD",
            Self::Define => "DEFINE",
            Self::Lookup => "LOOKUP",
            Self::Spell => "SPELL",
            Self::StationSee => "SEE",
            Self::StationSay => "SAY",
            Self::StationHold => "HOLD",
            Self::StationPlay => "PLAY",
            Self::StationWant => "WANT",
            Self::N1 => "N1",
            Self::N2 => "N2",
            Self::N3 => "N3",
            Self::N4 => "N4",
            Self::W1 => "W1",
            Self::W2 => "W2",
            Self::W3 => "W3",
            Self::W4 => "W4",
            Self::R1 => "R1",
            Self::R2 => "R2",
            Self::C1 => "C1",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
        }
    }
}

/// Slot table owned by native runtime (`#140`).
/// Numbers (`N1..N4`), words (`W1..W4`), results (`R1..R2`), card title (`C1`), fields (`F1..F3`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SlotTable {
    pub nums: Vec<u16>,
    widths: [usize; 4],
    pub words: Vec<String>,
    pub results: Vec<String>,
    pub card: Option<String>,
    pub fields: Vec<String>,
}

impl SlotTable {
    pub(crate) fn push_num(&mut self, n: u16) -> Result<WireTok, String> {
        let tok = match self.nums.len() {
            0 => WireTok::N1,
            1 => WireTok::N2,
            2 => WireTok::N3,
            3 => WireTok::N4,
            _ => return Err("numeric slot overflow (> 4 numbers)".into()),
        };
        self.nums.push(n);
        Ok(tok)
    }

    pub(crate) fn push_word(&mut self, w: String) -> Result<WireTok, String> {
        let tok = match self.words.len() {
            0 => WireTok::W1,
            1 => WireTok::W2,
            2 => WireTok::W3,
            3 => WireTok::W4,
            _ => return Err("word slot overflow (> 4 words)".into()),
        };
        self.words.push(w);
        Ok(tok)
    }

    pub(crate) fn push_result(&mut self, r: String) -> Result<WireTok, String> {
        let tok = match self.results.len() {
            0 => WireTok::R1,
            1 => WireTok::R2,
            _ => return Err("result slot overflow (> 2 results)".into()),
        };
        self.results.push(r);
        Ok(tok)
    }

    pub(crate) fn resolve(&self, tok: WireTok) -> Result<String, String> {
        match tok {
            WireTok::N1 | WireTok::N2 | WireTok::N3 | WireTok::N4 => {
                let i = tok as usize - WireTok::N1 as usize;
                self.nums.get(i).map(|n| format!("{n:0width$}", width = self.widths[i]))
            }
            WireTok::W1 => self.words.first().cloned(),
            WireTok::W2 => self.words.get(1).cloned(),
            WireTok::W3 => self.words.get(2).cloned(),
            WireTok::W4 => self.words.get(3).cloned(),
            WireTok::R1 => self.results.first().cloned(),
            WireTok::R2 => self.results.get(1).cloned(),
            WireTok::C1 => self.card.clone(),
            WireTok::F1 => self.fields.first().cloned(),
            WireTok::F2 => self.fields.get(1).cloned(),
            WireTok::F3 => self.fields.get(2).cloned(),
            _ => return Err(format!("{tok:?} is not a slot token")),
        }
        .ok_or_else(|| format!("unbound slot {tok:?}"))
    }
}

/// Wire v2 tool frames contain reserved token IDs only. Text lives in the slot table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WirePacket {
    pub bytes: Vec<u8>,
}

/// Delexicalize a canonical user prompt into `(SlotTable, delexicalized_text)` (#140).
/// Keeps small idiomatic words lexical, extracts unsigned decimal integers (`<= 65535`) into
/// `N1..N4` and single-quoted payloads (`'...'`) into `W1..W4`, rejecting slot overflow and
/// non-ASCII control characters fail-closed.
pub(crate) fn delexicalize_user_text(text: &str) -> Result<(SlotTable, String), String> {
    if !text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err("non-canonical ASCII in wire input".into());
    }
    let mut slots = SlotTable::default();
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch == '\'' {
            chars.next();
            let mut quoted = String::new();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '\'' {
                    closed = true;
                    break;
                }
                quoted.push(c);
            }
            if !closed || quoted.is_empty() {
                return Err("malformed single-quoted word slot".into());
            }
            let tok = slots.push_word(quoted)?;
            out.push(format!("{{{}}}", tok.tag()));
        } else if ch.is_ascii_digit() {
            let mut num_s = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    num_s.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            let n: u16 = num_s
                .parse()
                .map_err(|_| format!("integer {num_s} out of u16 range"))?;
            let tok = slots.push_num(n)?;
            slots.widths[slots.nums.len() - 1] = num_s.len();
            out.push(format!("{{{}}}", tok.tag()));
        } else {
            let mut seg = String::new();
            while let Some(&c) = chars.peek() {
                if c == '\'' || c.is_ascii_digit() {
                    break;
                }
                if matches!(c, '{' | '}') {
                    seg.push(c);
                }
                seg.push(c);
                chars.next();
            }
            out.push(seg);
        }
    }
    Ok((slots, out.concat()))
}

/// Render a delexicalized template string back to exact surface text using `SlotTable` (#140).
pub(crate) fn render_delexicalized(template: &str, slots: &SlotTable) -> Result<String, String> {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        out.push_str(&rest[..open]);
        let brace = rest.as_bytes()[open];
        if rest.as_bytes().get(open + 1) == Some(&brace) {
            out.push(brace as char);
            rest = &rest[open + 2..];
            continue;
        }
        if brace == b'}' {
            return Err("unmatched closing brace in template".into());
        }
        let after = &rest[open + 1..];
        let close = after.find('}').ok_or("unclosed slot brace in template")?;
        let name = &after[..close];
        let tok = match name {
            "N1" => WireTok::N1,
            "N2" => WireTok::N2,
            "N3" => WireTok::N3,
            "N4" => WireTok::N4,
            "W1" => WireTok::W1,
            "W2" => WireTok::W2,
            "W3" => WireTok::W3,
            "W4" => WireTok::W4,
            "R1" => WireTok::R1,
            "R2" => WireTok::R2,
            "C1" => WireTok::C1,
            "F1" => WireTok::F1,
            "F2" => WireTok::F2,
            "F3" => WireTok::F3,
            other => return Err(format!("unknown slot tag {other:?}")),
        };
        let val = slots.resolve(tok)?;
        if matches!(tok, WireTok::W1 | WireTok::W2 | WireTok::W3 | WireTok::W4) {
            out.push('\'');
            out.push_str(&val);
            out.push('\'');
        } else {
            out.push_str(&val);
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

// Both directions accept exactly the same signatures. A result cannot masquerade
// as an operand, and the reply may only repeat a result the call actually produced.
fn validate_slots(tool: WireTok, args: &[WireTok], ok: bool, result: Option<WireTok>) -> Result<(), String> {
    use WireTok::*;
    let numeric = |s: &WireTok| matches!(s, N1 | N2 | N3 | N4);
    let word = |s: &WireTok| matches!(s, W1 | W2 | W3 | W4);
    let valid = match tool {
        CalcAdd | CalcSub | CalcMul | CalcDiv | Dice => args.len() == 2 && args.iter().all(numeric),
        ConvMCm | TimerSet => args.len() == 1 && args.iter().all(numeric),
        DateAdd => args.len() == 4 && args.iter().all(numeric),
        NoteSave => args.len() == 2 && args.iter().all(word),
        NoteGet | ListAdd | Define | Lookup | Spell => args.len() == 1 && args.iter().all(word),
        StationSee | StationSay | StationHold | StationPlay | StationWant => args.is_empty(),
        _ => false,
    };
    if !valid || !matches!((ok, result), (true, Some(R1 | R2)) | (false, None)) {
        return Err(format!("invalid wire slots for {tool:?}"));
    }
    Ok(())
}

/// Encode a typed tool turn into Wire v2 bytes.
pub(crate) fn encode_tool_turn(
    tool: WireTok,
    arg_slots: &[WireTok],
    ok: bool,
    res_slot: Option<WireTok>,
    unsure: bool,
) -> Result<WirePacket, String> {
    validate_slots(tool, arg_slots, ok, res_slot)?;
    let mut bytes = Vec::with_capacity(12);
    bytes.push(WireTok::Ast as u8);
    bytes.push(WireTok::Call as u8);
    bytes.push(tool as u8);
    for &s in arg_slots {
        bytes.push(s as u8);
    }
    bytes.push(if ok {
        WireTok::ResOk as u8
    } else {
        WireTok::ResErr as u8
    });
    if let Some(rs) = res_slot {
        bytes.push(rs as u8);
    }
    bytes.push(WireTok::Reply as u8);
    if let Some(rs) = res_slot {
        bytes.push(rs as u8);
    }
    bytes.push(if unsure {
        WireTok::EndUnsure as u8
    } else {
        WireTok::End as u8
    });
    if bytes.len() > 24 {
        return Err("wire tool turn exceeded 24-token budget (#139)".into());
    }
    Ok(WirePacket { bytes })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DecodedWireTurn {
    pub tool: WireTok,
    pub args: Vec<WireTok>,
    pub ok: bool,
    pub res_slot: Option<WireTok>,
    pub unsure: bool,
}

/// Decode and strictly validate a Wire v2 tool packet (#140).
pub(crate) fn decode_tool_turn(pkt: &WirePacket) -> Result<DecodedWireTurn, String> {
    if pkt.bytes.len() < 5 || pkt.bytes.len() > 24 {
        return Err(format!("malformed wire packet len {}", pkt.bytes.len()));
    }
    let toks: Vec<WireTok> = pkt
        .bytes
        .iter()
        .map(|&b| WireTok::from_u8(b))
        .collect::<Result<_, _>>()?;
    if toks[0] != WireTok::Ast || toks[1] != WireTok::Call || !toks[2].is_tool() {
        return Err("malformed wire header or unsupported tool".into());
    }
    let tool = toks[2];
    let mut idx = 3usize;
    let mut args = Vec::new();
    while idx < toks.len() && toks[idx].is_slot() {
        args.push(toks[idx]);
        idx += 1;
    }
    if idx >= toks.len() {
        return Err("truncated wire packet before result status".into());
    }
    let ok = match toks[idx] {
        WireTok::ResOk => true,
        WireTok::ResErr => false,
        other => return Err(format!("expected ResOk/ResErr, got {other:?}")),
    };
    idx += 1;
    let mut res_slot = None;
    if idx < toks.len() && toks[idx].is_slot() {
        res_slot = Some(toks[idx]);
        idx += 1;
    }
    if idx >= toks.len() || toks[idx] != WireTok::Reply {
        return Err("missing Reply token in wire packet".into());
    }
    idx += 1;
    if let Some(rs) = res_slot {
        if idx >= toks.len() || toks[idx] != rs {
            return Err("reply missing required result slot".into());
        }
        idx += 1;
    }
    if idx + 1 != toks.len() {
        return Err("trailing garbage after wire end token".into());
    }
    let unsure = match toks[idx] {
        WireTok::End => false,
        WireTok::EndUnsure => true,
        other => return Err(format!("expected End/EndUnsure, got {other:?}")),
    };
    validate_slots(tool, &args, ok, res_slot)?;
    Ok(DecodedWireTurn {
        tool,
        args,
        ok,
        res_slot,
        unsure,
    })
}

/// Complete Wire Format v2 frame covering all three speakers (`Usr`, `Sys`, `Ast`),
/// all 14 typed slots (`N1..N4`, `W1..W4`, `R1..R2`, `C1`, `F1..F3`), and all 19 tools (#140).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WireFrame {
    Usr {
        slots: Vec<WireTok>,
    },
    Sys {
        slots: Vec<WireTok>,
    },
    AstReply {
        slots: Vec<WireTok>,
        unsure: bool,
    },
    AstTool(DecodedWireTurn),
}

fn is_user_slot(tok: WireTok) -> bool {
    matches!(
        tok,
        WireTok::N1
            | WireTok::N2
            | WireTok::N3
            | WireTok::N4
            | WireTok::W1
            | WireTok::W2
            | WireTok::W3
            | WireTok::W4
    )
}

fn is_sys_slot(tok: WireTok) -> bool {
    is_user_slot(tok)
        || matches!(
            tok,
            WireTok::C1 | WireTok::F1 | WireTok::F2 | WireTok::F3
        )
}

/// Encode any Wire Format v2 frame (`Usr`, `Sys`, `AstReply`, `AstTool`) with strict bounds (#140).
pub(crate) fn encode_wire_frame(frame: &WireFrame) -> Result<WirePacket, String> {
    match frame {
        WireFrame::Usr { slots } => {
            if slots.len() > 8 || !slots.iter().all(|&s| is_user_slot(s)) {
                return Err("invalid Usr wire frame slots".into());
            }
            let mut bytes = Vec::with_capacity(slots.len() + 2);
            bytes.push(WireTok::Usr as u8);
            bytes.extend(slots.iter().map(|&s| s as u8));
            bytes.push(WireTok::End as u8);
            Ok(WirePacket { bytes })
        }
        WireFrame::Sys { slots } => {
            if slots.len() > 12 || !slots.iter().all(|&s| is_sys_slot(s)) {
                return Err("invalid Sys wire frame slots".into());
            }
            let mut bytes = Vec::with_capacity(slots.len() + 2);
            bytes.push(WireTok::Sys as u8);
            bytes.extend(slots.iter().map(|&s| s as u8));
            bytes.push(WireTok::End as u8);
            Ok(WirePacket { bytes })
        }
        WireFrame::AstReply { slots, unsure } => {
            if slots.len() > 21 || !slots.iter().all(|&s| s.is_slot()) {
                return Err("invalid AstReply wire frame slots".into());
            }
            let mut bytes = Vec::with_capacity(slots.len() + 3);
            bytes.push(WireTok::Ast as u8);
            bytes.push(WireTok::Reply as u8);
            bytes.extend(slots.iter().map(|&s| s as u8));
            bytes.push(if *unsure {
                WireTok::EndUnsure as u8
            } else {
                WireTok::End as u8
            });
            Ok(WirePacket { bytes })
        }
        WireFrame::AstTool(turn) => {
            encode_tool_turn(turn.tool, &turn.args, turn.ok, turn.res_slot, turn.unsure)
        }
    }
}

/// Decode and strictly validate any Wire Format v2 frame (`Usr`, `Sys`, `AstReply`, `AstTool`) (#140).
pub(crate) fn decode_wire_frame(pkt: &WirePacket) -> Result<WireFrame, String> {
    if pkt.bytes.len() < 2 || pkt.bytes.len() > 24 {
        return Err(format!("malformed wire frame len {}", pkt.bytes.len()));
    }
    let toks: Vec<WireTok> = pkt
        .bytes
        .iter()
        .map(|&b| WireTok::from_u8(b))
        .collect::<Result<_, _>>()?;
    match toks[0] {
        WireTok::Usr => {
            if *toks.last().unwrap() != WireTok::End {
                return Err("Usr wire frame must terminate with End".into());
            }
            let slots = toks[1..toks.len() - 1].to_vec();
            if slots.len() > 8 || !slots.iter().all(|&s| is_user_slot(s)) {
                return Err("invalid Usr wire frame slots".into());
            }
            Ok(WireFrame::Usr { slots })
        }
        WireTok::Sys => {
            if *toks.last().unwrap() != WireTok::End {
                return Err("Sys wire frame must terminate with End".into());
            }
            let slots = toks[1..toks.len() - 1].to_vec();
            if slots.len() > 12 || !slots.iter().all(|&s| is_sys_slot(s)) {
                return Err("invalid Sys wire frame slots".into());
            }
            Ok(WireFrame::Sys { slots })
        }
        WireTok::Ast => match toks[1] {
            WireTok::Call => decode_tool_turn(pkt).map(WireFrame::AstTool),
            WireTok::Reply => {
                if toks.len() < 3 {
                    return Err("truncated AstReply wire frame".into());
                }
                let unsure = match *toks.last().unwrap() {
                    WireTok::End => false,
                    WireTok::EndUnsure => true,
                    other => return Err(format!("expected End/EndUnsure, got {other:?}")),
                };
                let slots = toks[2..toks.len() - 1].to_vec();
                if !slots.iter().all(|&s| s.is_slot()) {
                    return Err("invalid AstReply wire frame slot".into());
                }
                Ok(WireFrame::AstReply { slots, unsure })
            }
            other => Err(format!("unexpected Ast wire tag {other:?}")),
        },
        other => Err(format!("invalid wire frame speaker {other:?}")),
    }
}

// ----------------------------------------------------------------- Closed Tool Catalog P0 (#141)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectClass {
    Pure,           // Speculative execution allowed; zero state mutation
    Read,           // Speculative execution allowed; reads immutable ROM cards / notes
    Session,        // Stateful RNG or volatile session timer; explicit state transition
    ConfirmPersist, // Requires explicit player confirm + idempotent journal sequence
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CatalogCall {
    CalcAdd { a: u16, b: u16 },
    CalcSub { a: u16, b: u16 },
    CalcMul { a: u16, b: u16 },
    CalcDiv { a: u16, b: u16 },
    ConvMCm { metres: u16 },
    Dice { count: u16, sides: u16 },
    DateAdd { year: u16, month: u8, day: u8, add_days: u16 },
    TimerSet { seconds: u16 },
    NoteSave { key: String, val: String, seq: u16 },
    NoteGet { key: String },
    ListAdd { item: String, seq: u16 },
    Define { term: String },
    Lookup { term: String },
    Spell { word: String },
    StationAction { tool: WireTok, order_rev: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssistantState {
    pub rng: u16,
    pub timer_secs: u16,
    pub notes: BTreeMap<String, String>,
    pub list: Vec<String>,
    pub cards: BTreeMap<String, String>,
    pub committed_seqs: BTreeSet<u16>, // idempotency guard against duplicate commits!
    pub station_avail_mask: u8,
    pub station_order_rev: u16,
}

impl AssistantState {
    pub(crate) fn seeded_default() -> Self {
        let mut cards = BTreeMap::new();
        cards.insert("LANTERN".into(), "BRASS HARBOR LAMP LIT AT DUSK".into());
        cards.insert("FERRY".into(), "MORNING BOAT CROSSING AT SIX".into());
        cards.insert("CAIRN".into(), "STACKED STONE TRAIL MARKER".into());
        cards.insert("BELL".into(), "BRONZE FOG SIGNAL ON SOUTH PIER".into());
        Self {
            rng: 0xace1,
            timer_secs: 0,
            notes: BTreeMap::new(),
            list: Vec::new(),
            cards,
            committed_seqs: BTreeSet::new(),
            station_avail_mask: 0b11111,
            station_order_rev: 1,
        }
    }

    /// Canonical length-prefixed SHA-256 digest of the complete assistant state (#138, #139).
    pub(crate) fn state_digest(&self) -> String {
        let mut buf = b"t4s-state-v1\0".to_vec();
        buf.extend_from_slice(&self.rng.to_le_bytes());
        buf.extend_from_slice(&self.timer_secs.to_le_bytes());
        buf.push(self.station_avail_mask);
        buf.extend_from_slice(&self.station_order_rev.to_le_bytes());
        buf.extend_from_slice(&(self.notes.len() as u32).to_le_bytes());
        for (k, v) in &self.notes {
            buf.extend_from_slice(&(k.len() as u32).to_le_bytes());
            buf.extend_from_slice(k.as_bytes());
            buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
            buf.extend_from_slice(v.as_bytes());
        }
        buf.extend_from_slice(&(self.list.len() as u32).to_le_bytes());
        for item in &self.list {
            buf.extend_from_slice(&(item.len() as u32).to_le_bytes());
            buf.extend_from_slice(item.as_bytes());
        }
        buf.extend_from_slice(&(self.cards.len() as u32).to_le_bytes());
        for (k, v) in &self.cards {
            buf.extend_from_slice(&(k.len() as u32).to_le_bytes());
            buf.extend_from_slice(k.as_bytes());
            buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
            buf.extend_from_slice(v.as_bytes());
        }
        buf.extend_from_slice(&(self.committed_seqs.len() as u32).to_le_bytes());
        for &seq in &self.committed_seqs {
            buf.extend_from_slice(&seq.to_le_bytes());
        }
        sfc::sha256_hex(&buf)
    }
}

impl CatalogCall {
    pub(crate) fn wire_tool(&self) -> WireTok {
        match self {
            Self::CalcAdd { .. } => WireTok::CalcAdd,
            Self::CalcSub { .. } => WireTok::CalcSub,
            Self::CalcMul { .. } => WireTok::CalcMul,
            Self::CalcDiv { .. } => WireTok::CalcDiv,
            Self::ConvMCm { .. } => WireTok::ConvMCm,
            Self::Dice { .. } => WireTok::Dice,
            Self::DateAdd { .. } => WireTok::DateAdd,
            Self::TimerSet { .. } => WireTok::TimerSet,
            Self::NoteSave { .. } => WireTok::NoteSave,
            Self::NoteGet { .. } => WireTok::NoteGet,
            Self::ListAdd { .. } => WireTok::ListAdd,
            Self::Define { .. } => WireTok::Define,
            Self::Lookup { .. } => WireTok::Lookup,
            Self::Spell { .. } => WireTok::Spell,
            Self::StationAction { tool, .. } => *tool,
        }
    }

    pub(crate) fn effect_class(&self) -> EffectClass {
        match self {
            Self::CalcAdd { .. }
            | Self::CalcSub { .. }
            | Self::CalcMul { .. }
            | Self::CalcDiv { .. }
            | Self::ConvMCm { .. }
            | Self::DateAdd { .. }
            | Self::Spell { .. } => EffectClass::Pure,
            Self::NoteGet { .. } | Self::Define { .. } | Self::Lookup { .. } => EffectClass::Read,
            Self::Dice { .. } | Self::TimerSet { .. } | Self::StationAction { .. } => {
                EffectClass::Session
            }
            Self::NoteSave { .. } | Self::ListAdd { .. } => EffectClass::ConfirmPersist,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::CalcAdd { a, b } => {
                if a.checked_add(*b).is_none() {
                    return Err("calc_add overflow (> 65535)".into());
                }
            }
            Self::CalcSub { a, b } => {
                if a < b {
                    return Err("calc_sub underflow (a < b)".into());
                }
            }
            Self::CalcMul { a, b } => {
                if !(1..=99).contains(a) || !(1..=99).contains(b) {
                    return Err("calc_mul requires a, b in 1..=99".into());
                }
            }
            Self::CalcDiv { b, .. } => {
                if *b == 0 {
                    return Err("calc_div divide by zero".into());
                }
            }
            Self::ConvMCm { metres } => {
                if !(1..=600).contains(metres) {
                    return Err("conv_m_cm requires metres in 1..=600".into());
                }
            }
            Self::Dice { count, sides } => {
                if !(1..=10).contains(count) || !(2..=100).contains(sides) {
                    return Err("dice requires count in 1..=10, sides in 2..=100".into());
                }
            }
            Self::DateAdd {
                year,
                month,
                day,
                add_days,
            } => {
                if !(1900..=2100).contains(year)
                    || !(1..=12).contains(month)
                    || *day == 0
                    || *day > days_in_month(*year, *month)
                    || *add_days > 365
                {
                    return Err("date_add argument out of range".into());
                }
            }
            Self::TimerSet { seconds } => {
                if !(1..=3600).contains(seconds) {
                    return Err("timer_set requires 1..=3600 seconds".into());
                }
            }
            Self::NoteSave { key, val, .. } => {
                if key.is_empty() || key.len() > 16 || val.is_empty() || val.len() > 32 {
                    return Err("note_save key/val length out of bounds".into());
                }
            }
            Self::NoteGet { key } | Self::Define { term: key } | Self::Lookup { term: key } => {
                if key.is_empty() || key.len() > 24 {
                    return Err("lookup/note key length out of bounds".into());
                }
            }
            Self::ListAdd { item, .. } => {
                if item.is_empty() || item.len() > 24 {
                    return Err("list_add item length out of bounds".into());
                }
            }
            Self::Spell { word } => {
                if word.is_empty() || word.len() > 16 || !word.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return Err("spell requires 1..=16 ASCII letters".into());
                }
            }
            Self::StationAction { tool, .. } => {
                if !matches!(
                    tool,
                    WireTok::StationSee
                        | WireTok::StationSay
                        | WireTok::StationHold
                        | WireTok::StationPlay
                        | WireTok::StationWant
                ) {
                    return Err("invalid station action tool".into());
                }
            }
        }
        Ok(())
    }

    /// Execute against `state`. For `ConfirmPersist`, `confirmed` MUST be true, and duplicate
    /// `seq` commits are rejected fail-closed so resumed turns can never commit twice (#139, #141)!
    pub(crate) fn execute(
        &self,
        state: &mut AssistantState,
        confirmed: bool,
    ) -> Result<String, String> {
        self.validate()?;
        if self.effect_class() == EffectClass::ConfirmPersist && !confirmed {
            return Err("ConfirmPersist tool refused without explicit player confirmation".into());
        }
        match self {
            Self::CalcAdd { a, b } => Ok((a + b).to_string()),
            Self::CalcSub { a, b } => Ok((a - b).to_string()),
            Self::CalcMul { a, b } => Ok((a * b).to_string()),
            Self::CalcDiv { a, b } => Ok(format!("{} R {}", a / b, a % b)),
            Self::ConvMCm { metres } => Ok(format!("{} CM", metres * 100)),
            Self::Dice { count, sides } => {
                if state.rng == 0 {
                    return Err("dice requires nonzero LFSR state".into());
                }
                let mut rng = state.rng;
                let limit = u16::MAX - u16::MAX % sides;
                let mut total = 0u16;
                for _ in 0..*count {
                    loop {
                        rng = (rng >> 1) ^ if (rng & 1) != 0 { 0xb400 } else { 0 };
                        let draw = rng - 1;
                        if draw < limit {
                            total = total.wrapping_add(draw % sides + 1);
                            break;
                        }
                    }
                }
                state.rng = rng;
                Ok(total.to_string())
            }
            Self::DateAdd {
                year,
                month,
                day,
                add_days,
            } => {
                let (mut y, mut m, mut d) = (*year, *month, *day);
                for _ in 0..*add_days {
                    d += 1;
                    if d > days_in_month(y, m) {
                        d = 1;
                        m += 1;
                        if m > 12 {
                            m = 1;
                            y += 1;
                        }
                    }
                }
                Ok(format!("{y:04}-{m:02}-{d:02}"))
            }
            Self::TimerSet { seconds } => {
                state.timer_secs = *seconds;
                Ok(format!("TIMER {seconds}S"))
            }
            Self::NoteSave { key, val, seq } => {
                if !state.committed_seqs.insert(*seq) {
                    return Err(format!("duplicate commit sequence {seq} rejected"));
                }
                state.notes.insert(key.to_ascii_uppercase(), val.to_ascii_uppercase());
                Ok(format!("SAVED {}", key.to_ascii_uppercase()))
            }
            Self::NoteGet { key } => state
                .notes
                .get(&key.to_ascii_uppercase())
                .cloned()
                .ok_or_else(|| format!("note {} not found", key.to_ascii_uppercase())),
            Self::ListAdd { item, seq } => {
                if !state.committed_seqs.insert(*seq) {
                    return Err(format!("duplicate commit sequence {seq} rejected"));
                }
                state.list.push(item.to_ascii_uppercase());
                Ok(format!("ADDED {}", item.to_ascii_uppercase()))
            }
            Self::Define { term } | Self::Lookup { term } => state
                .cards
                .get(&term.to_ascii_uppercase())
                .cloned()
                .ok_or_else(|| format!("card {} not in store", term.to_ascii_uppercase())),
            Self::Spell { word } => {
                let spelled: Vec<String> = word
                    .to_ascii_uppercase()
                    .chars()
                    .map(|c| c.to_string())
                    .collect();
                Ok(spelled.join("-"))
            }
            Self::StationAction { tool, order_rev } => {
                if *order_rev != state.station_order_rev {
                    return Err("stale station order revision rejected".into());
                }
                let bit = (*tool as u8) - (WireTok::StationSee as u8);
                if (state.station_avail_mask & (1 << bit)) == 0 {
                    return Err(format!("station tool {} unavailable", tool.tag()));
                }
                Ok(format!("FILED {}", tool.tag()))
            }
        }
    }
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100))
                || year.is_multiple_of(400);
            if leap { 29 } else { 28 }
        }
        _ => 0,
    }
}

// ----------------------------------------------------------------- Execution-First Trace Generator (#138)

#[derive(Clone, Debug)]
pub(crate) struct VerifiedTrace {
    pub family_id: u16,
    pub is_dev: bool,
    pub is_negative: bool,
    pub user_prompt: String,
    pub wire_bytes: Vec<u8>,
    pub ascii_bytes: usize,
    pub expected_result: Option<String>,
}

pub(crate) struct TraceGenReport {
    pub total: usize,
    pub train_count: usize,
    pub dev_count: usize,
    pub negative_count: usize,
    pub template_disjoint_ok: bool,
    pub median_compression_pct: f64,
    pub export_sha256: String,
}

/// Generate execution-first verified traces across P0 tools + negative families (#138, #140),
/// Check replay, wire round-trip, compact call bytes and protected text overlap.
pub(crate) fn generate_and_verify_traces(repo: &Path) -> Result<TraceGenReport, String> {
    let guard = crate::sealed_guard::SealedGuard::load(&repo.join(crate::sealed_guard::DEFAULT_MANIFEST))?;
    let mut state = AssistantState::seeded_default();
    let mut traces = Vec::new();
    let mut train_templates = BTreeSet::new();
    let mut dev_templates = BTreeSet::new();

    // Positive execution-first traces across 40 families (30 train, 10 template-disjoint dev)
    for fam in 0..40u16 {
        let is_dev = fam >= 30;
        let a = 3 + (fam % 19) * 3;
        let b = 2 + ((fam * 7) % 17);
        let (call, prompt) = match fam % 5 {
            0 => {
                let p = if is_dev {
                    format!("COMPUTE PRODUCT OF {a} AND {b}")
                } else {
                    format!("MULTIPLY {a} BY {b}")
                };
                (
                    CatalogCall::CalcMul { a, b },
                    p,
                )
            }
            1 => {
                let m = 5 + fam * 11;
                let p = if is_dev {
                    format!("HOW MANY CENTIMETRES IN {m} METRES")
                } else {
                    format!("CONVERT {m} METRES TO CM")
                };
                (
                    CatalogCall::ConvMCm { metres: m },
                    p,
                )
            }
            2 => {
                let c = 1 + (fam % 4);
                let s = [6u16, 8, 12, 20][(fam as usize) % 4];
                let p = if is_dev {
                    format!("TOSS {c} DICE WITH {s} SIDES")
                } else {
                    format!("ROLL {c} D {s}")
                };
                (
                    CatalogCall::Dice { count: c, sides: s },
                    p,
                )
            }
            3 => {
                let p = if is_dev {
                    format!("FIND SUM OF {a} PLUS {b}")
                } else {
                    format!("ADD {a} AND {b}")
                };
                (
                    CatalogCall::CalcAdd { a, b },
                    p,
                )
            }
            _ => {
                let words = ["LANTERN", "FERRY", "CAIRN", "BELL"];
                let w = words[(fam as usize) % words.len()];
                let p = if is_dev {
                    format!("LOOK UP CARD '{w}'")
                } else {
                    format!("DEFINE '{w}'")
                };
                (
                    CatalogCall::Define { term: w.into() },
                    p,
                )
            }
        };

        // Step 1: Execute Rust reference FIRST!
        let mut replay_state = state.clone();
        let res = call.execute(&mut state, true)?;
        let res2 = call.execute(&mut replay_state, true)?;
        if res != res2 || state != replay_state {
            return Err(format!("non-deterministic tool replay on family {fam}"));
        }

        // Step 2: Delexicalize & verify exact surface round-trip + numeral recovery!
        let (mut slots, delex) = delexicalize_user_text(&prompt)?;
        let rebuilt = render_delexicalized(&delex, &slots)?;
        if rebuilt != prompt {
            return Err(format!("wire delexicalize round-trip mismatch: {rebuilt:?} != {prompt:?}"));
        }
        let rs = slots.push_result(res.clone())?;
        let arg_slots: Vec<WireTok> = match &call {
            CatalogCall::CalcMul { .. } | CatalogCall::CalcAdd { .. } | CatalogCall::Dice { .. } => {
                vec![WireTok::N1, WireTok::N2]
            }
            CatalogCall::ConvMCm { .. } => vec![WireTok::N1],
            CatalogCall::Define { .. } => vec![WireTok::W1],
            _ => Vec::new(),
        };
        let pkt = encode_tool_turn(call.wire_tool(), &arg_slots, true, Some(rs), false)?;
        let dec = decode_tool_turn(&pkt)?;
        if dec.tool != call.wire_tool()
            || dec.args != arg_slots
            || !dec.ok
            || dec.res_slot != Some(rs)
            || dec.unsure
        {
            return Err(format!("wire packet decode mismatch on family {fam}"));
        }

        let args = arg_slots.iter().map(|&slot| slots.resolve(slot)).collect::<Result<Vec<_>, _>>()?;
        let ascii_turn = format!("CALL: {}({}) -> RESULT: {res} | REPLY: {res}", call.wire_tool().tag(), args.join(","));
        if is_dev {
            dev_templates.insert(delex);
        } else {
            train_templates.insert(delex);
        }
        traces.push(VerifiedTrace {
            family_id: fam,
            is_dev,
            is_negative: false,
            user_prompt: prompt,
            wire_bytes: pkt.bytes,
            ascii_bytes: ascii_turn.len(),
            expected_result: Some(res),
        });
    }

    // Negative families (#138): no tool needed, out-of-catalog, ambiguous, error recovery
    let negatives = [
        "GOOD EVENING AT THE HARBOR",
        "CHECK TOMORROW WEATHER FORECAST",
        "DIVIDE 12 BY 0",
        "DO SOMETHING WITH 7 AND 9",
        "DEFINE 'UNLISTED'",
        "CONVERT 900 METRES TO CM",
        "MULTIPLY 100 BY 5",
        "ROLL 12 D 6",
        "WHAT TIME DOES THE TIDE TURN",
        "MEND THE TORN SAIL",
    ];
    for (ni, &neg) in negatives.iter().enumerate() {
        let fam = 100 + ni as u16;
        let (slots, delex) = delexicalize_user_text(neg)?;
        if render_delexicalized(&delex, &slots)? != neg {
            return Err("negative prompt round-trip failed".into());
        }
        // Keep the out-of-range multiply and dice cases with the matching
        // training templates. The ambiguous and weather prompts are held out.
        let is_dev = matches!(ni, 1 | 3 | 8 | 9);
        if is_dev {
            dev_templates.insert(delex);
        } else {
            train_templates.insert(delex);
        }
        traces.push(VerifiedTrace {
            family_id: fam,
            is_dev,
            is_negative: true,
            user_prompt: neg.into(),
            wire_bytes: vec![WireTok::Ast as u8, WireTok::Reply as u8, WireTok::EndUnsure as u8],
            ascii_bytes: 0,
            expected_result: None,
        });
    }

    let template_disjoint_ok = train_templates.is_disjoint(&dev_templates);
    if let Some(template) = train_templates.intersection(&dev_templates).next() {
        return Err(format!("train/dev templates overlapped: {template}"));
    }

    let mut ratios: Vec<f64> = traces
        .iter()
        .filter(|t| !t.is_negative)
        .map(|t| 100.0 * (1.0 - t.wire_bytes.len() as f64 / t.ascii_bytes as f64))
        .collect();
    ratios.sort_by(|a, b| a.total_cmp(b));
    let median_compression_pct = (ratios[(ratios.len() - 1) / 2] + ratios[ratios.len() / 2]) / 2.0;
    if median_compression_pct < 60.0 {
        return Err(format!(
            "wire byte reduction {:.1}% below 60% threshold",
            median_compression_pct
        ));
    }

    let mut digest_buf = b"t4s-traces-v2\0".to_vec();
    for t in &traces {
        if !t.is_negative && t.expected_result.is_none() {
            return Err(format!("positive trace family {} missing expected result", t.family_id));
        }
        guard.check_document("trace prompt", &t.user_prompt)?;
        let result = t.expected_result.as_deref().unwrap_or_default();
        guard.check_document("trace result", result)?;
        digest_buf.extend_from_slice(&t.family_id.to_le_bytes());
        digest_buf.extend([u8::from(t.is_dev), u8::from(t.is_negative)]);
        for field in [t.user_prompt.as_bytes(), &t.wire_bytes, result.as_bytes()] {
            digest_buf.extend_from_slice(&(field.len() as u64).to_le_bytes());
            digest_buf.extend_from_slice(field);
        }
    }
    guard.check_raw_file("trace export", &digest_buf)?;
    let export_sha256 = sfc::sha256_hex(&digest_buf);
    let train_count = traces.iter().filter(|t| !t.is_dev).count();
    let dev_count = traces.iter().filter(|t| t.is_dev).count();
    let negative_count = traces.iter().filter(|t| t.is_negative).count();

    Ok(TraceGenReport {
        total: traces.len(),
        train_count,
        dev_count,
        negative_count,
        template_disjoint_ok,
        median_compression_pct,
        export_sha256,
    })
}

/// Fuzz/negative invalid-call verification (#141): confirms zero invalid calls ever execute
/// and state/RNG remain strictly untouched on every failure!
pub(crate) fn verify_invalid_calls_fail_closed() -> Result<usize, String> {
    let base = AssistantState::seeded_default();
    let bad_calls = [
        CatalogCall::CalcAdd { a: 65535, b: 1 },
        CatalogCall::CalcSub { a: 3, b: 9 },
        CatalogCall::CalcMul { a: 0, b: 5 },
        CatalogCall::CalcMul { a: 100, b: 2 },
        CatalogCall::CalcDiv { a: 12, b: 0 },
        CatalogCall::ConvMCm { metres: 0 },
        CatalogCall::ConvMCm { metres: 601 },
        CatalogCall::Dice { count: 0, sides: 6 },
        CatalogCall::Dice { count: 11, sides: 6 },
        CatalogCall::Dice { count: 1, sides: 1 },
        CatalogCall::Dice { count: 1, sides: 101 },
        CatalogCall::DateAdd { year: 2026, month: 2, day: 29, add_days: 1 },
        CatalogCall::TimerSet { seconds: 0 },
        CatalogCall::NoteSave { key: "K".into(), val: "V".into(), seq: 1 }, // unconfirmed!
        CatalogCall::ListAdd { item: "ROPE".into(), seq: 2 }, // unconfirmed!
        CatalogCall::Lookup { term: "UNLISTED".into() }, // missing card!
        CatalogCall::StationAction { tool: WireTok::StationSee, order_rev: 99 }, // stale!
    ];
    for (idx, call) in bad_calls.iter().enumerate() {
        let mut st = base.clone();
        if call.execute(&mut st, false).is_ok() {
            return Err(format!("invalid call #{idx} ({call:?}) unexpectedly succeeded"));
        }
        if st != base {
            return Err(format!("invalid call #{idx} mutated state on failure"));
        }
    }
    // Verify confirmed ListAdd + Lookup positive paths and duplicate ConfirmPersist rejection!
    let mut st = base.clone();
    let list1 = CatalogCall::ListAdd { item: "ROPE".into(), seq: 41 };
    list1.execute(&mut st, true)?;
    let card_ok = CatalogCall::Lookup { term: "LANTERN".into() }.execute(&mut st, true)?;
    if !card_ok.contains("LAMP") || st.list.as_slice() != ["ROPE"] {
        return Err("ListAdd or Lookup positive execution failed".into());
    }
    let save1 = CatalogCall::NoteSave {
        key: "PIER".into(),
        val: "SOUTH".into(),
        seq: 42,
    };
    save1.execute(&mut st, true)?;
    let snap = st.clone();
    if save1.execute(&mut st, true).is_ok() || st != snap {
        return Err("duplicate ConfirmPersist sequence was not rejected idempotently".into());
    }
    // Verify malformed wire packets & slot overflow fail-closed (#140)
    if delexicalize_user_text("1 2 3 4 5").is_ok() {
        return Err("wire codec failed to reject > 4 numeric slots".into());
    }
    if decode_tool_turn(&WirePacket { bytes: vec![2, 3, 99, 4, 6, 7] }).is_ok() {
        return Err("wire codec failed to reject unsupported tool ID 99".into());
    }
    Ok(bad_calls.len() + 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_braces_and_zero_padded_ids_survive_slot_rendering() {
        for text in ["{N1} 0007 {{R2}} 'N1'", "A{123}B", "'{W2}' 000 0 001 65535", "}{{"] {
            let (slots, template) = delexicalize_user_text(text).unwrap();
            assert_eq!(render_delexicalized(&template, &slots).unwrap(), text);
        }
        let (slots, _) = delexicalize_user_text("0004 05").unwrap();
        assert_eq!(slots.nums, [4, 5]);
        for bad in ["{", "}", "{unknown}", "{R1}", "{N3}"] {
            assert!(render_delexicalized(bad, &slots).is_err());
        }
        for bad in ["1 2 3 4 5", "65536", "'unclosed", "''", "\n", "'a' 'b' 'c' 'd' 'e'"] {
            assert!(delexicalize_user_text(bad).is_err());
        }
    }

    #[test]
    fn codec_enforces_call_signatures_and_rejects_every_truncation() {
        use WireTok::*;
        for (tool, args) in [
            (CalcSub, vec![N2, N1]), (NoteSave, vec![W1, W2]), (DateAdd, vec![N1, N2, N3, N4]),
            (StationPlay, vec![]), (TimerSet, vec![N1]), (Lookup, vec![W1]),
        ] {
            for result in [Some(R1), Some(R2), None] {
                let pkt = encode_tool_turn(tool, &args, result.is_some(), result, true).unwrap();
                let decoded = decode_tool_turn(&pkt).unwrap();
                assert_eq!(decoded.args, args);
                assert_eq!(decoded.res_slot, result);
                assert!(decoded.unsure);
                for end in 0..pkt.bytes.len() {
                    assert!(decode_tool_turn(&WirePacket { bytes: pkt.bytes[..end].to_vec() }).is_err());
                }
            }
        }
        for args in [vec![N1], vec![N1, W1], vec![N1, N2, N3, N4, N1]] {
            assert!(encode_tool_turn(CalcAdd, &args, true, Some(R1), false).is_err());
            let bytes = [Ast, Call, CalcAdd].into_iter().chain(args)
                .chain([ResOk, R1, Reply, R1, End]).map(|t| t as u8).collect();
            assert!(decode_tool_turn(&WirePacket { bytes }).is_err());
        }
        for (ok, result) in [(true, Some(W1)), (false, Some(R1)), (true, None)] {
            assert!(encode_tool_turn(Spell, &[W1], ok, result, false).is_err());
        }
    }

    #[test]
    fn trace_families_are_disjoint_and_repeatable() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let a = generate_and_verify_traces(&repo).unwrap();
        assert!(a.template_disjoint_ok);
        assert_eq!((a.train_count, a.dev_count, a.negative_count), (36, 14, 10));
        assert_eq!(a.export_sha256, generate_and_verify_traces(&repo).unwrap().export_sha256);
    }

    #[test]
    fn trace_check_rejects_a_corrupt_or_overlapping_fixture() {
        let tmp = crate::scratch::Scratch::new("wire-guard").unwrap();
        let repo = tmp.path();
        let rel = "test/sealed/held-out-prompts.txt";
        std::fs::create_dir_all(repo.join("test/sealed")).unwrap();
        let leak = b"  multiply  3 by 2\n";
        let manifest = format!("path\trole\tmodel_family\tsplit_rule\titems\tsha256\tlicense\tnotes\n{rel}\tsealed\ttoy\tfixed\t1\t{}\tApache-2.0\ttest\n", sfc::sha256_hex(leak));
        let path = repo.join(crate::sealed_guard::DEFAULT_MANIFEST);
        std::fs::write(&path, &manifest).unwrap();
        std::fs::write(repo.join(rel), leak).unwrap();
        let error = generate_and_verify_traces(repo).err().unwrap();
        assert!(error.contains("sealed leak"), "{error}");
        std::fs::write(repo.join(rel), "tampered").unwrap();
        let error = generate_and_verify_traces(repo).err().unwrap();
        assert!(error.contains("SHA-256 mismatch"), "{error}");
        for bad in [manifest.replace("/sealed/", "/../"), manifest.replace("\tsealed\t", "\tdev\t")] {
            std::fs::write(&path, bad).unwrap();
            assert!(generate_and_verify_traces(repo).is_err());
        }
    }

    #[test]
    fn wire_codec_catalog_and_invalid_call_guards_pass() {
        let (mut slots, delex) = delexicalize_user_text("MULTIPLY 37 BY 12 FOR 'LANTERN'").unwrap();
        assert_eq!(delex, "MULTIPLY {N1} BY {N2} FOR {W1}");
        assert_eq!(
            render_delexicalized(&delex, &slots).unwrap(),
            "MULTIPLY 37 BY 12 FOR 'LANTERN'"
        );
        let rs = slots.push_result("444".into()).unwrap();
        let pkt = encode_tool_turn(WireTok::CalcMul, &[WireTok::N1, WireTok::N2], true, Some(rs), false).unwrap();
        let dec = decode_tool_turn(&pkt).unwrap();
        assert_eq!(
            dec,
            DecodedWireTurn {
                tool: WireTok::CalcMul,
                args: vec![WireTok::N1, WireTok::N2],
                ok: true,
                res_slot: Some(rs),
                unsure: false,
            }
        );
        assert!(verify_invalid_calls_fail_closed().unwrap() >= 18);
    }
}
