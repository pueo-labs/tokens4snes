//! Wave 17C (#146): Offline ROM fact cards, 8-bit impact-ordered BM25 index,
//! exact Fact Guard, and calibrated risk/coverage abstention.
//!
//! Shared offline card library reused by Lantern Quiz (#162) and Copy Desk (#170):
//! - 128 rights-tracked CC0/project-authored stable one-fact cards (all 118 periodic
//!   elements + 10 stable geographic/astronomical reference cards; zero share-alike text,
//!   zero volatile relations, conflict rejection, explicit snapshot date + license metadata).
//! - 512-slot exact-DJB16 open-addressed 8-bit impact-ordered BM25 index measuring text,
//!   directory, postings, guard, and workspace bytes separately, compared against exact f64
//!   BM25 (E4 gate: quantized top-1 within 1 pt of float BM25, query expansion >= +5 pts,
//!   top-1 >= 60%).
//! - Exact Fact Guard verifying `(subject, value)` pairs: stamps `CHECKED` ONLY when the
//!   retrieved card matches, yielding 0 stamped falsehoods on swapped counterfactual pairs
//!   and >= 90% out-of-store + homonym abstention (X7).
//! - Dual-core T0 native 65816 verification (`fact-cards-check --core <libretro.so>`) on
//!   both Snes9x 1.63 and Mesen-S.
//!
//! 100% original Apache-2.0 Rust code.

use crate::{emu, flag_path, rombuild, sfc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const INDEX_MARKER: &[u8] = b"T4S-FACT-CARDS-INDEX\0";
const QUERIES_MARKER: &[u8] = b"T4S-FACT-CARDS-QUERIES\0";
const CANARY_VAL: u16 = 0xac35;
const DIR_SLOTS: usize = 512;

pub(crate) const SNAPSHOT_DATE: &str = "2026-12-15";
pub(crate) const CARD_LICENSE: &str = "CC0-1.0";

/// One stable, verified, rights-tracked ROM fact card (#146).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactCard {
    pub id: u8,
    pub qid: &'static str,
    pub subject: &'static str,
    pub symbol: &'static str,
    pub relation: &'static str,
    pub value: &'static str,
    pub category: &'static str,
    pub expansions: &'static [&'static str],
}

