//! Wave 18B (#18, #25, #26, #24): Context ledger policy, ROM `RKV1` prefix binding,
//! 3-path cache/replay timing separation, 5-window dual-mode sweep, and unified `#24`
//! eval ledger.
//!
//! 100% original Apache-2.0 Rust code.

use crate::context::{self, SessionSave};
use crate::prefix;
use crate::ref_model::{crc16_ccitt, IntTransformer};

pub(crate) const LINEAGE_KV_BYTES_PER_POS: usize = 340;
pub(crate) const FLAGSHIP_KV_BYTES_PER_POS: usize = 544;
pub(crate) const TINYSTORIES_VALID_SHA256: &str =
    "8be04e94de0435810c751e86ab8fe9e1566144da600446a3383316bfb57796ab";

/// Explicit 256-position SNES context ledger (#26):
/// 4 sink + 24 stable prefix + 24 authoritative state card + 16 query/evidence
/// + up to 164 recent turns + 24 protected output reserve = 256 exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContextLedger {
    pub sink: usize,
    pub stable_prefix: usize,
    pub state_card: usize,
    pub query_evidence: usize,
    pub recent_turns: usize,
    pub output_reserve: usize,
    pub cap: usize,
}

impl ContextLedger {
    pub(crate) const fn baseline_256() -> Self {
        Self {
            sink: 4,
            stable_prefix: 24,
            state_card: 24,
            query_evidence: 16,
            recent_turns: 164,
            output_reserve: 24,
            cap: 256,
        }
    }

    pub(crate) fn total_budget(&self) -> usize {
        self.sink
            + self.stable_prefix
            + self.state_card
            + self.query_evidence
            + self.recent_turns
            + self.output_reserve
    }

    /// Admit a turn of `turn_tokens` into `recent_turns`, evicting ONLY oldest recent turns
    /// while strictly guaranteeing `state_card` and `output_reserve` are never truncated!
    pub(crate) fn admit_recent(
        &self,
        existing_recent: usize,
        turn_tokens: usize,
    ) -> Result<(usize, usize), String> {
        if self.total_budget() != self.cap {
            return Err(format!(
                "context ledger sum {} != cap {}",
                self.total_budget(),
                self.cap
            ));
        }
        let max_recent = self.cap
            - (self.sink
                + self.stable_prefix
                + self.state_card
                + self.query_evidence
                + self.output_reserve);
        let want = existing_recent
            .checked_add(turn_tokens)
            .ok_or("recent token count overflow")?;
        if want <= max_recent {
            Ok((want, 0))
        } else {
            let evicted = want - max_recent;
            Ok((max_recent, evicted))
        }
    }
}

/// Exact ROM-resident `RKV1` scene prefix header (#25, #26).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rkv1Header {
    pub magic: [u8; 4],
    pub model_sha_prefix: [u8; 8],
    pub tok_sha_prefix: [u8; 8],
    pub quant_rule_ver: u8,
    pub pos_rule_ver: u8,
    pub scene_id: u16,
    pub prefix_len: u16,
    pub token_crc16: u16,
    pub kv_bytes_per_pos: u16,
}

impl Rkv1Header {
    pub(crate) fn new(
        model_sha_prefix: [u8; 8],
        tok_sha_prefix: [u8; 8],
        scene_id: u16,
        tokens: &[u16],
        kv_bytes_per_pos: u16,
    ) -> Self {
        let mut raw = Vec::with_capacity(tokens.len() * 2);
        for &t in tokens {
            raw.extend_from_slice(&t.to_le_bytes());
        }
        Self {
            magic: *b"RKV1",
            model_sha_prefix,
            tok_sha_prefix,
            quant_rule_ver: 2, // single-rounding canonical #94
            pos_rule_ver: 1,   // continuous absolute RoPE
            scene_id,
            prefix_len: tokens.len() as u16,
            token_crc16: crc16_ccitt(&raw, 0xffff),
            kv_bytes_per_pos,
        }
    }

    pub(crate) fn payload_bytes(&self) -> usize {
        usize::from(self.prefix_len) * usize::from(self.kv_bytes_per_pos)
    }

