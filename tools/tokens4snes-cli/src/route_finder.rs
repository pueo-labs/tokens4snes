//! Route Finder (#70): agentic host toolset that explores, searches, optimizes,
//! and deterministically replays SNES games strictly from public RGB screen
//! observations and ordinary controller inputs (zero hidden WRAM state oracle,
//! zero commercial ROMs, local-only optional planner).
//!
//! Pipeline:
//! 1. Explore: boot cold in `emu::SearchCore`, infer state signatures strictly
//!    from RGB555-quantized framebuffer bands, and construct a route graph.
//! 2. Search: save-state branching BFS over a compact pad action alphabet until
//!    a small screen-only progress manifest goal holds.
//! 3. Optimize (TAS): minimize the discovered input movie frame by frame (gap
//!    shrinking, pulse width trimming, trailing frame cut) against live execution.
//! 4. Play: replay the minimized movie from a fresh cold boot (zero savestates)
//!    and emit an annotated TOOL-ASSISTED timeline deterministic across cores.

use crate::emu::{self, EmuFrame, RgbImage, SearchCore};
use crate::{flag_path, midnight, notice, rombuild, scene_tiles, scratch::Scratch, sfc};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

// Libretro joypad bits
#[path = "route_spec.rs"]
mod spec;
const BTN_B: u16 = 1 << 0;
const BTN_DOWN: u16 = 1 << 5;
const BTN_LEFT: u16 = 1 << 6;
const BTN_RIGHT: u16 = 1 << 7;
const BTN_A: u16 = 1 << 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PadAction {
    pub name: &'static str,
    pub mask: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct RouteEdge {
    pub _from: usize,
    pub _to: usize,
    pub _action: PadAction,
}

#[derive(Clone, Debug)]
pub(crate) struct RouteGraph {
    pub nodes: Vec<[u8; 16]>,
    pub edges: Vec<RouteEdge>,
}

/// Optional local-only model planner endpoint (loopback enforced fail-closed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalPlannerConfig {
    pub endpoint: String,
}

impl LocalPlannerConfig {
    pub(crate) fn parse_local(endpoint: &str) -> Result<Self, String> {
        if endpoint.bytes().any(|b| b <= 0x20 || b == 0x7f)
            || endpoint.contains(['@', '?', '#', '\\'])
        {
            return Err(format!(
                "refusing malformed or userinfo/query planner endpoint {endpoint:?}"
            ));
        }
        let rest = endpoint.strip_prefix("http://").ok_or_else(|| {
            format!("local planner requires http:// loopback URL, got {endpoint:?}")
        })?;
        let authority = rest.split('/').next().unwrap_or("");
        let (host, port_opt) = if let Some(after) = authority.strip_prefix("[::1]") {
            if after.is_empty() {
                ("[::1]", None)
            } else if let Some(port) = after.strip_prefix(':') {
                ("[::1]", Some(port))
            } else {
                return Err(format!(
                    "refusing non-local planner endpoint {endpoint:?}; invalid IPv6 loopback authority"
                ));
            }
        } else if let Some((h, p)) = authority.split_once(':') {
            (h, Some(p))
        } else {
            (authority, None)
        };
        let host_ok = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
        if !host_ok {
            return Err(format!(
                "refusing non-local planner endpoint {endpoint:?}; only localhost / 127.0.0.1 / [::1] allowed"
            ));
        }
        if let Some(port) = port_opt {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "refusing planner endpoint {endpoint:?}; port {port:?} must be numeric"
                ));
            }
            let num: u16 = port.parse().map_err(|_| {
                format!("refusing planner endpoint {endpoint:?}; port {port:?} out of range")
            })?;
            if num == 0 {
                return Err(format!(
                    "refusing planner endpoint {endpoint:?}; port 0 is not allowed"
                ));
            }
        }
        Ok(Self {
            endpoint: endpoint.to_owned(),
        })
    }
}