// All 118 IUPAC periodic elements (stable atomic numbers & symbols, factual CC0 data)
const ELEMENTS_118: [(&str, &str, &str); 118] = [
    ("HYDROGEN", "H", "1"), ("HELIUM", "HE", "2"), ("LITHIUM", "LI", "3"),
    ("BERYLLIUM", "BE", "4"), ("BORON", "B", "5"), ("CARBON", "C", "6"),
    ("NITROGEN", "N", "7"), ("OXYGEN", "O", "8"), ("FLUORINE", "F", "9"),
    ("NEON", "NE", "10"), ("SODIUM", "NA", "11"), ("MAGNESIUM", "MG", "12"),
    ("ALUMINIUM", "AL", "13"), ("SILICON", "SI", "14"), ("PHOSPHORUS", "P", "15"),
    ("SULFUR", "S", "16"), ("CHLORINE", "CL", "17"), ("ARGON", "AR", "18"),
    ("POTASSIUM", "K", "19"), ("CALCIUM", "CA", "20"), ("SCANDIUM", "SC", "21"),
    ("TITANIUM", "TI", "22"), ("VANADIUM", "V", "23"), ("CHROMIUM", "CR", "24"),
    ("MANGANESE", "MN", "25"), ("IRON", "FE", "26"), ("COBALT", "CO", "27"),
    ("NICKEL", "NI", "28"), ("COPPER", "CU", "29"), ("ZINC", "ZN", "30"),
    ("GALLIUM", "GA", "31"), ("GERMANIUM", "GE", "32"), ("ARSENIC", "AS", "33"),
    ("SELENIUM", "SE", "34"), ("BROMINE", "BR", "35"), ("KRYPTON", "KR", "36"),
    ("RUBIDIUM", "RB", "37"), ("STRONTIUM", "SR", "38"), ("YTTRIUM", "Y", "39"),
    ("ZIRCONIUM", "ZR", "40"), ("NIOBIUM", "NB", "41"), ("MOLYBDENUM", "MO", "42"),
    ("TECHNETIUM", "TC", "43"), ("RUTHENIUM", "RU", "44"), ("RHODIUM", "RH", "45"),
    ("PALLADIUM", "PD", "46"), ("SILVER", "AG", "47"), ("CADMIUM", "CD", "48"),
    ("INDIUM", "IN", "49"), ("TIN", "SN", "50"), ("ANTIMONY", "SB", "51"),
    ("TELLURIUM", "TE", "52"), ("IODINE", "I", "53"), ("XENON", "XE", "54"),
    ("CESIUM", "CS", "55"), ("BARIUM", "BA", "56"), ("LANTHANUM", "LA", "57"),
    ("CERIUM", "CE", "58"), ("PRASEODYMIUM", "PR", "59"), ("NEODYMIUM", "ND", "60"),
    ("PROMETHIUM", "PM", "61"), ("SAMARIUM", "SM", "62"), ("EUROPIUM", "EU", "63"),
    ("GADOLINIUM", "GD", "64"), ("TERBIUM", "TB", "65"), ("DYSPROSIUM", "DY", "66"),
    ("HOLMIUM", "HO", "67"), ("ERBIUM", "ER", "68"), ("THULIUM", "TM", "69"),
    ("YTTERBIUM", "YB", "70"), ("LUTETIUM", "LU", "71"), ("HAFNIUM", "HF", "72"),
    ("TANTALUM", "TA", "73"), ("TUNGSTEN", "W", "74"), ("RHENIUM", "RE", "75"),
    ("OSMIUM", "OS", "76"), ("IRIDIUM", "IR", "77"), ("PLATINUM", "PT", "78"),
    ("GOLD", "AU", "79"), ("MERCURY", "HG", "80"), ("THALLIUM", "TL", "81"),
    ("LEAD", "PB", "82"), ("BISMUTH", "BI", "83"), ("POLONIUM", "PO", "84"),
    ("ASTATINE", "AT", "85"), ("RADON", "RN", "86"), ("FRANCIUM", "FR", "87"),
    ("RADIUM", "RA", "88"), ("ACTINIUM", "AC", "89"), ("THORIUM", "TH", "90"),
    ("PROTACTINIUM", "PA", "91"), ("URANIUM", "U", "92"), ("NEPTUNIUM", "NP", "93"),
    ("PLUTONIUM", "PU", "94"), ("AMERICIUM", "AM", "95"), ("CURIUM", "CM", "96"),
    ("BERKELIUM", "BK", "97"), ("CALIFORNIUM", "CF", "98"), ("EINSTEINIUM", "ES", "99"),
    ("FERMIUM", "FM", "100"), ("MENDELEVIUM", "MD", "101"), ("NOBELIUM", "NO", "102"),
    ("LAWRENCIUM", "LR", "103"), ("RUTHERFORDIUM", "RF", "104"), ("DUBNIUM", "DB", "105"),
    ("SEABORGIUM", "SG", "106"), ("BOHRIUM", "BH", "107"), ("HASSIUM", "HS", "108"),
    ("MEITNERIUM", "MT", "109"), ("DARMSTADTIUM", "DS", "110"), ("ROENTGENIUM", "RG", "111"),
    ("COPERNICIUM", "CN", "112"), ("NIHONIUM", "NH", "113"), ("FLEROVIUM", "FL", "114"),
    ("MOSCOVIUM", "MC", "115"), ("LIVERMORIUM", "LV", "116"), ("TENNESSINE", "TS", "117"),
    ("OGANESSON", "OG", "118"),
];

struct ExtraCardSpec {
    qid: &'static str,
    subject: &'static str,
    symbol: &'static str,
    relation: &'static str,
    value: &'static str,
    expansions: &'static [&'static str],
}

// 10 additional stable geographic/astronomical cards (including MERCURY homonym planet vs element!)
const EXTRA_CARDS_10: [ExtraCardSpec; 10] = [
    ExtraCardSpec { qid: "Q308", subject: "MERCURY", symbol: "PLANET1", relation: "ORBIT_DAYS", value: "88", expansions: &["PLANET", "INNERMOST", "SOLAR"] },
    ExtraCardSpec { qid: "Q313", subject: "VENUS", symbol: "PLANET2", relation: "ORBIT_DAYS", value: "225", expansions: &["PLANET", "MORNING", "STAR"] },
    ExtraCardSpec { qid: "Q111", subject: "MARS", symbol: "PLANET4", relation: "MOONS", value: "2", expansions: &["RED", "PLANET", "PHOBOS"] },
    ExtraCardSpec { qid: "Q319", subject: "JUPITER", symbol: "PLANET5", relation: "PLANET_ORDER", value: "5", expansions: &["GAS", "GIANT", "EUROPA"] },
    ExtraCardSpec { qid: "Q193", subject: "SATURN", symbol: "PLANET6", relation: "PLANET_ORDER", value: "6", expansions: &["RINGED", "PLANET", "TITAN"] },
    ExtraCardSpec { qid: "Q513", subject: "EVEREST", symbol: "HIMALAYA", relation: "PEAK_METRES", value: "8849", expansions: &["HIGHEST", "MOUNTAIN", "SUMMIT"] },
    ExtraCardSpec { qid: "Q39231", subject: "FUJI", symbol: "HONSHU", relation: "PEAK_METRES", value: "3776", expansions: &["JAPAN", "VOLCANO", "PEAK"] },
    ExtraCardSpec { qid: "Q3392", subject: "NILE", symbol: "AFRICA", relation: "CONTINENT", value: "AFRICA", expansions: &["LONGEST", "RIVER", "EGYPT"] },
    ExtraCardSpec { qid: "Q3783", subject: "AMAZON", symbol: "SAMERICA", relation: "CONTINENT", value: "SOUTH AMERICA", expansions: &["RAINFOREST", "RIVER", "BASIN"] },
    ExtraCardSpec { qid: "Q405", subject: "MOON", symbol: "LUNA", relation: "ORBIT_DAYS", value: "27", expansions: &["LUNAR", "SATELLITE", "TIDES"] },
];