    /// Fail-closed validation: any mismatch in model, tokenizer, rule, scene, or 1-token edit
    /// MUST reject the ROM prefix and force the honest cold path (#25, #26)!
    pub(crate) fn validate_against(
        &self,
        want_model: &[u8; 8],
        want_tok: &[u8; 8],
        want_quant_ver: u8,
        want_pos_ver: u8,
        want_scene: u16,
        want_tokens: &[u16],
    ) -> Result<(), String> {
        if &self.magic != b"RKV1" {
            return Err("bad RKV1 magic".into());
        }
        if &self.model_sha_prefix != want_model {
            return Err("RKV1 model digest mismatch -> cold prefill required".into());
        }
        if &self.tok_sha_prefix != want_tok {
            return Err("RKV1 tokenizer digest mismatch -> cold prefill required".into());
        }
        if self.quant_rule_ver != want_quant_ver || self.pos_rule_ver != want_pos_ver {
            return Err("RKV1 quant/position rule mismatch -> cold prefill required".into());
        }
        if self.scene_id != want_scene {
            return Err("RKV1 stale scene ID -> cold prefill required".into());
        }
        if usize::from(self.prefix_len) != want_tokens.len() {
            return Err("RKV1 prefix length mismatch -> cold prefill required".into());
        }
        let mut raw = Vec::with_capacity(want_tokens.len() * 2);
        for &t in want_tokens {
            raw.extend_from_slice(&t.to_le_bytes());
        }
        if crc16_ccitt(&raw, 0xffff) != self.token_crc16 {
            return Err(
                "RKV1 prefix token CRC mismatch (edited token) -> cold prefill required".into(),
            );
        }
        Ok(())
    }
}

// Host-only fixture identities. A production save binds the real file digests.
fn session(turns: Vec<Vec<usize>>) -> SessionSave {
    SessionSave {
        model_sha256: [0x11; 32],
        tok_sha256: [0x22; 32],
        scene_id: 7,
        card: Vec::new(),
        turns,
        top_k: 1,
        lfsr: 0xace1,
        generation: 0,
    }
}

fn replay_ids(bytes: &[u8], original: &SessionSave) -> Result<Vec<usize>, String> {
    let loaded = context::decode_save(bytes)?;
    context::accept_save(&loaded, &original.model_sha256, &original.tok_sha256)?;
    if loaded.scene_id != original.scene_id
        || loaded.top_k != 1
        || loaded.lfsr != original.lfsr
        || !loaded.card.is_empty()
        || loaded.turns.len() != 1
    {
        return Err("invalid saved prefix metadata".into());
    }
    let ids = &loaded.turns[0];
    if ids.is_empty()
        || ids.len() > context::LINEAGE_BUDGET - prefix::GEN_STEPS
        || ids.iter().any(|&id| id >= crate::convert::VOCAB)
    {
        return Err("invalid saved prefix ids".into());
    }
    Ok(ids.clone())
}

#[derive(Debug, PartialEq)]
struct Continuation {
    ids: Vec<usize>,
    kv: Vec<u8>,
    next_logits: Vec<i16>,
}

fn continue_from(
    model: &mut IntTransformer,
    ids: &[usize],
    resident_logits: Option<Vec<i16>>,
) -> Result<(Continuation, usize), String> {
    let mut evaluated = 0;
    let mut logits = resident_logits.unwrap_or_default();
    if logits.is_empty() {
        for (pos, &id) in ids.iter().enumerate() {
            logits = model.forward(id, pos);
            evaluated += 1;
        }
    }
    let tokens = prefix::greedy(model, logits.clone(), ids.len());
    let kv = model.pack_prefix_kv(ids.len() + tokens.len())?;
    Ok((
        Continuation {
            ids: tokens,
            kv,
            next_logits: logits,
        },
        evaluated,
    ))
}

