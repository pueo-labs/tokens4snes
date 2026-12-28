//! Lineage tool choice on the host integer reference.
//!
//! Each station phrase has its own first content token. The encoder inserts
//! one leading space, so the dispatch token is the next id. The chooser reads
//! that token's classifier logit. A gap of at least half a nat, 256 at Q6.9,
//! keeps the higher token. A smaller gap scores the whole phrase under Q6.9
//! log-likelihood, which is what Tokens4NES does for every phrase. The tuner
//! raises the gap only until 95 percent of the scripted points agree.
//! Observations are fixed strings from the tool table, not from the model.
//! The encoder's leading space belongs to the whole step. The observation is
//! the tokens added after the phrase, and that count is 1 to 6. tok512 splits
//! " wrote" and " went" onto the same piece, and it splits " heard" and
//! " slept" into fragments. Those fragments do not name the tool. The phrases
//! that pass the distinct-token check are the whole-word verbs saw, said,
//! had, play, and want, each followed by the frame " the end." This is
//! stories260K only. The flagship mode and MODEL ON versus MODEL OFF are not
//! in this check.

use std::path::Path;
use std::time::Instant;

use crate::convert::convert_stock;
use crate::ref_model::{IntTransformer, MAX_POS, Q_QK, Tokenizer, softmax_f64};

/// Half a nat at Q6.9. The issue's "32 in Q6" is the same fraction in a
/// coarser format. Classifier logits in this reference are Q6.9.
pub const HALF_NAT_Q9: i32 = 1 << (Q_QK - 1);
pub const OBSERVATION_CAP: usize = 6;
pub const POINT_COUNT: usize = 200;
pub const TOOL_COUNT: usize = 5;
/// The WANT phrase. Its observation is the loop's done mark.
pub const DONE_TOOL: usize = 4;

struct Tool {
    name: &'static str,
    phrase: &'static str,
    observation: &'static str,
}

const TOOLS: [Tool; 5] = [
    Tool {
        name: "SEE",
        phrase: " saw the end.",
        observation: " On.",
    },
    Tool {
        name: "SAY",
        phrase: " said the end.",
        observation: " Yes.",
    },
    Tool {
        name: "HOLD",
        phrase: " had the end.",
        observation: " Set.",
    },
    Tool {
        name: "PLAY",
        phrase: " play the end.",
        observation: " Safe.",
    },
    Tool {
        name: "WANT",
        phrase: " want the end.",
        observation: " Done.",
    },
];

/// One cue group per tool, in the same order. The prefix is the cue, then a
/// name, so each station phrase can continue the sentence.
const CUES: [&[&str]; 5] = [
    &[
        "By the lamp,",
        "Near the lamp,",
        "In the light,",
        "At the light,",
        "After the lamp,",
        "When the light,",
        "With the lamp,",
        "From the lamp,",
    ],
    &[
        "By the word,",
        "Near a word,",
        "At the talk,",
        "After the talk,",
        "When they talked,",
        "As they talked,",
        "From the talk,",
        "With a word,",
    ],
    &[
        "With a bag,",
        "By the bag,",
        "Near the bag,",
        "At the bag,",
        "After the bag,",
        "When the bag,",
        "From the bag,",
        "Holding still,",
    ],
    &[
        "At the game,",
        "Near the game,",
        "By the game,",
        "In the game,",
        "After the game,",
        "When the game,",
        "With the game,",
        "From the game,",
    ],
    &[
        "At bedtime,",
        "Near the bed,",
        "By the bed,",
        "In the bed,",
        "After bedtime,",
        "Toward the bed,",
        "With the bed,",
        "From the bed,",
    ],
];

const NAMES: [&str; 5] = [" Tom", " Lily", " Tim", " she", " he"];

struct Point {
    gap: i32,
    first: usize,
    phrase: usize,
    cue: usize,
    phrase_ns: u128,
}

pub struct ToolReceipt {
    pub points: usize,
    pub gap_q9: i32,
    pub safe_gap_q9: i32,
    pub first_agree: usize,
    pub half_agree: usize,
    pub half_fallbacks: usize,
    pub hybrid_agree: usize,
    pub fallbacks: usize,
    pub cue_hits: usize,
    pub phrase_winners: [usize; 5],
    pub dispatch: [usize; 5],
    pub phrase_ns_per: u128,
    pub first_ns_per: u128,
}