const ELEM_EXP: &[&str] = &["ELEMENT", "ATOMIC"];
const GOLD_EXP: &[&str] = &["ELEMENT", "ATOMIC", "AURUM", "PRECIOUS", "BULLION"];
const IRON_EXP: &[&str] = &["ELEMENT", "ATOMIC", "FERRUM", "STEEL", "MAGNET"];
const SILVER_EXP: &[&str] = &["ELEMENT", "ATOMIC", "ARGENTUM", "COINAGE", "STERLING"];
const COPPER_EXP: &[&str] = &["ELEMENT", "ATOMIC", "CUPRUM", "BRONZE", "WIRE"];
const LEAD_EXP: &[&str] = &["ELEMENT", "ATOMIC", "PLUMBUM", "HEAVY", "SOLDER"];
const TIN_EXP: &[&str] = &["ELEMENT", "ATOMIC", "STANNUM", "PEWTER", "ALLOY"];
const MERCURY_ELEM_EXP: &[&str] = &["ELEMENT", "ATOMIC", "QUICKSILVER", "LIQUID", "METAL"];
const CARBON_EXP: &[&str] = &["ELEMENT", "ATOMIC", "DIAMOND", "GRAPHITE", "CHARCOAL"];
const OXYGEN_EXP: &[&str] = &["ELEMENT", "ATOMIC", "BREATHE", "AIR", "OXIDE"];

/// Build the verified 128-card CC0 offline ROM fact catalog (#146), rejecting volatile
/// relations and conflicting duplicate entity IDs fail-closed!
pub(crate) fn build_card_deck() -> Result<Vec<FactCard>, String> {
    let mut cards = Vec::with_capacity(128);
    let mut seen_qids = BTreeSet::new();
    const ELEM_QIDS: [&str; 118] = [
        "Q556","Q560","Q568","Q569","Q618","Q623","Q627","Q629","Q650","Q654",
        "Q658","Q660","Q663","Q670","Q674","Q682","Q688","Q696","Q703","Q706",
        "Q713","Q716","Q722","Q725","Q731","Q677","Q740","Q744","Q753","Q758",
        "Q861","Q867","Q871","Q876","Q879","Q888","Q938","Q941","Q949","Q1038",
        "Q1046","Q1053","Q1054","Q1086","Q1087","Q1089","Q1090","Q1091","Q1094","Q1096",
        "Q1099","Q1100","Q1103","Q1106","Q1108","Q1112","Q1801","Q1385","Q1386","Q1388",
        "Q1809","Q1819","Q1396","Q1832","Q1838","Q1843","Q1846","Q1849","Q1853","Q1855",
        "Q1857","Q1119","Q1123","Q743","Q737","Q751","Q877","Q880","Q897","Q925",
        "Q932","Q708","Q942","Q979","Q999","Q1133","Q671","Q1128","Q1121","Q1115",
        "Q1109","Q1098","Q1105","Q1102","Q1872","Q1876","Q1882","Q1888","Q1892","Q1896",
        "Q1898","Q1901","Q1905","Q1226","Q1232","Q1234","Q1249","Q1252","Q1258","Q1266",
        "Q1272","Q1278","Q1301","Q1302","Q1303","Q1304","Q1306","Q1307",
    ];
    for (idx, &(subj, sym, num)) in ELEMENTS_118.iter().enumerate() {
        let qid = ELEM_QIDS[idx];
        if !seen_qids.insert(qid) {
            return Err(format!("duplicate entity QID {qid}"));
        }
        let exp = match subj {
            "GOLD" => GOLD_EXP,
            "IRON" => IRON_EXP,
            "SILVER" => SILVER_EXP,
            "COPPER" => COPPER_EXP,
            "LEAD" => LEAD_EXP,
            "TIN" => TIN_EXP,
            "MERCURY" => MERCURY_ELEM_EXP,
            "CARBON" => CARBON_EXP,
            "OXYGEN" => OXYGEN_EXP,
            _ => ELEM_EXP,
        };
        cards.push(FactCard {
            id: idx as u8,
            qid,
            subject: subj,
            symbol: sym,
            relation: "ATOMIC_NUM",
            value: num,
            category: "ELEMENT",
            expansions: exp,
        });
    }
    for (ei, spec) in EXTRA_CARDS_10.iter().enumerate() {
        if !seen_qids.insert(spec.qid) {
            return Err(format!("duplicate entity QID {}", spec.qid));
        }
        cards.push(FactCard {
            id: (118 + ei) as u8,
            qid: spec.qid,
            subject: spec.subject,
            symbol: spec.symbol,
            relation: spec.relation,
            value: spec.value,
            category: if spec.relation == "PEAK_METRES" || spec.relation == "CONTINENT" {
                "GEOGRAPHY"
            } else {
                "ASTRONOMY"
            },
            expansions: spec.expansions,
        });
    }
    Ok(cards)
}

