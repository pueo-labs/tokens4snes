//! Offline SNES scene-packing, dirty-span DP planner, hazard validator and
//! priority VBlank scheduler (#44).
use std::ops::RangeInclusive;

/// NTSC 224-line VBlank spans scanlines 225..=261 (37 lines * 1,364 master clocks).
pub(crate) const NTSC_224_VBLANK_CLOCKS: u64 = 37 * 1364;
/// Safe NTSC 224-line cutoff leaving one guard scanline before active display.
pub(crate) const NTSC_224_SAFE_CLOCKS: u64 = 36 * 1364;
/// NTSC 239-line overscan VBlank spans scanlines 240..=261 (22 lines * 1,364 clocks).
pub(crate) const NTSC_239_VBLANK_CLOCKS: u64 = 22 * 1364;
/// DMA bus cost is 8 master clocks per transferred byte (excluding setup).
pub(crate) const DMA_CLOCKS_PER_BYTE: u64 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoundaryKind {
    RegisterBoundary,
    PageOrBankEdge,
    PublishedStateBoundary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ForbiddenBoundary {
    /// Gap immediately after cell `after_cell` (between `after_cell` and `after_cell + 1`).
    pub after_cell: usize,
    pub kind: BoundaryKind,
}

#[derive(Default, Clone, Copy)]
struct Fit {
    clocks: u64,
    count: usize,
    next: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowComparison {
    pub dp_spans: Vec<RangeInclusive<usize>>,
    pub dp_clocks: u64,
    pub greedy_spans: Vec<RangeInclusive<usize>>,
    pub greedy_clocks: u64,
    pub separate_clocks: u64,
    pub full_row_clocks: Option<u64>,
}

fn validate_cells(cells: &[usize], per_cell: u32) -> Result<(), String> {
    if per_cell == 0 || cells.iter().any(|&c| c >= 32) || cells.windows(2).any(|w| w[0] >= w[1]) {
        return Err(
            "expected nonzero cell cost and increasing distinct indices in one 32-cell row".into(),
        );
    }
    Ok(())
}

fn crosses_boundary(
    start_cell: usize,
    end_cell: usize,
    boundaries: &[ForbiddenBoundary],
) -> Option<ForbiddenBoundary> {
    boundaries
        .iter()
        .copied()
        .find(|b| b.after_cell >= start_cell && b.after_cell < end_cell)
}

/// Exact small dynamic programming over legal spans in a 32-cell BG row,
/// refusing to bridge across any forbidden register, page/bank or state boundary.
pub(crate) fn fit_bounded(
    cells: &[usize],
    boundaries: &[ForbiddenBoundary],
    setup: u32,
    per_cell: u32,
) -> Result<Vec<RangeInclusive<usize>>, String> {
    validate_cells(cells, per_cell)?;
    let mut suffix = vec![Fit::default(); cells.len() + 1];
    for first in (0..cells.len()).rev() {
        let mut best = None;
        for last in first..cells.len() {
            if crosses_boundary(cells[first], cells[last], boundaries).is_some() {
                break;
            }
            let next = suffix[last + 1];
            let width = (cells[last] - cells[first] + 1) as u64;
            let clocks = u64::from(setup) + width * u64::from(per_cell) + next.clocks;
            // On equal cost, retain fewer writes to the VRAM address port.
            let candidate = Fit {
                clocks,
                count: next.count + 1,
                next: last + 1,
            };
            if best.is_none_or(|prev: Fit| (clocks, candidate.count) < (prev.clocks, prev.count)) {
                best = Some(candidate);
            }
        }
        suffix[first] = best.unwrap();
    }
    let mut spans = Vec::new();
    let mut first = 0;
    while first < cells.len() {
        let next = suffix[first].next;
        spans.push(cells[first]..=cells[next - 1]);
        first = next;
    }
    Ok(spans)
}

pub(crate) fn fit(cells: &[usize], setup: u32, per_cell: u32) -> Result<Vec<RangeInclusive<usize>>, String> {
    fit_bounded(cells, &[], setup, per_cell)
}

/// Simple left-to-right greedy merge: merges two adjacent dirty cells when the
/// bridged unchanged cells cost strictly less than a fresh setup and no boundary sits between them.
pub(crate) fn fit_greedy(
    cells: &[usize],
    boundaries: &[ForbiddenBoundary],
    setup: u32,
    per_cell: u32,
) -> Result<Vec<RangeInclusive<usize>>, String> {
    validate_cells(cells, per_cell)?;
    let mut spans: Vec<RangeInclusive<usize>> = Vec::new();
    for &c in cells {
        if let Some(last) = spans.last_mut() {
            let gap_unchanged = (c - *last.end() - 1) as u64;
            let gap_cost = gap_unchanged * u64::from(per_cell);
            if gap_cost <= u64::from(setup)
                && crosses_boundary(*last.end(), c, boundaries).is_none()
            {
                *last = *last.start()..=c;
                continue;
            }
        }
        spans.push(c..=c);
    }
    Ok(spans)
}

pub(crate) fn spans_clocks(spans: &[RangeInclusive<usize>], setup: u32, per_cell: u32) -> u64 {
    let words: u64 = spans.iter().map(|s| (*s.end() - *s.start() + 1) as u64).sum();
    spans.len() as u64 * u64::from(setup) + words * u64::from(per_cell)
}

/// Rejects any externally supplied span list that bridges a forbidden boundary.
pub(crate) fn validate_spans_legal(
    spans: &[RangeInclusive<usize>],
    boundaries: &[ForbiddenBoundary],
) -> Result<(), String> {
    for span in spans {
        if *span.start() > *span.end() || *span.end() >= 32 {
            return Err(format!("span {span:?} leaves 32-cell row"));
        }
        if let Some(b) = crosses_boundary(*span.start(), *span.end(), boundaries) {
            return Err(format!(
                "illegal span {span:?} crosses {:?} after cell {}",
                b.kind, b.after_cell
            ));
        }
    }
    Ok(())
}

pub(crate) fn compare_row(
    cells: &[usize],
    boundaries: &[ForbiddenBoundary],
    setup: u32,
    per_cell: u32,
) -> Result<RowComparison, String> {
    let dp_spans = fit_bounded(cells, boundaries, setup, per_cell)?;
    let greedy_spans = fit_greedy(cells, boundaries, setup, per_cell)?;
    validate_spans_legal(&dp_spans, boundaries)?;
    validate_spans_legal(&greedy_spans, boundaries)?;
    let dp_clocks = spans_clocks(&dp_spans, setup, per_cell);
    let greedy_clocks = spans_clocks(&greedy_spans, setup, per_cell);
    let separate_clocks = cells.len() as u64 * (u64::from(setup) + u64::from(per_cell));
    let full_row_clocks = if boundaries.is_empty() {
        Some(u64::from(setup) + 32 * u64::from(per_cell))
    } else {
        None
    };
    Ok(RowComparison {
        dp_spans,
        dp_clocks,
        greedy_spans,
        greedy_clocks,
        separate_clocks,
        full_row_clocks,
    })
}

// --- Scene packing hazard validators (#44) ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TileUsage {
    pub palette: u8,
    pub priority: bool,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// Normal BG tilemap flips are lossless reuse ONLY when palette and priority match.
pub(crate) fn validate_tile_flip_reuse(reference: TileUsage, reused: TileUsage) -> Result<(), String> {
    if reference.palette != reused.palette {
        return Err(format!(
            "illegal flip reuse: palette mismatch ({} vs {})",
            reference.palette, reused.palette
        ));
    }
    if reference.priority != reused.priority {
        return Err(format!(
            "illegal flip reuse: priority mismatch ({} vs {})",
            reference.priority, reused.priority
        ));
    }
    Ok(())
}

/// Verify UI text ink palette indices stay disjoint from animated cosmetic indices (e.g., lamp).
pub(crate) fn validate_palette_isolation(
    text_indices: &[u8],
    animated_indices: &[u8],
) -> Result<(), String> {
    for &idx in text_indices {
        if animated_indices.contains(&idx) {
            return Err(format!(
                "palette conflict: CGRAM index {idx} is shared by text and animated cosmetic"
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VramRegion {
    pub name: &'static str,
    /// Byte offset inside the 64 KiB VRAM address space (word address * 2).
    pub byte_start: u32,
    pub byte_len: u32,
}

/// Check an explicit 64 KiB VRAM map for bounds and non-overlapping allocations.
pub(crate) fn validate_vram_map(regions: &[VramRegion]) -> Result<u32, String> {
    const VRAM_BYTES: u32 = 65_536;
    let mut total = 0u32;
    for (i, a) in regions.iter().enumerate() {
        let a_end = a
            .byte_start
            .checked_add(a.byte_len)
            .ok_or_else(|| format!("VRAM region {} overflowed u32", a.name))?;
        if a_end > VRAM_BYTES {
            return Err(format!(
                "VRAM region {} ({:#06x}..{:#06x}) exceeds 64 KiB VRAM",
                a.name, a.byte_start, a_end
            ));
        }
        total += a.byte_len;
        for b in &regions[i + 1..] {
            let b_end = b.byte_start.saturating_add(b.byte_len);
            if a.byte_start < b_end && b.byte_start < a_end {
                return Err(format!(
                    "VRAM overlap between {} ({:#06x}..{:#06x}) and {} ({:#06x}..{:#06x})",
                    a.name, a.byte_start, a_end, b.name, b.byte_start, b_end
                ));
            }
        }
    }
    Ok(total)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SpriteBox {
    pub x: i16,
    pub y: i16,
    /// Width in pixels (8, 16, 32 or 64).
    pub width: u8,
    /// Height in pixels (8, 16, 32 or 64).
    pub height: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScanlineOamPeak {
    pub worst_line: u16,
    pub max_sprites: usize,
    pub max_slivers: usize,
}

/// Check SNES OAM hardware limits: at most 32 sprites and 34 eight-pixel slivers per scanline.
pub(crate) fn validate_oam_scanlines(sprites: &[SpriteBox]) -> Result<ScanlineOamPeak, String> {
    let mut peak = ScanlineOamPeak {
        worst_line: 0,
        max_sprites: 0,
        max_slivers: 0,
    };
    for line in 0..224i16 {
        let mut count = 0usize;
        let mut slivers = 0usize;
        for s in sprites {
            if line >= s.y && line < s.y + i16::from(s.height) && s.x + i16::from(s.width) > 0 && s.x < 256 {
                count += 1;
                // Count visible 8px slivers for this sprite on this scanline.
                let w_tiles = usize::from(s.width / 8);
                for t in 0..w_tiles {
                    let tx = s.x + (t as i16) * 8;
                    if tx + 8 > 0 && tx < 256 {
                        slivers += 1;
                    }
                }
            }
        }
        if count > 32 {
            return Err(format!(
                "OAM sprite drop on scanline {line}: {count} sprites exceed 32-sprite limit"
            ));
        }
        if slivers > 34 {
            return Err(format!(
                "OAM sliver drop on scanline {line}: {slivers} slivers exceed 34-sliver limit"
            ));
        }
        if (slivers, count) > (peak.max_slivers, peak.max_sprites) {
            peak = ScanlineOamPeak {
                worst_line: line as u16,
                max_sprites: count,
                max_slivers: slivers,
            };
        }
    }
    Ok(peak)
}

// --- Priority VBlank queue scheduler (#44) ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum QueuePriority {
    InputAckAndText = 0,
    WorldCue = 1,
    Cosmetic = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueuedUpdate {
    pub id: &'static str,
    pub epoch: u32,
    pub priority: QueuePriority,
    pub clocks: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct VBlankSchedule {
    pub committed: Vec<&'static str>,
    pub deferred: Vec<&'static str>,
    pub dropped_stale: Vec<&'static str>,
    pub used_clocks: u64,
    pub margin_clocks: u64,
}

/// Schedule one VBlank frame in master clocks:
/// - Rejects stale-epoch updates explicitly (never publishes a prior scene's reveal).
/// - Guarantees InputAckAndText and WorldCue fit before deadline (errors on mandatory deadline miss).
/// - Defers Cosmetic items atomically whenever they would breach the VBlank clock budget.
pub(crate) fn schedule_vblank(
    active_epoch: u32,
    fixed_overhead_clocks: u64,
    budget_clocks: u64,
    queue: &[QueuedUpdate],
) -> Result<VBlankSchedule, String> {
    if fixed_overhead_clocks > budget_clocks {
        return Err(format!(
            "missed VBlank deadline: fixed overhead {fixed_overhead_clocks} > budget {budget_clocks}"
        ));
    }
    let mut dropped_stale = Vec::new();
    let mut live: Vec<&QueuedUpdate> = Vec::new();
    for item in queue {
        if item.epoch != active_epoch {
            dropped_stale.push(item.id);
        } else {
            live.push(item);
        }
    }
    live.sort_by_key(|u| u.priority);

    let mut used = fixed_overhead_clocks;
    let mut committed = Vec::new();
    let mut deferred = Vec::new();
    for item in live {
        if used + item.clocks <= budget_clocks {
            used += item.clocks;
            committed.push(item.id);
        } else if item.priority == QueuePriority::Cosmetic {
            // Defer cosmetics cleanly rather than missing input ack or tearing a scene.
            deferred.push(item.id);
        } else {
            return Err(format!(
                "missed VBlank deadline on mandatory {:?} update '{}' (used {} + {} > budget {})",
                item.priority, item.id, used, item.clocks, budget_clocks
            ));
        }
    }
    Ok(VBlankSchedule {
        committed,
        deferred,
        dropped_stale,
        used_clocks: used,
        margin_clocks: budget_clocks - used,
    })
}

/// Run the full offline #44 scene-packing and hazard audit suite.
pub(crate) fn audit_suite() -> Result<String, String> {
    // 1. Worked example from #44: setup 48, cell 16, dirty [1,2,6,7,8,20,21,30] -> 320 vs 512 vs 560.
    let ex_spans = fit(&[1, 2, 6, 7, 8, 20, 21, 30], 48, 16)?;
    let ex = compare_row(&[1, 2, 6, 7, 8, 20, 21, 30], &[], 48, 16)?;
    if ex.dp_spans != ex_spans || ex.dp_clocks != 320 || ex.separate_clocks != 512 || ex.full_row_clocks != Some(560) {
        return Err(format!("worked example mismatch: {ex:?}"));
    }
    // 2. Sparse, dense, strided and boundary-split rows under 5A22 DMA profile (setup=160, cell=16 clocks/word).
    let sparse = compare_row(&[2, 29], &[], 160, 16)?;
    if sparse.dp_clocks >= sparse.full_row_clocks.unwrap() {
        return Err("sparse row did not beat full-row transfer".into());
    }
    let dense = compare_row(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[], 160, 16)?;
    if dense.dp_spans.as_slice() != std::slice::from_ref(&(0..=11)) {
        return Err(format!("dense row failed to merge: {:?}", dense.dp_spans));
    }
    let strided = compare_row(&[0, 4, 8, 12, 16, 20, 24, 28], &[], 160, 16)?;
    if strided.dp_clocks > strided.separate_clocks {
        return Err("strided DP exceeded separate writes".into());
    }
    let boundaries = [
        ForbiddenBoundary { after_cell: 7, kind: BoundaryKind::RegisterBoundary },
        ForbiddenBoundary { after_cell: 15, kind: BoundaryKind::PublishedStateBoundary },
        ForbiddenBoundary { after_cell: 23, kind: BoundaryKind::PageOrBankEdge },
    ];
    let split = compare_row(&[6, 7, 8, 14, 15, 16, 22, 23, 24], &boundaries, 160, 16)?;
    if split.dp_spans != vec![6..=7, 8..=15, 16..=23, 24..=24] || split.full_row_clocks.is_some() {
        return Err(format!("boundary guard failed: {split:?}"));
    }
    // Planted boundary crossing must fail closed.
    if validate_spans_legal(std::slice::from_ref(&(14..=17)), &boundaries).is_ok() {
        return Err("planted boundary crossing was accepted".into());
    }
    // 3. Planted shared palette (text ink vs animated lamp) must fail closed.
    validate_palette_isolation(&[1, 2, 3], &[10, 11, 12])?;
    if validate_palette_isolation(&[1, 2, 3], &[3, 11]).is_ok() {
        return Err("planted shared palette index was accepted".into());
    }
    // 4. Planted illegal flip reuse (palette or priority mismatch) must fail closed.
    let base = TileUsage { palette: 1, priority: false, flip_h: false, flip_v: false };
    validate_tile_flip_reuse(base, TileUsage { flip_h: true, ..base })?;
    if validate_tile_flip_reuse(base, TileUsage { palette: 2, flip_h: true, ..base }).is_ok() {
        return Err("planted palette-mismatched flip was accepted".into());
    }
    if validate_tile_flip_reuse(base, TileUsage { priority: true, flip_v: true, ..base }).is_ok() {
        return Err("planted priority-mismatched flip was accepted".into());
    }
    // 5. Planted OAM sprite drop (>32 sprites) and sliver drop (>34 slivers) must fail closed.
    let ok_crowd: Vec<SpriteBox> = (0..12)
        .map(|i| SpriteBox { x: 16 + i * 18, y: 112, width: 16, height: 16 })
        .collect();
    let crowd_peak = validate_oam_scanlines(&ok_crowd)?;
    if crowd_peak.max_sprites != 12 || crowd_peak.max_slivers != 24 {
        return Err(format!("unexpected 12-neighbor OAM peak: {crowd_peak:?}"));
    }
    let too_many_sprites: Vec<SpriteBox> = (0..33)
        .map(|i| SpriteBox { x: (i * 7) as i16, y: 80, width: 8, height: 8 })
        .collect();
    if validate_oam_scanlines(&too_many_sprites).is_ok() {
        return Err("planted 33-sprite scanline was accepted".into());
    }
    let too_many_slivers: Vec<SpriteBox> = (0..18)
        .map(|i| SpriteBox { x: (i * 12) as i16, y: 80, width: 16, height: 16 })
        .collect();
    if validate_oam_scanlines(&too_many_slivers).is_ok() {
        return Err("planted 36-sliver scanline was accepted".into());
    }
    // 6. Explicit 64 KiB VRAM layout checks (A Good Measure + planted overlap).
    let good_measure_vram = [
        VramRegion { name: "BG1_MAP", byte_start: 0x0000, byte_len: 2048 },
        VramRegion { name: "BG1_TILES", byte_start: 0x2000, byte_len: 676 * 32 },
        VramRegion { name: "OBJ_TILES", byte_start: 0xc000, byte_len: 160 * 32 },
    ];
    let gm_bytes = validate_vram_map(&good_measure_vram)?;
    let bad_vram = [
        VramRegion { name: "BG1_TILES", byte_start: 0x2000, byte_len: 0x8000 },
        VramRegion { name: "OBJ_TILES", byte_start: 0x9000, byte_len: 0x2000 },
    ];
    if validate_vram_map(&bad_vram).is_ok() {
        return Err("planted VRAM overlap was accepted".into());
    }
    // 7. Priority scheduler under artificial cosmetic overload + stale epoch + missed deadline.
    let overloaded = schedule_vblank(
        2,
        2_400, // NMI entry + auto-pad + OAM setup
        NTSC_224_SAFE_CLOCKS,
        &[
            QueuedUpdate { id: "stale_act1_reveal", epoch: 1, priority: QueuePriority::WorldCue, clocks: 13_824 },
            QueuedUpdate { id: "pad_ack_caption", epoch: 2, priority: QueuePriority::InputAckAndText, clocks: 1_024 },
            QueuedUpdate { id: "act2_scene_dma", epoch: 2, priority: QueuePriority::WorldCue, clocks: 13_824 },
            QueuedUpdate { id: "oversized_cosmetic", epoch: 2, priority: QueuePriority::Cosmetic, clocks: 45_056 },
        ],
    )?;
    if overloaded.committed != vec!["pad_ack_caption", "act2_scene_dma"]
        || overloaded.deferred != vec!["oversized_cosmetic"]
        || overloaded.dropped_stale != vec!["stale_act1_reveal"]
    {
        return Err(format!("priority queue mismatch: {overloaded:?}"));
    }
    // Next scene epoch receives fresh updates cleanly while old cosmetic stays dropped.
    let next_scene = schedule_vblank(
        3,
        2_400,
        NTSC_224_SAFE_CLOCKS,
        &[
            QueuedUpdate { id: "oversized_cosmetic", epoch: 2, priority: QueuePriority::Cosmetic, clocks: 45_056 },
            QueuedUpdate { id: "fresh_scene3_text", epoch: 3, priority: QueuePriority::InputAckAndText, clocks: 512 },
            QueuedUpdate { id: "fresh_lamp_glow", epoch: 3, priority: QueuePriority::Cosmetic, clocks: 256 },
        ],
    )?;
    if next_scene.committed != vec!["fresh_scene3_text", "fresh_lamp_glow"]
        || next_scene.dropped_stale != vec!["oversized_cosmetic"]
    {
        return Err(format!("next-scene fresh update mismatch: {next_scene:?}"));
    }
    // Planted missed deadline on mandatory input/world work in 239-line mode must fail closed.
    if schedule_vblank(
        4,
        2_400,
        NTSC_239_VBLANK_CLOCKS,
        &[QueuedUpdate {
            id: "impossible_mandatory",
            epoch: 4,
            priority: QueuePriority::WorldCue,
            clocks: 32_000,
        }],
    )
    .is_ok()
    {
        return Err("planted missed 239-line deadline was accepted".into());
    }
    Ok(format!(
        "tile-spans audit passed: DP worked example {} vs separate {} vs full {} clocks; boundary, palette, flip, OAM (32 sprites/34 slivers), 64 KiB VRAM ({gm_bytes} B Good Measure map), stale-epoch, cosmetic-deferral and 239-line deadline hazards all verified",
        ex.dp_clocks,
        ex.separate_clocks,
        ex.full_row_clocks.unwrap()
    ))
}

pub(crate) fn run(args: &[String]) -> Result<String, String> {
    if args.iter().any(|a| a == "--audit") {
        return audit_suite();
    }
    let cost = |flag| {
        crate::flag_value(args, flag)
            .ok_or_else(|| format!("expected {flag} <clocks>"))?
            .parse::<u32>()
            .map_err(|_| format!("invalid {flag}"))
    };
    let setup = cost("--setup")?;
    let per_cell = cost("--cell")?;
    let list =
        crate::flag_value(args, "--dirty").ok_or("expected --dirty <comma-separated indices>")?;
    let cells = if list.is_empty() {
        vec![]
    } else {
        list.split(',')
            .map(|s| s.parse::<usize>().map_err(|_| format!("invalid cell {s}")))
            .collect::<Result<Vec<_>, _>>()?
    };
    let boundaries: Vec<ForbiddenBoundary> = match crate::flag_value(args, "--boundaries") {
        Some(s) if !s.is_empty() => s
            .split(',')
            .map(|t| {
                t.parse::<usize>()
                    .map(|after_cell| ForbiddenBoundary {
                        after_cell,
                        kind: BoundaryKind::PublishedStateBoundary,
                    })
                    .map_err(|_| format!("invalid boundary {t}"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => Vec::new(),
    };
    let cmp = compare_row(&cells, &boundaries, setup, per_cell)?;
    let words: usize = cmp.dp_spans.iter().map(|s| s.end() - s.start() + 1).sum();
    let full = cmp
        .full_row_clocks
        .map_or_else(|| "forbidden".to_string(), |c| format!("{c} clocks"));
    Ok(format!(
        "Input cost model: setup {setup}, cell {per_cell}. Spans {:?}, {words} words, {} clocks; greedy {} clocks; separate {} clocks, full row {full}.",
        cmp.dp_spans, cmp.dp_clocks, cmp.greedy_clocks, cmp.separate_clocks
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_rows_match_every_possible_partition() {
        for mask in 1..256 {
            let cells: Vec<_> = (0..8).filter(|i| mask & (1 << i) != 0).collect();
            for (s, b) in [(0, 5), (3, 7), (4, 2), (48, 16), (u32::MAX, 1)] {
                let spans = fit(&cells, s, b).unwrap();
                let cost = |n: usize, w: usize| u64::from(s) * n as u64 + u64::from(b) * w as u64;
                let actual = cost(
                    spans.len(),
                    spans.iter().map(|r| r.end() - r.start() + 1).sum(),
                );
                let mut best = u64::MAX;
                for cuts in 0..1 << (cells.len() - 1) {
                    let mut words = 1;
                    let mut spans = 1;
                    for (i, pair) in cells.windows(2).enumerate() {
                        if cuts & (1 << i) != 0 {
                            spans += 1;
                            words += 1;
                        } else {
                            words += pair[1] - pair[0];
                        }
                    }
                    best = best.min(cost(spans, words));
                }
                assert_eq!(actual, best);
            }
        }
        assert!(fit(&[], 48, 16).unwrap().is_empty());
        for cells in [&[31, 32][..], &[4, 4], &[3, 1]] {
            assert!(fit(cells, 48, 16).is_err());
        }
    }

    #[test]
    fn scene_packing_audit_catches_every_planted_hazard() {
        let report = audit_suite().unwrap();
        assert!(report.contains("320 vs separate 512 vs full 560"));
    }
}