pub fn check() -> Result<String, String> {
    let n = scripted_len()?;
    if n != POINT_COUNT {
        return Err(format!("scripted points are {n}, expected {POINT_COUNT}"));
    }
    let mut seen = Vec::with_capacity(n);
    for i in 0..n {
        let text = scripted_prefix(i)?;
        if text.is_empty() || seen.contains(&text) {
            return Err(format!("scripted prefix {i} is empty or repeated"));
        }
        seen.push(text);
    }
    if TOOLS.len() != TOOL_COUNT || DONE_TOOL + 1 != TOOL_COUNT {
        return Err("tool count and the done tool drifted".to_string());
    }
    if HALF_NAT_Q9 != 256 {
        return Err(format!("half a nat at Q6.9 is {HALF_NAT_Q9}, expected 256"));
    }
    if (i64::from(HALF_NAT_Q9) * 2) != i64::from(1_i32 << Q_QK) {
        return Err("half a nat is not half of one nat at Q6.9".to_string());
    }
    let mut logits = vec![0_i16; 8];
    logits[3] = 1000;
    logits[5] = 100;
    let (best, gap) = rank_dispatch(&logits, &[3, 5, 1])?;
    if best != 0 || gap != 900 {
        return Err(format!("wide gap picked {best} by {gap}"));
    }
    if gap < HALF_NAT_Q9 {
        return Err("a 900-unit gap fell through to phrase scoring".to_string());
    }
    logits[3] = 40;
    logits[5] = 20;
    let (best, gap) = rank_dispatch(&logits, &[3, 5, 1])?;
    if best != 0 || gap != 20 || gap >= HALF_NAT_Q9 {
        return Err(format!("narrow gap picked {best} by {gap}"));
    }
    if require_distinct(&[4, 4, 7]).is_ok() {
        return Err("shared dispatch token was accepted".to_string());
    }
    if require_distinct(&[4, 5, 7]).is_err() {
        return Err("distinct dispatch tokens were rejected".to_string());
    }
    if observation_len_ok(0) || observation_len_ok(7) || !observation_len_ok(6) {
        return Err("observation cap is not 1 to 6".to_string());
    }
    if best_index(&[-1.0, -0.2, -0.5])? != 1 {
        return Err("phrase score kept the wrong tool".to_string());
    }
    if best_index(&[-0.2, -0.2, -0.5])? != 0 {
        return Err("an equal phrase score did not keep the earlier tool".to_string());
    }
    let mut rows = vec![(0, true); POINT_COUNT];
    if choose_gap(&rows) != HALF_NAT_Q9 {
        return Err("agreement at half a nat raised the gap".to_string());
    }
    for row in rows.iter_mut().take(11) {
        *row = (1000, false);
    }
    if choose_gap(&rows) != 1001 {
        return Err(format!(
            "eleven high-gap misses tuned to {}",
            choose_gap(&rows)
        ));
    }
    let mut boundary = vec![(0, true); POINT_COUNT];
    for row in boundary.iter_mut().take(10) {
        *row = (5000, false);
    }
    if choose_gap(&boundary) != HALF_NAT_Q9 {
        return Err("exactly 95 percent raised the gap".to_string());
    }
    if safe_gap(&[(0, true); 4]) != HALF_NAT_Q9 {
        return Err("a clean set raised the safe gap".to_string());
    }
    if safe_gap(&[(1000, false), (10, false)]) != 1001 {
        return Err("the safe gap did not clear the trusted miss".to_string());
    }
    Ok(format!(
        "tools-check: {POINT_COUNT} scripted prefixes, {} phrases. Half a nat is {HALF_NAT_Q9} at Q6.9. A gap of at least that keeps the higher first token. A smaller gap scores the whole phrase. The tuner raises the gap only until 95 percent of points agree. An observation is 1 to {OBSERVATION_CAP} tokens. This is not the 200-point receipt. The flagship mode and MODEL ON versus MODEL OFF are not in this check.",
        TOOLS.len()
    ))
}

pub fn measure(model_path: &Path, tok_path: &Path) -> Result<ToolReceipt, String> {
    let temp = crate::scratch::Scratch::new("tools")?;
    convert_stock(model_path, tok_path, temp.path(), false, false)?;
    score_points(temp.path(), tok_path)
}