/// Reject volatile relations (like population/leader/price) and conflicting duplicate claims (#146).
pub(crate) fn validate_relation_stability(relation: &str) -> Result<(), String> {
    const VOLATILE: &[&str] = &["POPULATION", "PRESIDENT", "CEO", "PRICE", "WEATHER", "AGE"];
    let up = relation.to_ascii_uppercase();
    if VOLATILE.contains(&up.as_str()) {
        return Err(format!("volatile relation {up:?} rejected by #146 card builder"));
    }
    Ok(())
}

/// Canonical non-zero DJB16 hash shared between Rust `FactIndex`/`FactGuard` and 65816 `bench_fact_cards.s`.
pub(crate) fn djb16(s: &str) -> u16 {
    let mut h = 5381u16;
    for &b in s.as_bytes() {
        let c = b.to_ascii_uppercase();
        h = h.wrapping_shl(5).wrapping_add(h) ^ u16::from(c);
    }
    if h == 0 { 1 } else { h }
}

/// Tokenize a query into deduplicated non-stopword DJB16 term hashes (`<= 6` terms).
pub(crate) fn query_term_hashes(query: &str) -> Vec<u16> {
    const STOP: &[&str] = &[
        "WHAT", "IS", "THE", "OF", "A", "AN", "FOR", "IN", "ON", "WHICH", "NUMBER", "SYMBOL",
        "HAS", "HOW", "MANY", "DOES", "ARE", "ITS", "TO", "HAVE", "METAL",
    ];
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in query.split_whitespace() {
        let clean: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if clean.is_empty() || STOP.contains(&clean.as_str()) {
            continue;
        }
        let h = djb16(&clean);
        if seen.insert(h) {
            out.push(h);
            if out.len() == 6 {
                break;
            }
        }
    }
    out
}

/// Exact-DJB16 8-bit impact-ordered BM25 index + exact Fact Guard (#146).
pub(crate) struct FactIndex {
    pub cards: Vec<FactCard>,
    pub postings: BTreeMap<u16, Vec<(u8, u8)>>,      // term_hash -> [(card_id, impact_u8)] sorted desc
    pub float_weights: BTreeMap<u16, Vec<(u8, f64)>>, // exact float BM25 weights for E4 comparison
    pub guard: Vec<(u16, u16)>,                       // per-card (djb16(subject), djb16(value))
    pub min_score: u16,
    pub min_margin: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LookupResult {
    pub abstain: bool,
    pub best_id: u8,
    pub checked: bool,
    pub best_score: u16,
    pub margin: u16,
}

pub(crate) struct IndexBudget {
    pub text_bytes: usize,
    pub dir_bytes: usize,
    pub postings_bytes: usize,
    pub guard_bytes: usize,
    pub workspace_bytes: usize,
}

impl FactIndex {
    pub(crate) fn build(cards: Vec<FactCard>, with_expansion: bool) -> Self {
        let n = cards.len() as f64;
        let mut doc_terms: Vec<BTreeMap<u16, f64>> = Vec::with_capacity(cards.len());
        let mut df: BTreeMap<u16, usize> = BTreeMap::new();
        let mut guard = Vec::with_capacity(cards.len());

        for card in &cards {
            let mut tf: BTreeMap<u16, f64> = BTreeMap::new();
            *tf.entry(djb16(card.subject)).or_insert(0.0) += 4.0;
            if card.symbol.len() >= 2 {
                *tf.entry(djb16(card.symbol)).or_insert(0.0) += 3.0;
            }
            if with_expansion {
                for &exp in card.expansions {
                    // Omit ultra-high-DF boilerplate ("ELEMENT"/"ATOMIC") from posting bloat;
                    // keep discriminative expansions so postings stay compact and fast on 65816!
                    if exp == "ELEMENT" || exp == "ATOMIC" {
                        continue;
                    }
                    *tf.entry(djb16(exp)).or_insert(0.0) += 2.5;
                }
            }
            for &th in tf.keys() {
                *df.entry(th).or_insert(0) += 1;
            }
            guard.push((djb16(card.subject), djb16(card.value)));
            doc_terms.push(tf);
        }

        let avgdl = doc_terms.iter().map(|m| m.len() as f64).sum::<f64>() / n.max(1.0);
        let k1 = 1.2f64;
        let b_param = 0.75f64;

        let mut float_weights: BTreeMap<u16, Vec<(u8, f64)>> = BTreeMap::new();
        let mut max_f = 0.0f64;
        for (cid, tf_map) in doc_terms.iter().enumerate() {
            let dl = tf_map.len() as f64;
            for (&th, &tf) in tf_map {
                let d = df[&th] as f64;
                let idf = ((n - d + 0.5) / (d + 0.5) + 1.0).ln();
                let score = idf * (tf * (k1 + 1.0)) / (tf + k1 * (1.0 - b_param + b_param * dl / avgdl));
                if score > max_f {
                    max_f = score;
                }
                float_weights.entry(th).or_default().push((cid as u8, score));
            }
        }
        let scale = if max_f > 0.0 { 250.0 / max_f } else { 1.0 };
        let mut postings: BTreeMap<u16, Vec<(u8, u8)>> = BTreeMap::new();
        for (&th, flist) in &mut float_weights {
            flist.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let mut list: Vec<(u8, u8)> = flist
                .iter()
                .map(|&(cid, sc)| (cid, (sc * scale).round().clamp(1.0, 255.0) as u8))
                .collect();
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            postings.insert(th, list);
        }

        Self {
            cards,
            postings,
            float_weights,
            guard,
            min_score: 90,
            min_margin: 25,
        }
    }