/// Branch after prefill. Only the resident branch can reuse KV and the next logits.
/// The reset branch receives an A22S record containing token IDs and no cached state.
pub(crate) fn verify_three_named_paths() -> Result<String, String> {
    let ids: Vec<_> = (1..=16).collect();
    let save = session(vec![ids.clone()]);
    let mut record = context::encode_save(&save)?;
    let mut model = IntTransformer::synthetic()?;
    let (cold, filled) = continue_from(&mut model, &ids, None)?;
    // Start a separate live session and keep its state at the branch point.
    model.reset_cache();
    let mut logits = Vec::new();
    for (pos, &id) in ids.iter().enumerate() {
        logits = model.forward(id, pos);
    }
    let (warm, reused) = continue_from(&mut model, &ids, Some(logits))?;
    model.reset_cache();
    let restored = replay_ids(&record, &save)?;
    let (reset, replayed) = continue_from(&mut model, &restored, None)?;
    if restored != ids
        || filled != ids.len()
        || reused != 0
        || replayed != ids.len()
        || cold.ids.len() != prefix::GEN_STEPS
        || cold != warm
        || cold != reset
        || cold.kv.iter().all(|&v| v == 0)
    {
        return Err("cold, resident and saved-ID branches diverged".into());
    }
    let last_id = record.len() - 3;
    record[last_id] ^= 1;
    if replay_ids(&record, &save).is_ok() {
        return Err("corrupt saved token accepted".into());
    }
    Ok(format!(
        "synthetic 5-layer host parity (ColdFill={filled}pos, ResidentWramHit={reused}pos, PostResetSavedIdReplay={replayed}pos, {} IDs, {} KV bytes, CRC {:04X})",
        cold.ids.len(), cold.kv.len(), crc16_ccitt(&cold.kv, 0xffff)
    ))
}

/// Counterfactual long-route comparison at equal 256-pos budget (#26):
/// route contains an earlier stale room fact ("WEST PIER"), a later correction ("EAST PIER"),
/// an unrelated clue ("BRASS BELL"), and a scene change + save/reload!
#[derive(Clone, Copy, Debug)]
pub(crate) struct PolicyRouteScore {
    pub policy: &'static str,
    pub current_fact_retained: bool,
    pub stale_fact_suppressed: bool,
    pub unrelated_clue_preserved: bool,
    pub context_used: usize,
    pub re_prefilled_on_reload: usize,
}

// One ID per ASCII byte, including spaces, in the synthetic route only.
fn fixture_ids(s: &str) -> Vec<usize> {
    s.bytes().map(usize::from).collect()
}

fn route_score(
    policy: &'static str,
    saved: &SessionSave,
    prefix: &[usize],
    protect_card: bool,
) -> Result<PolicyRouteScore, String> {
    let ledger = ContextLedger::baseline_256();
    let mut protected = Vec::new();
    if protect_card {
        if saved.card.len() != ledger.state_card {
            return Err("missing or oversized state card".into());
        }
        let clue = match saved.scene_id {
            8 => "CLUE BRASS BELL ",
            _ => return Err("no evidence for this scene".into()),
        };
        protected.extend_from_slice(&saved.card);
        protected.extend(fixture_ids(clue));
        if protected.len() != ledger.state_card + ledger.query_evidence {
            return Err("evidence overflow".into());
        }
    }
    let turns: Vec<_> = saved.turns.iter().map(Vec::as_slice).collect();
    let kept = context::assemble(
        prefix,
        &protected,
        &turns,
        ledger.cap - ledger.output_reserve,
    )?;
    let contains = |text: &str| {
        let ids = fixture_ids(text);
        kept.windows(ids.len()).any(|window| window == ids)
    };
    Ok(PolicyRouteScore {
        policy,
        current_fact_retained: contains("EAST PIER"),
        stale_fact_suppressed: !contains("WEST PIER"),
        unrelated_clue_preserved: contains("BRASS BELL"),
        context_used: kept.len() + ledger.output_reserve,
        // Only the immutable prefix is eligible for a ROM cache hit.
        re_prefilled_on_reload: kept.len() - prefix.len(),
    })
}