pub(crate) struct ProgressManifest {
    pub name: &'static str,
    pub state_rows: (usize, usize),
    pub actions: Vec<PadAction>,
    pub boot_settle: u32,
    pub pulse_frames: u32,
    pub settle_frames: u32,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub goal: Box<dyn Fn(&RgbImage) -> bool>,
    pub describe: Box<dyn Fn(&RgbImage) -> String>,
}

#[derive(Clone, Debug)]
pub(crate) struct RouteResult {
    pub name: &'static str,
    pub rom_hash: String,
    pub nodes_explored: usize,
    pub edges_explored: usize,
    pub actions: Vec<PadAction>,
    pub raw_frames: u32,
    pub tas_frames: u32,
    pub cold_verified: bool,
    pub goal_label: String,
    pub timeline: String,
    pub movie: Vec<u16>,
}

/// Deterministic public-screen state signature over a row slice, quantized to
/// 5-bit SNES RGB555 so Snes9x and Mesen-S produce identical state hashes.
fn screen_sig(frame: &EmuFrame, row_range: (usize, usize)) -> Result<[u8; 16], String> {
    let img = emu::crop_black(frame);
    if img.width != 256 || img.height < 224 {
        return Err(format!(
            "unexpected active frame {}x{}",
            img.width, img.height
        ));
    }
    let y0 = (row_range.0 * 8).min(img.height as usize);
    let y1 = (row_range.1 * 8).min(img.height as usize);
    let mut hasher = Sha256::new();
    for y in y0..y1 {
        let base = y * 256;
        for px in &img.rgb[base..base + 256] {
            let q = [px[0] >> 3, px[1] >> 3, px[2] >> 3];
            hasher.update(q);
        }
    }
    let digest = hasher.finalize();
    let mut sig = [0u8; 16];
    sig.copy_from_slice(&digest[..16]);
    Ok(sig)
}