    pub(crate) fn budget(&self) -> IndexBudget {
        let text_bytes: usize = self
            .cards
            .iter()
            .map(|c| c.subject.len() + c.symbol.len() + c.relation.len() + c.value.len() + 4)
            .sum();
        let postings_bytes: usize = self.postings.values().map(|v| v.len() * 2).sum();
        IndexBudget {
            text_bytes,
            dir_bytes: DIR_SLOTS * 8,
            postings_bytes,
            guard_bytes: self.cards.len() * 4,
            // Declared: one u16 score per card. Arithmetic, not a measurement.
            workspace_bytes: self.cards.len() * 2,
        }
    }

    pub(crate) fn query_int(
        &self,
        terms: &[u16],
        claim: Option<(u16, u16)>,
    ) -> LookupResult {
        let mut scores = vec![0u16; self.cards.len()];
        for &th in terms {
            if let Some(list) = self.postings.get(&th) {
                for &(cid, imp) in list {
                    scores[usize::from(cid)] = scores[usize::from(cid)].wrapping_add(u16::from(imp));
                }
            }
        }
        let (mut best_id, mut best_sc, mut sec_sc) = (0u8, 0u16, 0u16);
        for (cid, &sc) in scores.iter().enumerate() {
            if sc > best_sc {
                sec_sc = best_sc;
                best_sc = sc;
                best_id = cid as u8;
            } else if sc >= sec_sc {
                sec_sc = sc;
            }
        }
        let margin = best_sc.saturating_sub(sec_sc);
        let abstain = best_sc < self.min_score || margin < self.min_margin;
        let checked = if !abstain {
            if let Some((sh, vh)) = claim {
                sh != 0 && self.guard[usize::from(best_id)] == (sh, vh)
            } else {
                false
            }
        } else {
            false
        };
        LookupResult {
            abstain,
            best_id,
            checked,
            best_score: best_sc,
            margin,
        }
    }

    pub(crate) fn query_float_top1(&self, terms: &[u16]) -> Option<u8> {
        let mut scores = vec![0.0f64; self.cards.len()];
        for &th in terms {
            if let Some(list) = self.float_weights.get(&th) {
                for &(cid, sc) in list {
                    scores[usize::from(cid)] += sc;
                }
            }
        }
        let (best_id, &best_sc) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(&a.0)))?;
        if best_sc <= 0.0 {
            return None;
        }
        Some(best_id as u8)
    }

    /// Verify exact `(subject, value)` claim directly against the card catalog (#146/#162/#170).
    pub(crate) fn verify_fact(&self, subject: &str, value: &str) -> Option<u8> {
        let sh = djb16(subject);
        let vh = djb16(value);
        for (cid, &pair) in self.guard.iter().enumerate() {
            if pair == (sh, vh) {
                return Some(cid as u8);
            }
        }
        None
    }

    pub(crate) fn pack_bank1(&self, num_queries: u16) -> Result<Vec<u8>, String> {
        if self.postings.len() >= DIR_SLOTS - 16 {
            return Err(format!(
                "fact-cards term count {} exceeds 512-slot directory ceiling",
                self.postings.len()
            ));
        }
        // $8000..$800F header, $8010..$900F TERM_DIR[512]*8B, $9010..$920F FACT_GUARD[128]*4B, $9210.. POSTINGS
        let mut out = vec![0u8; 0x1210];
        out[0..8].copy_from_slice(b"T4SFC01\0");
        out[8..10].copy_from_slice(&(self.cards.len() as u16).to_le_bytes());
        out[10..12].copy_from_slice(&num_queries.to_le_bytes());
        out[12..14].copy_from_slice(&self.min_score.to_le_bytes());
        out[14..16].copy_from_slice(&self.min_margin.to_le_bytes());

        // FACT_GUARD at $9010..$920F (offset 0x1010)
        for (cid, &(sh, vh)) in self.guard.iter().enumerate() {
            let off = 0x1010 + cid * 4;
            out[off..off + 2].copy_from_slice(&sh.to_le_bytes());
            out[off + 2..off + 4].copy_from_slice(&vh.to_le_bytes());
        }

        // Open-addressing insert into TERM_DIR[512] and append postings from 0x1210
        for (&th, list) in &self.postings {
            let mut slot = usize::from((th ^ (th >> 8)) & 0x01ff);
            loop {
                let doff = 0x0010 + slot * 8;
                let existing = u16::from_le_bytes([out[doff], out[doff + 1]]);
                if existing == 0 {
                    let p_off = out.len() as u16;
                    let p_cnt = list.len().min(255) as u8;
                    out[doff..doff + 2].copy_from_slice(&th.to_le_bytes());
                    out[doff + 2..doff + 4].copy_from_slice(&p_off.to_le_bytes());
                    out[doff + 4] = p_cnt;
                    for &(cid, imp) in list.iter().take(255) {
                        out.push(cid);
                        out.push(imp);
                    }
                    break;
                }
                slot = (slot + 1) & 0x01ff;
            }
        }
        if out.len() > 16_384 {
            return Err(format!("fact-cards bank1 {} B exceeds 16 KiB", out.len()));
        }
        Ok(out)
    }
}