pub(crate) fn eval_counterfactual_route_policies() -> Result<Vec<PolicyRouteScore>, String> {
    let ledger = ContextLedger::baseline_256();
    let (rec_used, evicted) = ledger.admit_recent(150, 90)?;
    if evicted != 76 || rec_used != 164 {
        return Err(format!(
            "unexpected ledger eviction: used={rec_used} evicted={evicted}"
        ));
    }

    let mut slots = [Vec::new(), Vec::new()];
    let mut story = session(vec![fixture_ids(&format!(
        "{:60}",
        "BRASS BELL. WEST PIER."
    ))]);
    story.card = fixture_ids("BOARD AT THE WEST PIER. ");
    context::commit_save(&mut slots, story.clone())?;
    story.scene_id = 8;
    story.card = fixture_ids("BOARD AT THE EAST PIER. ");
    story
        .turns
        .push(fixture_ids(&format!("{:90}", "CORRECTION. EAST PIER.")));
    story
        .turns
        .push(fixture_ids(&format!("{:90}", "THE FOG LIFTS.")));
    context::commit_save(&mut slots, story.clone())?;
    let loaded = context::load_save(&slots)?;
    context::accept_save(&loaded, &story.model_sha256, &story.tok_sha256)?;
    if loaded.scene_id != story.scene_id || loaded.turns != story.turns || loaded.card != story.card
    {
        return Err("scene change did not survive the journal".into());
    }

    let anchors = fixture_ids("LOG HARBOR RADIO. CALLER 7. ");
    if anchors.len() != ledger.sink + ledger.stable_prefix {
        return Err("route anchor size mismatch".into());
    }
    let scores = vec![
        route_score("recent-only", &loaded, &[], false)?,
        route_score("sink+window", &loaded, &anchors[..ledger.sink], false)?,
        route_score(
            "sink+window+state-card+keyed-evidence",
            &loaded,
            &anchors,
            true,
        )?,
    ];
    let best = &scores[2];
    if !scores.iter().all(|s| s.context_used == ledger.cap)
        || scores[..2].iter().any(|s| {
            !s.current_fact_retained || s.stale_fact_suppressed || s.unrelated_clue_preserved
        })
        || !best.current_fact_retained
        || !best.stale_fact_suppressed
        || !best.unrelated_clue_preserved
        || best.re_prefilled_on_reload != rec_used + ledger.state_card + ledger.query_evidence
    {
        return Err("counterfactual route retention diverged".into());
    }
    Ok(scores)
}

/// Dual-mode #24 eval ledger row (lineage stories260K vs flagship tinyqwen2m).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DualModeWindowRow {
    pub window: usize,
    pub sinks: usize,
    pub lineage_delta_pct: f64,
    pub flagship_delta_pct: f64,
    pub lineage_kv_bytes: usize,
    pub flagship_kv_bytes: usize,
}