pub fn format_receipt(r: &ToolReceipt) -> String {
    let phrase_ms = (r.phrase_ns_per as f64) / 1_000_000.0;
    let first_ms = (r.first_ns_per as f64) / 1_000_000.0;
    let phrase_s = (r.phrase_ns_per as f64) / 1_000_000_000.0;
    let first_s = (r.first_ns_per as f64) / 1_000_000_000.0;
    let mut winners = String::new();
    for (i, tool) in TOOLS.iter().enumerate() {
        if i > 0 {
            winners.push(' ');
        }
        winners.push_str(&format!("{} {}", tool.name, r.phrase_winners[i]));
    }
    let mut dispatch = String::new();
    for (i, id) in r.dispatch.iter().enumerate() {
        if i > 0 {
            dispatch.push(' ');
        }
        dispatch.push_str(&format!("{id}"));
    }
    format!(
        "tools: lineage, {} scripted points, {} phrases. Dispatch tokens {dispatch}. Half a nat is {HALF_NAT_Q9} at Q6.9. First-token alone agrees on {}/{}. At half a nat, {}/{} agree ({} fallbacks). The 95 percent gap is {}. That leaves {} first-token decisions, with {} matching the phrase. Overall agreement is {}/{} ({} fallbacks). The gap that trusts no miss is {}. Phrase winners {winners}. The scripted cue matches the phrase winner on {}/{}. That cue is the prefix group, not a graded label. Phrase scoring is {phrase_ms:.3} ms per decision ({phrase_s:.6} s). First-token scoring at the 95 percent gap, including the measured phrase time on each fallback, is {first_ms:.3} ms per decision ({first_s:.6} s). Host integer reference, not a console time. The flagship mode is not in this receipt. MODEL ON versus MODEL OFF is not in this receipt.",
        r.points,
        TOOLS.len(),
        r.first_agree,
        r.points,
        r.half_agree,
        r.points,
        r.half_fallbacks,
        r.gap_q9,
        r.points - r.fallbacks,
        r.hybrid_agree - r.fallbacks,
        r.hybrid_agree,
        r.points,
        r.fallbacks,
        r.safe_gap_q9,
        r.cue_hits,
        r.points
    )
}

fn score_points(tables: &Path, tok_path: &Path) -> Result<ToolReceipt, String> {
    let tok = Tokenizer::load(tok_path)?;
    let dispatch = dispatch_rows(&tok)?;
    let mut phrases = Vec::with_capacity(TOOLS.len());
    for tool in &TOOLS {
        let ids = tok.encode(tool.phrase, false, false);
        let both = tok.encode(
            &format!("{}{}", tool.phrase, tool.observation),
            false,
            false,
        );
        let added = both.len().saturating_sub(ids.len());
        if !observation_len_ok(added) {
            return Err(format!(
                "{} observation adds {added} tokens; the cap is 1 to {OBSERVATION_CAP}",
                tool.name
            ));
        }
        phrases.push(ids);
    }
    let n = scripted_len()?;
    if n != POINT_COUNT {
        return Err(format!("scripted points are {n}, expected {POINT_COUNT}"));
    }
    let mut model = IntTransformer::load(tables)?;
    let mut rows = Vec::with_capacity(n);
    let mut phrase_ns = 0_u128;
    let mut rank_ns = 0_u128;
    for index in 0..n {
        let text = scripted_prefix(index)?;
        let ids = tok.encode(&text, true, false);
        let (logits, pos) = prefill(&mut model, &ids)?;
        let snap = model.snapshot_kv();
        let t0 = Instant::now();
        let phrase = best_phrase(&mut model, &snap, &logits, &phrases, pos)?;
        let pns = t0.elapsed().as_nanos();
        phrase_ns += pns;
        let t1 = Instant::now();
        let (first, gap) = rank_dispatch(&logits, &dispatch)?;
        rank_ns += t1.elapsed().as_nanos();
        rows.push(Point {
            gap,
            first,
            phrase,
            cue: index / (CUES[0].len() * NAMES.len()),
            phrase_ns: pns,
        });
    }
    let gap_rows: Vec<(i32, bool)> = rows.iter().map(|p| (p.gap, p.first == p.phrase)).collect();
    let gap_q9 = choose_gap(&gap_rows);
    let safe_gap_q9 = safe_gap(&gap_rows);
    let mut first_agree = 0_usize;
    let mut half_agree = 0_usize;
    let mut half_fallbacks = 0_usize;
    let mut hybrid_agree = 0_usize;
    let mut fallbacks = 0_usize;
    let mut cue_hits = 0_usize;
    let mut phrase_winners = [0_usize; 5];
    let mut first_ns = rank_ns;
    for row in &rows {
        if row.first == row.phrase {
            first_agree += 1;
        }
        if row.phrase == row.cue {
            cue_hits += 1;
        }
        phrase_winners[row.phrase] += 1;
        if row.gap < HALF_NAT_Q9 {
            half_fallbacks += 1;
            half_agree += 1;
        } else if row.first == row.phrase {
            half_agree += 1;
        }
        if row.gap < gap_q9 {
            fallbacks += 1;
            hybrid_agree += 1;
            first_ns += row.phrase_ns;
        } else if row.first == row.phrase {
            hybrid_agree += 1;
        }
    }
    Ok(ToolReceipt {
        points: n,
        gap_q9,
        safe_gap_q9,
        first_agree,
        half_agree,
        half_fallbacks,
        hybrid_agree,
        fallbacks,
        cue_hits,
        phrase_winners,
        dispatch,
        phrase_ns_per: phrase_ns / (n as u128),
        first_ns_per: first_ns / (n as u128),
    })
}