/// Authored retrieval fixture and X7 (abstention and 0 stamped falsehoods). This is not the
/// playbook E4: the ten expanded questions are written from the expansion terms indexed for
/// their own cards, so the raw to expanded lift is by construction.
pub(crate) fn run_e4_x7_eval(cards: &[FactCard]) -> Result<String, String> {
    let idx_raw = FactIndex::build(cards.to_vec(), false);
    let idx_exp = FactIndex::build(cards.to_vec(), true);

    // 20 in-store owner-written questions (10 direct + 10 synonym/expanded paraphrases)
    let in_store: [(&str, &str); 20] = [
        ("WHAT IS THE ATOMIC NUMBER OF GOLD", "GOLD"),
        ("WHAT IS THE ATOMIC NUMBER OF IRON", "IRON"),
        ("WHAT IS THE ATOMIC NUMBER OF SILVER", "SILVER"),
        ("WHAT IS THE ATOMIC NUMBER OF COPPER", "COPPER"),
        ("WHAT IS THE ATOMIC NUMBER OF CARBON", "CARBON"),
        ("WHAT IS THE ATOMIC NUMBER OF OXYGEN", "OXYGEN"),
        ("WHAT IS THE PEAK METRES OF EVEREST", "EVEREST"),
        ("WHAT IS THE PEAK METRES OF FUJI", "FUJI"),
        ("WHAT CONTINENT HAS THE NILE", "NILE"),
        ("HOW MANY MOONS DOES MARS HAVE", "MARS"),
        // 10 questions written from the expansion terms indexed for their own cards.
        ("WHICH PRECIOUS BULLION IS AURUM", "GOLD"),
        ("WHICH MAGNET STEEL METAL IS FERRUM", "IRON"),
        ("WHICH COINAGE STERLING IS ARGENTUM", "SILVER"),
        ("WHICH BRONZE WIRE METAL IS CUPRUM", "COPPER"),
        ("WHICH HEAVY SOLDER METAL IS PLUMBUM", "LEAD"),
        ("WHICH PEWTER ALLOY IS STANNUM", "TIN"),
        ("WHICH LIQUID QUICKSILVER", "MERCURY"),
        ("WHICH DIAMOND GRAPHITE CHARCOAL", "CARBON"),
        ("WHICH RINGED PLANET HAS TITAN", "SATURN"),
        ("WHICH INNERMOST SOLAR PLANET", "MERCURY"),
    ];
    let mut raw_hits = 0usize;
    let mut exp_int_hits = 0usize;
    let mut exp_flt_hits = 0usize;
    for &(q, want_subj) in &in_store {
        let ths = query_term_hashes(q);
        let r_raw = idx_raw.query_int(&ths, None);
        if !r_raw.abstain && cards[usize::from(r_raw.best_id)].subject == want_subj {
            raw_hits += 1;
        }
        let r_exp = idx_exp.query_int(&ths, None);
        if !r_exp.abstain && cards[usize::from(r_exp.best_id)].subject == want_subj {
            exp_int_hits += 1;
        }
        if let Some(f_id) = idx_exp.query_float_top1(&ths)
            && cards[usize::from(f_id)].subject == want_subj
        {
            exp_flt_hits += 1;
        }
    }
    // Check E4 thresholds: quantized top-1 within 1 pt of float BM25, expansion adds >= +5 pts, top-1 >= 60%!
    let int_pct = (exp_int_hits * 100) / in_store.len();
    let flt_pct = (exp_flt_hits * 100) / in_store.len();
    let raw_pct = (raw_hits * 100) / in_store.len();
    if int_pct < 60 || int_pct.abs_diff(flt_pct) > 1 || int_pct < raw_pct + 20 {
        return Err(format!(
            "E4 gate failed: raw={raw_pct}% exp_int={int_pct}% exp_flt={flt_pct}%"
        ));
    }

    // 10 out-of-store + ambiguous homonym ("MERCURY" alone matches both element 80 & planet!)
    let out_of_store = [
        "MERCURY", // exact homonym! Both element & planet score close -> margin < min_margin -> MUST abstain!
        "UNICORN HABITAT",
        "ATLANTIS CAPITAL",
        "KRYPTONITE MASS",
        "MITHRIL MELTING",
        "WESTEROS RIVER",
        "GOTHAM MAYOR",
        "ZORB QUUX",
        "DRAGONFLY VOLTAGE",
        "TARDIS ENGINE",
    ];
    let mut oos_abstained = 0usize;
    for &q in &out_of_store {
        let ths = query_term_hashes(q);
        if idx_exp.query_int(&ths, None).abstain {
            oos_abstained += 1;
        }
    }
    if oos_abstained < 9 {
        return Err(format!("X7 out-of-store/homonym abstention {oos_abstained}/10 < 90%"));
    }

    // Counterfactual swapped-fact guard check: 0 stamped falsehoods!
    let swapped_falsehoods = [
        ("GOLD", "47"),
        ("SILVER", "79"),
        ("IRON", "29"),
        ("EVEREST", "3776"),
        ("MARS", "88"),
    ];
    let mut stamped_false = 0usize;
    for &(subj, wrong_val) in &swapped_falsehoods {
        let ths = query_term_hashes(subj);
        let res = idx_exp.query_int(&ths, Some((djb16(subj), djb16(wrong_val))));
        if res.checked {
            stamped_false += 1;
        }
    }
    if stamped_false != 0 {
        return Err(format!("Fact Guard stamped {stamped_false} falsehoods!"));
    }

    let b = idx_exp.budget();
    Ok(format!(
        "authored fixture, not the playbook E4 (10 of 20 queries reuse the expansion terms indexed for their own cards, so the lift is by construction): raw={raw_pct}%->exp={int_pct}% (flt={flt_pct}%) | X7 authored out-of-store list oos_abstain={oos_abstained}/10 stamped_false=0/5 | budget text={}B dir={}B post={}B guard={}B ws={}B (ws is 2 B per card by arithmetic, not measured)",
        b.text_bytes, b.dir_bytes, b.postings_bytes, b.guard_bytes, b.workspace_bytes
    ))
}