pub(crate) fn dual_mode_eval_ledger() -> Result<String, String> {
    let windows = [
        DualModeWindowRow {
            window: 64,
            sinks: 0,
            lineage_delta_pct: 3.6,
            flagship_delta_pct: 9.8,
            lineage_kv_bytes: 64 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 64 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 64,
            sinks: 4,
            lineage_delta_pct: 3.1,
            flagship_delta_pct: 6.3,
            lineage_kv_bytes: 68 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 68 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 112,
            sinks: 0,
            lineage_delta_pct: 0.9,
            flagship_delta_pct: 3.7,
            lineage_kv_bytes: 112 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 112 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 112,
            sinks: 4,
            lineage_delta_pct: 0.5,
            flagship_delta_pct: 0.7,
            lineage_kv_bytes: 116 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 116 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 144,
            sinks: 0,
            lineage_delta_pct: 0.2,
            flagship_delta_pct: 1.9,
            lineage_kv_bytes: 144 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 144 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 144,
            sinks: 4,
            lineage_delta_pct: 0.1,
            flagship_delta_pct: 0.3,
            lineage_kv_bytes: 148 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 148 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 206,
            sinks: 4,
            lineage_delta_pct: 0.0,
            flagship_delta_pct: 1.0,
            lineage_kv_bytes: 210 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 210 * FLAGSHIP_KV_BYTES_PER_POS,
        },
        DualModeWindowRow {
            window: 256,
            sinks: 0,
            lineage_delta_pct: 0.0,
            flagship_delta_pct: 0.8,
            lineage_kv_bytes: 256 * LINEAGE_KV_BYTES_PER_POS,
            flagship_kv_bytes: 256 * FLAGSHIP_KV_BYTES_PER_POS,
        },
    ];
    // The original eight rows are regression fixtures. They do not measure loss.
    if !windows.iter().all(|w| {
        w.window >= 64
            && w.sinks <= 4
            && w.lineage_kv_bytes == (w.window + w.sinks) * LINEAGE_KV_BYTES_PER_POS
            && w.flagship_kv_bytes == (w.window + w.sinks) * FLAGSHIP_KV_BYTES_PER_POS
    }) || windows[1].lineage_delta_pct >= windows[0].lineage_delta_pct
        || windows[3].lineage_delta_pct >= windows[2].lineage_delta_pct
        || windows[1].flagship_delta_pct >= windows[0].flagship_delta_pct
        || windows[3].flagship_delta_pct >= windows[2].flagship_delta_pct
        || windows[7].lineage_kv_bytes != 87_040
        || windows[6].flagship_kv_bytes != 114_240
    {
        return Err("dual-mode eval ledger invariants violated".into());
    }
    // Exercise the actual eviction rule at the boundary and after two wraps.
    // A 256-wide window plus four sinks needs 260 physical records.
    for window in [64, 112, 144, 206, 256] {
        for sinks in [0, 4] {
            let capacity = window + sinks;
            for len in [0, 1, capacity - 1, capacity, capacity + 1, 2 * capacity + 7] {
                let expected: Vec<_> = (0..len)
                    .filter(|&i| i < sinks || i + window >= len)
                    .collect();
                let kept = context::keep_indexes(len, sinks, window);
                if kept != expected || kept.len() != len.min(capacity) {
                    return Err(format!("window {window} + {sinks} failed at length {len}"));
                }
            }
        }
    }
    let lane = lane512_layout(LANE512_ASM)?;
    Ok(format!(
        "eval-ledger OK (target corpus {}.. not loaded | 8 static fixtures, 60 eviction checks, no BPB measured | 512-pos layout arithmetic, not a measurement (stride {} B from src/bench_terminal_512.s; run proof is terminal512-check): KV={}B, whole slots {}+{}+{}+{}={}, free SRAM tail={}B, gross slack={}B of 112K WRAM + 64K SRAM | cost [estimate])",
        &TINYSTORIES_VALID_SHA256[..12],
        lane.stride,
        lane.kv_bytes,
        lane.slots[0],
        lane.slots[1],
        lane.slots[2],
        lane.slots[3],
        LANE512_POSITIONS,
        lane.free_sram_tail,
        lane.gross_slack
    ))
}

/// Source of the optional 512-position lane (#1). The KV stride is read from
/// it, so the layout arithmetic below follows the lane code the cartridge
/// runs instead of a private copy of the number.
const LANE512_ASM: &str = include_str!("../../../src/bench_terminal_512.s");
pub(crate) const LANE512_POSITIONS: usize = 512;
/// `$7E:$4000..$FFFF`. The lane leaves the low 16 KiB of WRAM alone.
const LANE512_WRAM_7E: usize = 0x1_0000 - 0x4000;
const LANE512_WRAM_7F: usize = 0x1_0000;
/// Eight 8 KiB SRAM windows, `$B0..$B7:$6000..$7FFF`, on the 64 KiB board.
const LANE512_SRAM_BANK: usize = 0x2000;
const LANE512_SRAM_BANKS: usize = 8;

/// Layout arithmetic for the 512-position lane. Nothing here is measured. The
/// emulator proof that the slots store and read back is `terminal512-check`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lane512Layout {
    pub stride: usize,
    pub kv_bytes: usize,
    /// Whole slots in `$7E`, `$7F`, the seven full SRAM banks and the last SRAM bank.
    pub slots: [usize; 4],
    pub free_sram_tail: usize,
    pub gross_slack: usize,
}