pub(crate) fn prefill(model: &mut IntTransformer, ids: &[usize]) -> Result<(Vec<i16>, usize), String> {
    prefill_with_rows(model, ids, None)
}

fn prefill_with_rows(model: &mut IntTransformer, ids: &[usize], rows: Option<&[usize]>) -> Result<(Vec<i16>, usize), String> {
    if ids.is_empty() {
        return Err("empty prefix".to_string());
    }
    if ids.len() >= MAX_POS {
        return Err("prefix fills the 256 cap".to_string());
    }
    model.reset_cache();
    let last = ids.len() - 1;
    let mut logits = Vec::new();
    for (pos, &id) in ids.iter().enumerate() {
        if pos == last {
            logits = match rows {
                Some(selected) => model.forward_rows(id, pos, selected)?,
                None => model.forward(id, pos),
            };
        } else {
            let _ = model.forward_skip_logits(id, pos);
        }
    }
    Ok((logits, ids.len()))
}

fn best_phrase(
    model: &mut IntTransformer,
    snap: &crate::ref_model::KvSnapshot,
    base_logits: &[i16],
    phrases: &[Vec<usize>],
    pos: usize,
) -> Result<usize, String> {
    let mut scores = Vec::with_capacity(phrases.len());
    for ids in phrases {
        scores.push(mean_logp(model, snap, base_logits, ids, pos)?);
    }
    best_index(&scores)
}

pub(crate) fn mean_logp(
    model: &mut IntTransformer,
    snap: &crate::ref_model::KvSnapshot,
    base_logits: &[i16],
    ids: &[usize],
    mut pos: usize,
) -> Result<f64, String> {
    if ids.is_empty() {
        return Err("empty phrase".to_string());
    }
    if pos > MAX_POS || ids.len() - 1 > MAX_POS - pos {
        return Err("phrase crosses the 256 cap".into());
    }
    if base_logits.len() != model.emb.n_out || ids.iter().any(|&id| id >= model.emb.n_out) {
        return Err("phrase or initial logits are outside the model vocabulary".into());
    }
    model.restore_kv(snap)?;
    let mut logits = base_logits.to_vec();
    let mut sum = 0.0_f64;
    for (i, &tid) in ids.iter().enumerate() {
        sum += token_logp(&logits, tid)?;
        if i + 1 < ids.len() {
            logits = model.forward(tid, pos);
            pos += 1;
        }
    }
    model.restore_kv(snap)?;
    Ok(sum / (ids.len() as f64))
}

pub(crate) fn token_logp(logits: &[i16], tid: usize) -> Result<f64, String> {
    if tid >= logits.len() {
        return Err(format!("token {tid} is outside the logit vector"));
    }
    let scale = f64::from(1_i32 << Q_QK);
    let nats: Vec<f64> = logits.iter().map(|&v| f64::from(v) / scale).collect();
    let probs = softmax_f64(&nats);
    Ok(probs[tid].max(1e-12).ln())
}