fn has_visible_pixels(frame: &EmuFrame) -> bool {
    let img = emu::crop_black(frame);
    img.width == 256
        && img.height >= 224
        && img.rgb.iter().any(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
}

/// Wait from cold reset until the cartridge presents a visible 256x224 frame,
/// then settle `boot_settle` frames.
fn boot_to_visible(core: &mut SearchCore, boot_settle: u32) -> Result<u32, String> {
    let mut frames = 0u32;
    let mut visible = false;
    for _ in 0..120 {
        core.step(0)?;
        frames += 1;
        if let Ok(fr) = core.frame()
            && has_visible_pixels(&fr)
        {
            visible = true;
            break;
        }
    }
    if !visible {
        return Err("cartridge produced no visible 256x224 screen within 120 boot frames".into());
    }
    for _ in 0..boot_settle {
        core.step(0)?;
        frames += 1;
    }
    Ok(frames)
}

/// Check if an RGB image satisfies the manifest goal predicate.
fn check_goal(frame: &EmuFrame, goal: &dyn Fn(&RgbImage) -> bool) -> bool {
    let img = emu::crop_black(frame);
    img.width == 256 && img.height >= 224 && goal(&img)
}

/// Hash the sorted set of distinct public screen signatures observed along a path
/// so partially-observable games (where reading a clue changes a hidden flag but
/// navigating away restores an earlier screen) distinguish trajectories that have
/// observed new clue screens without ever reading WRAM.
fn obs_history_sig(obs: &std::collections::BTreeSet<[u8; 16]>) -> [u8; 16] {
    let mut hasher = Sha256::new();
    for sig in obs {
        hasher.update(sig);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

/// Explore the screen-state graph via save-state BFS strictly from public pixels.
fn explore_and_search(
    core_path: &Path,
    rom: &[u8],
    manifest: &ProgressManifest,
) -> Result<(RouteGraph, u32, Vec<PadAction>, Vec<u16>), String> {
    let mut sc = SearchCore::open(core_path, rom)?;
    let boot_frames = boot_to_visible(&mut sc, manifest.boot_settle)?;
    let root_frame = sc.frame()?;
    let root_sig = screen_sig(&root_frame, manifest.state_rows)?;
    let root_state = sc.save_state()?;

    let mut root_obs = std::collections::BTreeSet::new();
    root_obs.insert(root_sig);
    let root_key = (root_sig, obs_history_sig(&root_obs));

    let mut graph = RouteGraph {
        nodes: vec![root_sig],
        edges: Vec::new(),
    };
    let mut seen: HashMap<([u8; 16], [u8; 16]), usize> = HashMap::new();
    seen.insert(root_key, 0);

    if check_goal(&root_frame, manifest.goal.as_ref()) {
        let movie = vec![0u16; boot_frames as usize];
        return Ok((graph, boot_frames, Vec::new(), movie));
    }

    // Queue entries: (node_id, depth, savestate, obs_set, action_path)
    type QueueItem = (
        usize,
        usize,
        Vec<u8>,
        std::collections::BTreeSet<[u8; 16]>,
        Vec<PadAction>,
    );
    let mut queue: VecDeque<QueueItem> = VecDeque::new();
    queue.push_back((0, 0, root_state, root_obs, Vec::new()));

    while let Some((node_id, depth, state, obs, path)) = queue.pop_front() {
        if depth >= manifest.max_depth {
            continue;
        }
        for &act in &manifest.actions {
            sc.load_state(&state)?;
            let mut hit_goal = false;
            for _ in 0..manifest.pulse_frames {
                sc.step(act.mask)?;
                if let Ok(fr) = sc.frame()
                    && check_goal(&fr, manifest.goal.as_ref())
                {
                    hit_goal = true;
                    break;
                }
            }
            if !hit_goal {
                for _ in 0..manifest.settle_frames {
                    sc.step(0)?;
                    if let Ok(fr) = sc.frame()
                        && check_goal(&fr, manifest.goal.as_ref())
                    {
                        hit_goal = true;
                        break;
                    }
                }
            }
            let fr = sc.frame()?;
            let sig = screen_sig(&fr, manifest.state_rows)?;
            let mut next_obs = obs.clone();
            next_obs.insert(sig);
            let next_key = (sig, obs_history_sig(&next_obs));
            let is_new = !seen.contains_key(&next_key);
            let next_id = if let Some(&id) = seen.get(&next_key) {
                id
            } else {
                let id = graph.nodes.len();
                seen.insert(next_key, id);
                graph.nodes.push(sig);
                id
            };
            graph.edges.push(RouteEdge {
                _from: node_id,
                _to: next_id,
                _action: act,
            });
            let mut next_path = path.clone();
            next_path.push(act);
            if hit_goal || check_goal(&fr, manifest.goal.as_ref()) {
                let mut movie = vec![0u16; boot_frames as usize];
                for step_act in &next_path {
                    movie.extend(std::iter::repeat_n(
                        step_act.mask,
                        manifest.pulse_frames as usize,
                    ));
                    movie.extend(std::iter::repeat_n(0u16, manifest.settle_frames as usize));
                }
                return Ok((graph, boot_frames, next_path, movie));
            }
            if is_new && graph.nodes.len() <= manifest.max_nodes {
                let next_state = sc.save_state()?;
                queue.push_back((next_id, depth + 1, next_state, next_obs, next_path));
            }
        }
    }

    Err(format!(
        "{}: screen-only BFS exhausted {} nodes (max depth {}) without reaching goal",
        manifest.name,
        graph.nodes.len(),
        manifest.max_depth
    ))
}

#[derive(Clone, Copy, Debug)]
struct Pulse {
    start: usize,
    len: usize,
    mask: u16,
    name: &'static str,
}

fn pulses_to_movie(pulses: &[Pulse], tail: usize) -> Vec<u16> {
    let end = pulses.last().map_or(0, |p| p.start + p.len) + tail;
    let mut movie = vec![0u16; end];
    for p in pulses {
        let stop = (p.start + p.len).min(end);
        movie[p.start..stop].fill(p.mask);
    }
    movie
}

/// Evaluate a candidate movie from a saved frame-0 boot snapshot, returning the
/// earliest 1-based frame on which the public screen reaches the goal.
fn eval_movie_from_reset(
    sc: &mut SearchCore,
    reset_state: &[u8],
    movie: &[u16],
    goal: &dyn Fn(&RgbImage) -> bool,
) -> Result<Option<u32>, String> {
    sc.load_state(reset_state)?;
    for (idx, &mask) in movie.iter().enumerate() {
        sc.step(mask)?;
        if let Ok(fr) = sc.frame()
            && check_goal(&fr, goal)
        {
            return Ok(Some((idx + 1) as u32));
        }
    }
    Ok(None)
}

/// TAS frame-by-frame route minimizer: shrinks idle gaps before every input
/// pulse and trims each pulse width and trailing wait against live execution.
fn optimize_movie(
    core_path: &Path,
    rom: &[u8],
    boot_frames: u32,
    actions: &[PadAction],
    manifest: &ProgressManifest,
) -> Result<(Vec<u16>, Vec<Pulse>, u32, u32), String> {
    let mut sc = SearchCore::open(core_path, rom)?;
    let reset_state = sc.save_state()?;

    let mut pulses = Vec::with_capacity(actions.len());
    let mut cursor = boot_frames as usize;
    for act in actions {
        pulses.push(Pulse {
            start: cursor,
            len: manifest.pulse_frames as usize,
            mask: act.mask,
            name: act.name,
        });
        cursor += (manifest.pulse_frames + manifest.settle_frames) as usize;
    }

    let raw_movie = pulses_to_movie(&pulses, manifest.settle_frames as usize);
    let raw_frames =
        eval_movie_from_reset(&mut sc, &reset_state, &raw_movie, manifest.goal.as_ref())?
            .ok_or_else(|| {
                format!(
                    "{}: discovered raw movie failed replay check",
                    manifest.name
                )
            })?;

    // Pass 1: binary-search each pulse's idle gap earlier (shifting suffix together).
    let tail = manifest.settle_frames as usize;
    for i in 0..pulses.len() {
        let min_start = if i == 0 {
            1
        } else {
            // Keep at least 1 released frame between pulses so edge triggers re-arm cleanly.
            pulses[i - 1].start + pulses[i - 1].len + 1
        };
        let cur_start = pulses[i].start;
        if cur_start <= min_start {
            continue;
        }
        let max_shift = cur_start - min_start;
        let mut lo = 0usize;
        let mut hi = max_shift;
        let mut best_shift = 0usize;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let mut trial = pulses.clone();
            for p in &mut trial[i..] {
                p.start -= mid;
            }
            let cand = pulses_to_movie(&trial, tail);
            if eval_movie_from_reset(&mut sc, &reset_state, &cand, manifest.goal.as_ref())?
                .is_some()
            {
                best_shift = mid;
                lo = mid + 1;
            } else if mid == 0 {
                break;
            } else {
                hi = mid - 1;
            }
        }
        if best_shift > 0 {
            for p in &mut pulses[i..] {
                p.start -= best_shift;
            }
        }
    }

    // Pass 2: trim each pulse's held duration down toward 1 frame.
    for i in 0..pulses.len() {
        let orig_len = pulses[i].len;
        if orig_len <= 1 {
            continue;
        }
        for target_len in 1..orig_len {
            let mut trial = pulses.clone();
            let saved = orig_len - target_len;
            trial[i].len = target_len;
            for p in &mut trial[i + 1..] {
                p.start -= saved;
            }
            let cand = pulses_to_movie(&trial, tail);
            if eval_movie_from_reset(&mut sc, &reset_state, &cand, manifest.goal.as_ref())?
                .is_some()
            {
                pulses = trial;
                break;
            }
        }
    }

    // Pass 3: truncate trailing frames right at the exact goal frame.
    let cand = pulses_to_movie(&pulses, tail);
    let tas_frames = eval_movie_from_reset(&mut sc, &reset_state, &cand, manifest.goal.as_ref())?
        .ok_or_else(|| format!("{}: optimized movie lost goal", manifest.name))?;
    let final_movie = cand[..tas_frames as usize].to_vec();
    Ok((final_movie, pulses, raw_frames, tas_frames))
}

/// Fresh cold-boot deterministic replay of the minimized TAS movie (zero savestates).
fn cold_replay_and_annotate(
    core_path: &Path,
    rom: &[u8],
    movie: &[u16],
    pulses: &[Pulse],
    manifest: &ProgressManifest,
) -> Result<(String, String), String> {
    let mut sc = SearchCore::open(core_path, rom)?;
    let mut timeline = String::new();
    let _ = writeln!(
        timeline,
        "TOOL-ASSISTED (TAS) COLD REPLAY: {} ({} frames)",
        manifest.name,
        movie.len()
    );
    let mut pulse_idx = 0usize;
    let mut reached_at = None;
    let mut final_label = String::new();
    for (f, &mask) in movie.iter().enumerate() {
        sc.step(mask)?;
        if pulse_idx < pulses.len() && f == pulses[pulse_idx].start {
            let p = pulses[pulse_idx];
            let _ = writeln!(
                timeline,
                "  f{:03}..f{:03} : {} (mask ${:04x})",
                p.start,
                p.start + p.len,
                p.name,
                p.mask
            );
            pulse_idx += 1;
        }
        if f + 1 == movie.len() {
            let fr = sc.frame()?;
            let img = emu::crop_black(&fr);
            if (manifest.goal)(&img) {
                reached_at = Some(f + 1);
                final_label = (manifest.describe)(&img);
            }
        }
    }
    let at = reached_at.ok_or_else(|| {
        format!(
            "{}: cold-boot TAS replay did not reach goal at frame {}",
            manifest.name,
            movie.len()
        )
    })?;
    let _ = writeln!(timeline, "  f{at:03}       : GOAL ({final_label})");
    Ok((final_label, timeline))
}

pub(crate) fn run_manifest(
    core_path: &Path,
    rom: &[u8],
    manifest: &ProgressManifest,
) -> Result<RouteResult, String> {
    let (graph, boot_frames, actions, _raw_movie) = explore_and_search(core_path, rom, manifest)?;
    let (tas_movie, pulses, raw_frames, tas_frames) =
        optimize_movie(core_path, rom, boot_frames, &actions, manifest)?;
    if tas_frames >= raw_frames {
        return Err(format!(
            "{}: TAS optimizer failed to shorten route (raw={raw_frames}, tas={tas_frames})",
            manifest.name
        ));
    }
    let (goal_label, timeline) =
        cold_replay_and_annotate(core_path, rom, &tas_movie, &pulses, manifest)?;
    Ok(RouteResult {
        name: manifest.name,
        rom_hash: sfc::sha256_hex(rom)[..12].to_owned(),
        nodes_explored: graph.nodes.len(),
        edges_explored: graph.edges.len(),
        actions,
        raw_frames,
        tas_frames,
        cold_verified: true,
        goal_label,
        timeline,
        movie: tas_movie,
    })
}

// ------------------------------------------------------------ Screen-only manifests for original titles

fn notice_manifest(name: &'static str) -> ProgressManifest {
    ProgressManifest {
        name,
        state_rows: (18, 26),
        actions: vec![
            PadAction {
                name: "A",
                mask: BTN_A,
            },
            PadAction {
                name: "Right",
                mask: BTN_RIGHT,
            },
            PadAction {
                name: "Left",
                mask: BTN_LEFT,
            },
        ],
        boot_settle: 8,
        pulse_frames: 4,
        settle_frames: 8,
        max_depth: 7,
        max_nodes: 256,
        goal: Box::new(|img| scene_tiles::verify_caption(img, 23, "THE KETTLE IS HOME").is_ok()),
        describe: Box::new(|img| {
            if scene_tiles::verify_caption(img, 23, "THE KETTLE IS HOME").is_ok() {
                "THE KETTLE IS HOME".to_owned()
            } else {
                "OPEN".to_owned()
            }
        }),
    }
}

fn ferry_manifest() -> ProgressManifest {
    ProgressManifest {
        name: "morning-ferry-east-pier",
        state_rows: (11, 21),
        actions: vec![
            PadAction {
                name: "Down",
                mask: BTN_DOWN,
            },
            PadAction {
                name: "Right",
                mask: BTN_RIGHT,
            },
            PadAction {
                name: "A",
                mask: BTN_A,
            },
        ],
        boot_settle: 8,
        pulse_frames: 3,
        settle_frames: 5,
        max_depth: 5,
        max_nodes: 80,
        goal: Box::new(|img| {
            crate::morning_ferry::check_ink(img, 16, "BETWEEN TWO OLD PLANKS").is_ok()
        }),
        describe: Box::new(|img| {
            if crate::morning_ferry::check_ink(img, 16, "BETWEEN TWO OLD PLANKS").is_ok() {
                "BOTANIST PIER LETTER".to_owned()
            } else if crate::morning_ferry::check_ink(img, 13, "CAN WE USE THE EAST PIER").is_ok() {
                "PIER QUESTION".to_owned()
            } else {
                "MAIL".to_owned()
            }
        }),
    }
}

fn midnight_manifest() -> ProgressManifest {
    ProgressManifest {
        name: "midnight-signal-en",
        // Rows 16..27 capture only the dialogue/choice box, ignoring the moving
        // lighthouse beam animation in rows 0..15.
        state_rows: (16, 27),
        actions: vec![
            PadAction {
                name: "A",
                mask: BTN_A,
            },
            PadAction {
                name: "Down",
                mask: BTN_DOWN,
            },
            PadAction {
                name: "B",
                mask: BTN_B,
            },
        ],
        boot_settle: 10,
        pulse_frames: 5,
        settle_frames: 12,
        max_depth: 6,
        max_nodes: 48,
        goal: Box::new(|img| scene_tiles::verify_caption(img, 17, "CORRECTION FILED").is_ok()),
        describe: Box::new(|img| {
            if scene_tiles::verify_caption(img, 17, "CORRECTION FILED").is_ok() {
                "CORRECTION FILED".to_owned()
            } else {
                "IN-PROGRESS".to_owned()
            }
        }),
    }
}

fn build_relocated_notice(repo: &Path) -> Result<Vec<u8>, String> {
    let temp = Scratch::new("route-finder-edited")?;
    let proj = temp.path().join("edited-notice");
    fs::create_dir_all(proj.join("cfg")).map_err(|e| e.to_string())?;
    fs::create_dir_all(proj.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(proj.join("examples/notice_board")).map_err(|e| e.to_string())?;
    fs::create_dir_all(proj.join("test/notice")).map_err(|e| e.to_string())?;
    for rel in [
        "cfg/lorom32.cfg",
        "src/hw.inc",
        "src/ppu_init.inc",
        "src/story_runtime.inc",
        "src/scene_live_choose.inc",
        "examples/notice_board/pin.inc",
        "examples/notice_board/rumor.inc",
        "test/notice/rumor-context.txt",
        "test/notice/captions.txt",
    ] {
        fs::copy(repo.join(rel), proj.join(rel)).map_err(|e| format!("copy {rel}: {e}"))?;
    }
    let orig = fs::read_to_string(repo.join("examples/notice_board/notice.s"))
        .map_err(|e| e.to_string())?;
    let edited = orig
        .replacen("    stz z:BOARD", "    lda #2\n    sta z:BOARD", 1)
        .replace("A COPPER HANDLE BY THE LAMP", "KETTLE FOUND BY THE WINDOW.");
    if edited == orig {
        return Err("could not construct the relocated Notice Board edit".into());
    }
    rombuild::publish_file(
        &proj.join("examples/notice_board/notice.s"),
        edited.as_bytes(),
        true,
    )?;
    notice::image(&proj, false)
}

/// Interactive CLI verb: `route-finder --core <libretro.so> [--target notice|notice-edited|midnight] [--local-planner http://127.0.0.1:11434]`.
pub(crate) fn run(args: &[String]) -> Result<String, String> {
    let repo = crate::repo_flag(args)?;
    let core = flag_path(args, "--core").ok_or("expected --core <libretro library>")?;
    if let Some(url) = crate::flag_value(args, "--local-planner") {
        let _cfg = LocalPlannerConfig::parse_local(&url)?;
    }
    let target = crate::flag_value(args, "--target").unwrap_or_else(|| "notice".to_owned());
    let (rom, manifest) = if let Some(external) = spec::load(args)? {
        external
    } else {
        match target.as_str() {
            "notice" => (
                notice::image(&repo, false)?,
                notice_manifest("notice-board"),
            ),
            "morning-ferry" => (
                crate::morning_ferry::build_rom(&repo, false)?,
                ferry_manifest(),
            ),
            "notice-edited" => (
                build_relocated_notice(&repo)?,
                notice_manifest("notice-board-edited"),
            ),
            "midnight" => (
                midnight::scene_image(&repo, None, midnight::Language::English, &[])?,
                midnight_manifest(),
            ),
            other => {
                return Err(format!(
                    "unknown --target {other:?}, expected notice, notice-edited, midnight or morning-ferry"
                ));
            }
        }
    };
    let snap = emu::CoreSnapshot::new(&core)?;
    if let Some(file) = flag_path(args, "--replay") {
        let data = sfc::read_capped(&file, 128 * 1024)?;
        return spec::replay(&snap.path, &rom, &manifest, &data);
    }
    let res = run_manifest(&snap.path, &rom, &manifest)?;
    if let Some(file) = flag_path(args, "--movie-out") {
        crate::rombuild::publish_file(&file, spec::encode(&rom, &res.movie).as_bytes(), false)?;
    }
    Ok(format!(
        "route-finder [TOOL-ASSISTED] {} ({}) goal={} nodes={} edges={} actions={} raw={}f -> tas={}f cold={}\n{}",
        res.name,
        res.rom_hash,
        res.goal_label,
        res.nodes_explored,
        res.edges_explored,
        res.actions.len(),
        res.raw_frames,
        res.tas_frames,
        res.cold_verified,
        res.timeline
    ))
}

/// Dual-core CI gate (`route-finder-check --core <libretro.so>`):
/// Discovers, optimizes, and cold-replays routes strictly from public RGB pixels
/// across Notice Board (baseline), Notice Board (edited ROM, nothing is fitted so it is not a held-out set: a relocated edit requiring
/// a distinct discovered path), and Super Midnight Signal (EN flagship title).
/// Labelled SHA-256 digests of the five cartridges `route-finder-check` searches.
pub(crate) fn rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let midnight = midnight::scene_image(repo, None, midnight::Language::English, &[])?;
    Ok(vec![
        ("notice-board".to_string(), sfc::sha256_hex(&notice::image(repo, false)?)),
        (
            "relocated notice-board".to_string(),
            sfc::sha256_hex(&build_relocated_notice(repo)?),
        ),
        ("midnight-signal EN".to_string(), sfc::sha256_hex(&midnight)),
        (
            "morning-ferry 4 MiB".to_string(),
            sfc::sha256_hex(&crate::morning_ferry::build_rom(repo, false)?),
        ),
        ("low-water".to_string(), sfc::sha256_hex(&crate::low_water::image(repo, false)?)),
    ])
}

pub(crate) fn check(repo: &Path, core: &Path) -> Result<String, String> {
    // Verify loopback-only planner guard fails closed on non-local URLs.
    LocalPlannerConfig::parse_local("http://127.0.0.1:11434/api/generate")?;
    if LocalPlannerConfig::parse_local("https://api.example.com/v1").is_ok() {
        return Err("local planner accepted remote HTTPS endpoint".into());
    }

    let snap = emu::CoreSnapshot::new(core)?;

    // 1. Baseline Notice Board
    let rom_notice = notice::image(repo, false)?;
    let r_base = run_manifest(&snap.path, &rom_notice, &notice_manifest("notice-board"))?;
    if r_base.actions.len() < 4 || r_base.nodes_explored < 5 {
        return Err(format!(
            "baseline Notice Board route too trivial: {r_base:?}"
        ));
    }

    // 2. Edited Notice Board ROM (opening moved to Mira = posting 2)
    let rom_edited = build_relocated_notice(repo)?;
    let r_held = run_manifest(
        &snap.path,
        &rom_edited,
        &notice_manifest("notice-board-edited"),
    )?;
    if r_held.actions == r_base.actions {
        return Err(
            "edited relocated Notice Board reused baseline action path instead of adapting"
                .into(),
        );
    }

    // 3. Second original playable cartridge: Super Midnight Signal (EN archive)
    let rom_midnight = midnight::scene_image(repo, None, midnight::Language::English, &[])?;
    let r_mid = run_manifest(&snap.path, &rom_midnight, &midnight_manifest())?;
    if r_mid.actions.is_empty() || r_mid.nodes_explored < 3 {
        return Err(format!("Midnight Signal route too trivial: {r_mid:?}"));
    }
    let ferry = crate::morning_ferry::build_rom(repo, false)?;
    let mail = run_manifest(&snap.path, &ferry, &ferry_manifest())?;
    if mail.actions.len() != 4 || !mail.cold_verified {
        return Err(format!("unexpected Morning Ferry search result: {mail:?}"));
    }
    let village = crate::low_water::image(repo, false)?;
    let target = spec::parse(spec::VILLAGE, &village)?;
    let year = run_manifest(&snap.path, &village, &target)?;
    let movie = spec::encode(&village, &year.movie);
    spec::replay(&snap.path, &village, &target, movie.as_bytes())?;
    if year.actions.iter().map(|a| a.mask).collect::<Vec<_>>() != [BTN_B, 512, BTN_A, 512] {
        return Err(format!("unexpected village ledger route: {year:?}"));
    }

    Ok(format!(
        "route-finder-check [TOOL-ASSISTED] OK (screen-only RGB555, zero WRAM oracle: notice {} {}->{}f [{} acts, {} nodes], edited ROM {} {}->{}f [{} acts, distinct path], midnight-en {} {}->{}f [{} acts, {} nodes], morning-ferry {} {}->{}f [4 acts, {} nodes], low-water {} {}->{}f [4 acts, {} nodes])",
        r_base.rom_hash,
        r_base.raw_frames,
        r_base.tas_frames,
        r_base.actions.len(),
        r_base.nodes_explored,
        r_held.rom_hash,
        r_held.raw_frames,
        r_held.tas_frames,
        r_held.actions.len(),
        r_mid.rom_hash,
        r_mid.raw_frames,
        r_mid.tas_frames,
        r_mid.actions.len(),
        r_mid.nodes_explored,
        mail.rom_hash,
        mail.raw_frames,
        mail.tas_frames,
        mail.nodes_explored,
        year.rom_hash,
        year.raw_frames,
        year.tas_frames,
        year.nodes_explored,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_planner_guard_allows_only_loopback_endpoints() {
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:11434").is_ok());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1/plan").is_ok());
        assert!(LocalPlannerConfig::parse_local("http://localhost:8080/plan").is_ok());
        assert!(LocalPlannerConfig::parse_local("http://[::1]:11434").is_ok());
        assert!(LocalPlannerConfig::parse_local("http://[::1]/v1").is_ok());
        assert!(LocalPlannerConfig::parse_local("https://127.0.0.1:11434").is_err());
        assert!(LocalPlannerConfig::parse_local("http://10.0.0.5:11434").is_err());
        assert!(LocalPlannerConfig::parse_local("https://api.openai.com/v1").is_err());
        // Reject userinfo SSRF bypasses, malformed ports, queries, and control chars.
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:80@evil.com/").is_err());
        assert!(LocalPlannerConfig::parse_local("http://localhost@evil.com/v1").is_err());
        assert!(LocalPlannerConfig::parse_local("http://[::1]:80@evil.com/").is_err());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:/v1").is_err());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:0/v1").is_err());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:abc/v1").is_err());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:8080?x=1").is_err());
        assert!(LocalPlannerConfig::parse_local("http://127.0.0.1:8080#frag").is_err());
    }
}