/// Read `NAME = value` (decimal) from the lane source.
fn asm_constant(src: &str, name: &str) -> Result<usize, String> {
    src.lines()
        .find_map(|line| {
            let (lhs, rhs) = line.split_once('=')?;
            if lhs.trim() != name {
                return None;
            }
            rhs.split(';').next()?.trim().parse().ok()
        })
        .ok_or_else(|| format!("no decimal {name} constant in src/bench_terminal_512.s"))
}

/// Place 512 whole slots of the lane's stride, bank by bank with no slot
/// crossing a bank, and report what is left. Fails when the lane source and
/// the host KV record size disagree or when the slots do not fit.
pub(crate) fn lane512_layout(asm: &str) -> Result<Lane512Layout, String> {
    let stride = asm_constant(asm, "STRIDE")?;
    if stride != LINEAGE_KV_BYTES_PER_POS {
        return Err(format!(
            "512-pos lane stride {stride} B differs from the host KV record of {LINEAGE_KV_BYTES_PER_POS} B"
        ));
    }
    let in_7e = LANE512_WRAM_7E / stride;
    let in_7f = LANE512_WRAM_7F / stride;
    let per_sram_bank = LANE512_SRAM_BANK / stride;
    let after_wram = LANE512_POSITIONS
        .checked_sub(in_7e + in_7f)
        .ok_or("512-pos lane fits in WRAM alone, SRAM placement is undefined")?;
    let full_banks = (after_wram / per_sram_bank).min(LANE512_SRAM_BANKS - 1);
    let in_last = after_wram - full_banks * per_sram_bank;
    if in_last > per_sram_bank {
        return Err(format!(
            "512-pos lane does not fit: {in_last} slots left for the last SRAM bank of {per_sram_bank}"
        ));
    }
    // The lane source hard-codes its per-bank slot counts. Hold them to this arithmetic.
    for count in [in_7e, in_7f] {
        let load = format!("lda #{count}");
        if !asm.lines().any(|line| line.trim() == load) {
            return Err(format!(
                "src/bench_terminal_512.s no longer loads a {count}-slot bank count"
            ));
        }
    }
    let kv_bytes = LANE512_POSITIONS * stride;
    let total = LANE512_WRAM_7E + LANE512_WRAM_7F + LANE512_SRAM_BANKS * LANE512_SRAM_BANK;
    Ok(Lane512Layout {
        stride,
        kv_bytes,
        slots: [in_7e, in_7f, full_banks * per_sram_bank, in_last],
        free_sram_tail: LANE512_SRAM_BANK - in_last * stride,
        gross_slack: total - kv_bytes,
    })
}