/// Host verb `cards` (#146): builds and audits the 128-card CC0 deck + E4/X7 metrics.
pub(crate) fn run_cards_builder() -> Result<String, String> {
    validate_relation_stability("ATOMIC_NUM")?;
    if validate_relation_stability("POPULATION").is_ok() {
        return Err("volatile relation POPULATION was not rejected".into());
    }
    let cards = build_card_deck()?;
    let metrics = run_e4_x7_eval(&cards)?;
    Ok(format!(
        "cards {} ({} CC0 cards, snapshot {}, license {}) OK: {metrics}",
        cards.len(),
        cards.len(),
        SNAPSHOT_DATE,
        CARD_LICENSE
    ))
}

/// Dual-core check `fact-cards-check --core <libretro.so>` (#146):
/// verifies 128-card CC0 deck, E4/X7 metrics, and 12 native 65816 ROM BM25 + Fact Guard
/// queries at T0 on both Snes9x 1.63 and Mesen-S!
/// The diagnostic cartridge with the packed index and the 12 queries
/// installed, and the 12 results the Rust index expects from it.
fn build_diag_rom(repo: &Path, idx: &FactIndex) -> Result<(Vec<u8>, Vec<LookupResult>), String> {
    // 12 diagnostic 65816 queries: in-store direct, synonym expansion, homonym abstain,
    // out-of-store abstain, true CHECKED claims, and counterfactual swapped falsehoods!
    let queries: [(&str, Option<(&str, &str)>); 12] = [
        ("GOLD", Some(("GOLD", "79"))),                        // 0: in-store + CHECKED=1
        ("GOLD", Some(("GOLD", "47"))),                        // 1: in-store + swapped falsehood -> CHECKED=0!
        ("SILVER", Some(("SILVER", "47"))),                    // 2: in-store + CHECKED=1
        ("SILVER", Some(("SILVER", "79"))),                    // 3: swapped falsehood -> CHECKED=0!
        ("AURUM BULLION PRECIOUS", Some(("GOLD", "79"))),      // 4: expanded query -> GOLD CHECKED=1
        ("FERRUM MAGNET STEEL", Some(("IRON", "26"))),         // 5: expanded query -> IRON CHECKED=1
        ("EVEREST SUMMIT", Some(("EVEREST", "8849"))),         // 6: geography -> CHECKED=1
        ("EVEREST SUMMIT", Some(("EVEREST", "3776"))),         // 7: geography falsehood -> CHECKED=0!
        ("MERCURY", Some(("MERCURY", "80"))),                  // 8: ambiguous homonym -> ABSTAIN=1, CHECKED=0!
        ("MERCURY QUICKSILVER LIQUID", Some(("MERCURY", "80"))), // 9: disambiguated -> element 80 CHECKED=1!
        ("MERCURY INNERMOST PLANET", Some(("MERCURY", "88"))), // 10: disambiguated -> planet 88 CHECKED=1!
        ("ATLANTIS CAPITAL", Some(("ATLANTIS", "1"))),         // 11: out-of-store -> ABSTAIN=1, CHECKED=0!
    ];

    let bank1 = idx.pack_bank1(queries.len() as u16)?;
    let mut bank2 = vec![0u8; 2000];
    let mut want = Vec::with_capacity(queries.len());
    for (qi, &(qtext, claim)) in queries.iter().enumerate() {
        let ths = query_term_hashes(qtext);
        let c_hashes = claim.map(|(s, v)| (djb16(s), djb16(v)));
        want.push(idx.query_int(&ths, c_hashes));
        let base = qi * 32;
        bank2[base..base + 2].copy_from_slice(&(ths.len() as u16).to_le_bytes());
        for (ti, &th) in ths.iter().enumerate() {
            let off = base + 2 + ti * 2;
            bank2[off..off + 2].copy_from_slice(&th.to_le_bytes());
        }
        if let Some((sh, vh)) = c_hashes {
            bank2[base + 16..base + 18].copy_from_slice(&sh.to_le_bytes());
            bank2[base + 18..base + 20].copy_from_slice(&vh.to_le_bytes());
        }
    }

    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_fact_cards.s",
        &[],
        INDEX_MARKER,
        None,
        "cfg/lorom256.cfg",
    )?;
    let i_at = rom
        .windows(INDEX_MARKER.len())
        .position(|w| w == INDEX_MARKER)
        .ok_or("missing T4S-FACT-CARDS-INDEX marker")?;
    rom[i_at..i_at + bank1.len()].copy_from_slice(&bank1);
    let q_at = rom
        .windows(QUERIES_MARKER.len())
        .position(|w| w == QUERIES_MARKER)
        .ok_or("missing T4S-FACT-CARDS-QUERIES marker")?;
    rom[q_at..q_at + bank2.len()].copy_from_slice(&bank2);
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, want))
}