pub(crate) fn observation_ids(tok: &Tokenizer) -> [Vec<usize>; TOOL_COUNT] {
    TOOLS.map(|tool| tok.encode(tool.observation, false, false))
}

pub(crate) fn phrase_ids(tok: &Tokenizer) -> [Vec<usize>; TOOL_COUNT] {
    TOOLS.map(|tool| tok.encode(tool.phrase, false, false))
}

pub(crate) fn dispatch_rows(tok: &Tokenizer) -> Result<[usize; TOOL_COUNT], String> {
    let space = space_id(tok)?;
    let mut rows = [0; TOOL_COUNT];
    for (row, tool) in rows.iter_mut().zip(&TOOLS) {
        *row = dispatch_id(&tok.encode(tool.phrase, false, false), space)?;
    }
    require_distinct(&rows)?;
    Ok(rows)
}

pub(crate) fn tool_name(index: usize) -> &'static str {
    TOOLS[index].name
}

pub(crate) fn rank_dispatch(logits: &[i16], dispatch: &[usize]) -> Result<(usize, i32), String> {
    if dispatch.len() < 2 {
        return Err("need two tools".to_string());
    }
    let mut scored = Vec::with_capacity(dispatch.len());
    for (i, &id) in dispatch.iter().enumerate() {
        if id >= logits.len() {
            return Err(format!("dispatch token {id} is outside the logit vector"));
        }
        scored.push((i32::from(logits[id]), i));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok((scored[0].1, scored[0].0 - scored[1].0))
}

/// `rows` are `(gap, first token already matches the phrase)`. The floor is
/// half a nat. A higher gap is the smallest one that still leaves at most
/// 5 percent of points on a disagreeing first token.
fn choose_gap(rows: &[(i32, bool)]) -> i32 {
    let n = rows.len();
    if n == 0 || hybrid_count(rows, HALF_NAT_Q9) * 20 >= n * 19 {
        return HALF_NAT_Q9;
    }
    let allowed = n / 20;
    let mut disagree: Vec<i32> = rows.iter().filter(|(_, ok)| !ok).map(|(g, _)| *g).collect();
    disagree.sort_unstable();
    if disagree.is_empty() {
        return HALF_NAT_Q9;
    }
    let idx = disagree.len().saturating_sub(allowed).saturating_sub(1);
    let mut gap = disagree[idx].saturating_add(1).max(HALF_NAT_Q9);
    while hybrid_count(rows, gap) * 20 < n * 19 && gap < i32::MAX {
        gap = gap.saturating_add(1);
    }
    gap
}

/// Smallest gap at or above half a nat that does not trust a miss.
/// Every first-token decision that remains matches the phrase score.
fn safe_gap(rows: &[(i32, bool)]) -> i32 {
    let mut gap = HALF_NAT_Q9;
    for &(row_gap, ok) in rows {
        if !ok && row_gap >= gap {
            gap = row_gap.saturating_add(1);
        }
    }
    gap
}

fn hybrid_count(rows: &[(i32, bool)], gap_min: i32) -> usize {
    rows.iter()
        .filter(|(gap, ok)| *gap < gap_min || *ok)
        .count()
}

pub(crate) fn best_index(scores: &[f64]) -> Result<usize, String> {
    if scores.is_empty() {
        return Err("no phrase scores".to_string());
    }
    let mut best_i = 0_usize;
    let mut best = scores[0];
    for (i, &score) in scores.iter().enumerate().skip(1) {
        if score > best {
            best = score;
            best_i = i;
        }
    }
    Ok(best_i)
}

fn dispatch_id(ids: &[usize], space: usize) -> Result<usize, String> {
    ids.iter()
        .copied()
        .find(|id| *id != space)
        .ok_or_else(|| "phrase has no token after the leading space".to_string())
}

fn require_distinct(ids: &[usize]) -> Result<(), String> {
    for (i, &id) in ids.iter().enumerate() {
        if ids[..i].contains(&id) {
            return Err(format!("two tools share dispatch token {id}"));
        }
    }
    Ok(())
}

fn observation_len_ok(n: usize) -> bool {
    (1..=OBSERVATION_CAP).contains(&n)
}

fn space_id(tok: &Tokenizer) -> Result<usize, String> {
    tok.vocab
        .iter()
        .position(|piece| piece.as_slice() == b" ")
        .ok_or_else(|| "tokenizer has no space piece".to_string())
}

fn scripted_len() -> Result<usize, String> {
    if CUES.is_empty() || CUES[0].is_empty() || NAMES.is_empty() {
        return Err("scripted cues are empty".to_string());
    }
    if CUES.len() != TOOLS.len() {
        return Err("cue groups and tools differ".to_string());
    }
    let cues = CUES[0].len();
    for group in &CUES {
        if group.len() != cues {
            return Err("cue groups differ in length".to_string());
        }
    }
    Ok(CUES.len() * cues * NAMES.len())
}

pub(crate) fn scripted_prefix(index: usize) -> Result<String, String> {
    let cues = CUES[0].len();
    let per = cues * NAMES.len();
    let n = CUES.len() * per;
    if index >= n {
        return Err(format!("scripted index {index} is past {n}"));
    }
    let group = index / per;
    let rest = index % per;
    let cue = rest / NAMES.len();
    let name = rest % NAMES.len();
    Ok(format!("{}{}", CUES[group][cue], NAMES[name]))
}

pub fn measure_loop(model_path: &Path, tok_path: &Path) -> Result<String, String> {
    let temp = crate::scratch::Scratch::new("tools")?;
    convert_stock(model_path, tok_path, temp.path(), false, false)?;
    trace_stations(temp.path(), tok_path)
}

fn trace_stations(tables: &Path, tok_path: &Path) -> Result<String, String> {
    let tok = Tokenizer::load(tok_path)?;
    let dispatch = dispatch_rows(&tok)?;
    let mut phrases = Vec::with_capacity(TOOLS.len());
    let mut observations = Vec::with_capacity(TOOLS.len());
    for tool in &TOOLS {
        let ids = tok.encode(tool.phrase, false, false);
        phrases.push(ids);
        let obs = tok.encode(tool.observation, false, false);
        if !observation_len_ok(obs.len()) {
            return Err(format!(
                "{} observation is {} tokens",
                tool.name,
                obs.len()
            ));
        }
        observations.push(obs);
    }
    let card = tok.encode(" The lamp is on.", false, false);
    if card.is_empty() || card.len() > 24 {
        return Err(format!("state card is {} tokens", card.len()));
    }
    let mut model = IntTransformer::load(tables)?;
    let started = Instant::now();
    let mut rounds = Vec::with_capacity(crate::agent::ROUNDS);
    for _ in 0..crate::agent::ROUNDS {
        rounds.push(one_round(
            &mut model,
            &tok,
            &phrases,
            &dispatch,
            &observations,
            &card,
        )?);
    }
    let elapsed = started.elapsed();
    for (i, round) in rounds.iter().enumerate().skip(1) {
        if round != &rounds[0] {
            return Err(format!("benchmark round {i} diverged from round 0"));
        }
    }
    let mut lines = Vec::new();
    for (station, mark) in TOOLS.iter().zip(rounds[0].iter()) {
        let how = if mark.by_phrase { "phrase" } else { "first" };
        lines.push(format!(
            "{} gap {} {how} {} len {} crc {:04X}",
            station.name,
            mark.gap,
            TOOLS[mark.tool].name,
            mark.len,
            mark.crc
        ));
    }
    let ms = elapsed.as_secs_f64() * 1000.0;
    let secs = elapsed.as_secs_f64();
    Ok(format!(
        "agent: {} stations, {} rounds, budget {}, one step. Rounds agree. {}. Half a nat is {HALF_NAT_Q9} at Q6.9. Host integer reference, {ms:.2} ms for {} rounds ({secs:.5} s). Not a console time. Not a cartridge trace. The cartridge benchmark stores these records and latches H/V around a round. That latch is not in this receipt. MODEL ON versus MODEL OFF is not in this receipt.",
        lines.len(),
        crate::agent::ROUNDS,
        crate::agent::BUDGET,
        lines.join("; "),
        crate::agent::ROUNDS
    ))
}

#[derive(PartialEq, Eq)]
struct StationMark {
    gap: i32,
    by_phrase: bool,
    tool: usize,
    len: usize,
    crc: u16,
}

fn one_round(
    model: &mut IntTransformer,
    tok: &Tokenizer,
    phrases: &[Vec<usize>],
    dispatch: &[usize; 5],
    observations: &[Vec<usize>],
    card: &[usize],
) -> Result<Vec<StationMark>, String> {
    let mut marks = Vec::with_capacity(TOOLS.len());
    for group in 0..TOOLS.len() {
        let index = group * CUES[0].len() * NAMES.len();
        let text = scripted_prefix(index)?;
        let ids = tok.encode(&text, true, false);
        let (logits, pos) = prefill(model, &ids)?;
        let snap = model.snapshot_kv();
        let phrase = best_phrase(model, &snap, &logits, phrases, pos)?;
        let (first, gap) = rank_dispatch(&logits, dispatch)?;
        let (tool, by_phrase) = crate::agent::choose(gap, first, phrase)?;
        if by_phrase != (gap < HALF_NAT_Q9) || tool >= TOOL_COUNT {
            return Err(format!("{text}: choose broke the gap rule"));
        }
        let proposal = crate::agent::Proposal {
            gap,
            first,
            phrase,
            observation: observations[tool].clone(),
        };
        let trace = crate::agent::run(&ids, card, &[proposal], crate::agent::BUDGET, 1)?;
        if trace.steps.len() != 1 || trace.steps[0].tool != tool {
            return Err(format!("{text}: the loop did not keep the chosen tool"));
        }
        if trace.tokens.len() > crate::agent::BUDGET {
            return Err(format!("{text}: context is {} tokens", trace.tokens.len()));
        }
        let crc = crate::agent::token_crc(&trace.tokens)?;
        marks.push(StationMark {
            gap,
            by_phrase,
            tool,
            len: trace.tokens.len(),
            crc,
        });
    }
    Ok(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_nat_gap_keeps_the_higher_first_token() {
        let detail = check().expect("tools rule");
        assert!(detail.contains("256"));
        assert!(detail.contains("not the 200-point receipt"));
    }

    #[test]
    fn invalid_phrase_keeps_the_live_cache() {
        let dir = crate::scratch::Scratch::new("phrase-boundary").unwrap();
        crate::projection::synthetic_pack(dir.path()).unwrap();
        let mut model = IntTransformer::load(dir.path()).unwrap();
        let empty = model.snapshot_kv();
        let logits = model.forward(1, 0);
        let live = model.pack_prefix_kv(MAX_POS).unwrap();
        for (pos, ids) in [(255, &[0, 1, 2][..]), (0, &[0, 512]), (usize::MAX, &[0])] {
            assert!(mean_logp(&mut model, &empty, &logits, ids, pos).is_err());
            assert_eq!(model.pack_prefix_kv(MAX_POS).unwrap(), live);
        }
        let snap = model.snapshot_kv();
        assert!(mean_logp(&mut model, &snap, &logits, &[0], MAX_POS).unwrap().is_finite());
        assert_eq!(model.pack_prefix_kv(MAX_POS).unwrap(), live);
    }

    #[test]
    fn stories260k_first_token_agrees_with_phrase_scoring() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model_path = root.join("models/stories260K.bin");
        let tok_path = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model_path, &tok_path]) {
            return;
        }
        let receipt = measure(&model_path, &tok_path).expect("tools receipt");
        assert_eq!(receipt.points, POINT_COUNT);
        assert_eq!(receipt.dispatch, [394, 336, 381, 337, 391]);
        assert_eq!(receipt.first_agree, 34);
        assert_eq!(receipt.half_agree, 94);
        assert_eq!(receipt.half_fallbacks, 68);
        assert_eq!(receipt.gap_q9, 1187);
        assert_eq!(receipt.hybrid_agree, 190);
        assert_eq!(receipt.fallbacks, 190);
        assert_eq!(receipt.safe_gap_q9, 2492);
        assert_eq!(receipt.cue_hits, 32);
        assert_eq!(receipt.phrase_winners, [0, 84, 89, 0, 27]);
        assert!(receipt.hybrid_agree * 20 >= receipt.points * 19);
    }
}

mod station;
pub(crate) use station::run as station_holdout;