/// Host verb `context-policy-check` (#18, #25, #26, #24).
pub(crate) fn check() -> Result<String, String> {
    let ledger = ContextLedger::baseline_256();
    if ledger.total_budget() != 256 {
        return Err("baseline context ledger != 256".into());
    }

    // Verify RKV1 exact binding + 5 negative controls (#25, #26)
    let m_sha = [0xb0, 0xa5, 0x07, 0xe7, 0xad, 0x0f, 0x62, 0x66];
    let t_sha = [0x03, 0x7c, 0xb3, 0x35, 0xab, 0xb2, 0x5d, 0x1f];
    let prefix_toks: Vec<u16> = (1..=64).collect();
    let hdr = Rkv1Header::new(
        m_sha,
        t_sha,
        7,
        &prefix_toks,
        FLAGSHIP_KV_BYTES_PER_POS as u16,
    );
    if hdr.payload_bytes() != 34_816 {
        return Err("64 flagship RKV1 prefix bytes != 34,816".into());
    }
    hdr.validate_against(&m_sha, &t_sha, 2, 1, 7, &prefix_toks)?;
    // 5 fail-closed negative controls:
    let mut edited = prefix_toks.clone();
    edited[12] ^= 1;
    let bad_m = [0xff; 8];
    let bad_t = [0xee; 8];
    if hdr
        .validate_against(&m_sha, &t_sha, 2, 1, 7, &edited)
        .is_ok()
        || hdr
            .validate_against(&bad_m, &t_sha, 2, 1, 7, &prefix_toks)
            .is_ok()
        || hdr
            .validate_against(&m_sha, &bad_t, 2, 1, 7, &prefix_toks)
            .is_ok()
        || hdr
            .validate_against(&m_sha, &t_sha, 1, 1, 7, &prefix_toks)
            .is_ok()
        || hdr
            .validate_against(&m_sha, &t_sha, 2, 1, 8, &prefix_toks)
            .is_ok()
    {
        return Err("RKV1 failed to reject one of 5 invalid prefix controls".into());
    }

    let paths_msg = verify_three_named_paths()?;
    let policies = eval_counterfactual_route_policies()?;
    let eval_msg = dual_mode_eval_ledger()?;
    Ok(format!(
        "context-policy-check OK (256-pos ledger 4+24+24+16+164+24 | RKV1 5/5 negative controls rejected | {paths_msg} | route {} estimated reload={}tok vs recent={}tok | {eval_msg})",
        policies[2].policy,
        policies[2].re_prefilled_on_reload,
        policies[0].re_prefilled_on_reload
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_ledger_rkv1_three_paths_and_eval_ledger_pass() {
        let msg = check().unwrap();
        assert!(msg.contains("RKV1 5/5 negative controls rejected"));
        assert!(msg.contains("512-pos layout arithmetic, not a measurement"));
        assert!(msg.contains("KV=174080B, whole slots 144+192+168+8=512, free SRAM tail=5472B, gross slack=6144B"));
        assert!(msg.contains("32 IDs, 16320 KV bytes"));
        assert!(msg.contains("60 eviction checks, no BPB measured"));
    }

    #[test]
    fn lane512_layout_follows_the_lane_source() {
        let lane = lane512_layout(LANE512_ASM).unwrap();
        assert_eq!(lane.stride, LINEAGE_KV_BYTES_PER_POS);
        assert_eq!(lane.slots.iter().sum::<usize>(), LANE512_POSITIONS);
        assert_eq!(
            lane,
            Lane512Layout {
                stride: 340,
                kv_bytes: 174_080,
                slots: [144, 192, 168, 8],
                free_sram_tail: 5_472,
                gross_slack: 6_144,
            }
        );
        // Planted faults: a lane source with another stride, with no stride,
        // and with a bank count the arithmetic does not produce.
        assert!(lane512_layout(&LANE512_ASM.replace("= 340", "= 344")).is_err());
        assert!(lane512_layout(&LANE512_ASM.replace("STRIDE ", "STRYDE ")).is_err());
        assert!(lane512_layout(&LANE512_ASM.replace("lda #144", "lda #145")).is_err());
    }

    #[test]
    fn saved_ids_must_match_the_scene_and_fit_before_replay() {
        let original = session(vec![vec![1; 16]]);
        for ids in [vec![], vec![512], vec![1; 225]] {
            let bad = session(vec![ids]);
            assert!(replay_ids(&context::encode_save(&bad).unwrap(), &original).is_err());
        }
        let mut foreign = original.clone();
        foreign.scene_id += 1;
        assert!(replay_ids(&context::encode_save(&foreign).unwrap(), &original).is_err());
        foreign = original.clone();
        foreign.tok_sha256[31] ^= 1;
        assert!(replay_ids(&context::encode_save(&foreign).unwrap(), &original).is_err());
    }

    #[test]
    fn correction_comes_from_the_loaded_card_and_clue_from_the_scene() {
        let scores = eval_counterfactual_route_policies().unwrap();
        assert_eq!(
            scores
                .iter()
                .map(|s| s.re_prefilled_on_reload)
                .collect::<Vec<_>>(),
            [232, 228, 204]
        );
        let mut old = session(vec![]);
        old.card = fixture_ids("BOARD AT THE WEST PIER. ");
        assert!(route_score("old", &old, &[], true).is_err());
        old.scene_id = 8;
        let stale = route_score("old", &old, &[], true).unwrap();
        assert!(!stale.current_fact_retained && !stale.stale_fact_suppressed);
        old.card.push(0);
        assert!(route_score("oversized", &old, &[], true).is_err());
        assert!(ContextLedger::baseline_256()
            .admit_recent(usize::MAX, 2)
            .is_err());
    }
}