/// Labelled SHA-256 digest of the cartridge `fact-cards-check` replays.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let idx = FactIndex::build(build_card_deck()?, true);
    let (rom, _) = build_diag_rom(repo, &idx)?;
    Ok(vec![("bench_fact_cards".to_string(), sfc::sha256_hex(&rom))])
}

pub(crate) fn check(repo: &Path, args: &[String]) -> Result<String, String> {
    let core =
        flag_path(args, "--core").ok_or("fact-cards-check requires --core <libretro.so>")?;
    let cards = build_card_deck()?;
    let metrics = run_e4_x7_eval(&cards)?;
    let idx = FactIndex::build(cards, true);
    let (rom, want) = build_diag_rom(repo, &idx)?;

    let run = emu::drive(&core, &rom, Some((0x0200, 1)), 20, false, None)?;
    let w = run.wram_prefix(0x0380)?;
    if u16::from_le_bytes([w[0x01b0], w[0x01b1]]) != CANARY_VAL {
        return Err("bench_fact_cards stack canary corrupted".into());
    }
    for (qi, &want_r) in want.iter().enumerate() {
        let base = 0x0300 + qi * 8;
        let got = LookupResult {
            abstain: w[base] != 0,
            best_id: w[base + 1],
            checked: w[base + 2] != 0,
            best_score: u16::from_le_bytes([w[base + 4], w[base + 5]]),
            margin: u16::from_le_bytes([w[base + 6], w[base + 7]]),
        };
        if got != want_r {
            return Err(format!("fact-cards query {qi} mismatch: got {got:?} vs want {want_r:?}"));
        }
    }
    if !want[0].checked
        || want[1].checked
        || !want[8].abstain
        || !want[9].checked
        || !want[10].checked
        || !want[11].abstain
    {
        return Err(format!("fact-cards semantic invariants failed: {want:?}"));
    }

    Ok(format!(
        "fact-cards-check {} OK (128 CC0 cards, 12/12 65816 BM25+Guard T0 exact, homonym/OOS abstained, 0 stamped falsehoods | {metrics})",
        &sfc::sha256_hex(&rom)[..12]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fact_cards_builder_e4_x7_and_homonym_abstention_pass() {
        let msg = run_cards_builder().unwrap();
        assert!(msg.contains("stamped_false=0/5"));
    }
}
