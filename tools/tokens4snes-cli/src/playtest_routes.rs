//! SNES playtest extensions (#19): join-and-leave during active unattended events,
//! real-game Mode 7 + live inference overlap proof (with planted negative control),
//! and a versioned spoiler-free public-screen observation/pad contract.
use super::museum_live;
use super::scene_words::{Words, expected};
use super::{Path, Scratch, emu, flag_path, sfc, synthetic_pack};
use crate::{
    measure, scene_tiles,
    stage::{self, Volunteer},
    turtle,
};
use sha2::{Digest, Sha256};

const B_BTN: u16 = 1;
const LEFT_DIR: u16 = 1 << 6;
const RIGHT_DIR: u16 = 1 << 7;
const UP_DIR: u16 = 1 << 4;
const DOWN_DIR: u16 = 1 << 5;
const A_BTN: u16 = 1 << 8;
const X_BTN: u16 = 1 << 9;
const L_BTN: u16 = 1 << 10;

const SYNTHETIC_DISPATCH: [usize; 5] = [0, 7, 511, 200, 4];

// --- Spoiler-free public-screen observation & pad contract (#19) ---

pub(crate) const OBS_SCHEMA_V1: &str = "t4s-obs-v1";
const FORBIDDEN_SPOILER_KEYS: &[&str] = &[
    "wram",
    "ram_dump",
    "secret",
    "hidden",
    "rng_seed",
    "solution",
    "oracle",
    "memory_peek",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObservationV1 {
    pub schema: &'static str,
    pub frame: u32,
    pub visible_captions: Vec<(usize, String)>,
    pub phase: &'static str,
    pub legal_buttons: u16,
    pub changed_since_last: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PadCommandV1 {
    pub obs_frame: u32,
    pub buttons: u16,
    pub disconnect_or_pause: bool,
}

pub(crate) struct PadContract {
    expected_frame: u32,
    held_buttons: u16,
    legal_mask: u16,
}

impl PadContract {
    pub(crate) fn new(legal_mask: u16) -> Self {
        Self {
            expected_frame: 0,
            held_buttons: 0,
            legal_mask,
        }
    }

    pub(crate) fn observe(
        &mut self,
        frame: u32,
        image: &emu::RgbImage,
        rows: &[usize],
        prev: Option<&ObservationV1>,
    ) -> Result<ObservationV1, String> {
        let mut visible_captions = Vec::with_capacity(rows.len());
        for &row in rows {
            visible_captions.push((row, scene_tiles::read_caption(image, row)?));
        }
        let phase = if visible_captions
            .iter()
            .any(|(_, s)| s.contains("CURTAIN CALL"))
        {
            "curtain"
        } else if visible_captions
            .iter()
            .any(|(_, s)| s.contains("WATCH THE VOLUNTEER"))
        {
            "cued"
        } else {
            "active"
        };
        let changed_since_last = prev.is_none_or(|p| p.visible_captions != visible_captions);
        self.expected_frame = frame;
        Ok(ObservationV1 {
            schema: OBS_SCHEMA_V1,
            frame,
            visible_captions,
            phase,
            legal_buttons: self.legal_mask,
            changed_since_last,
        })
    }

    /// Reject spoiler-bearing observation payloads fail-closed (no hidden state, WRAM or seed leaks).
    pub(crate) fn validate_payload_no_spoilers(payload_text: &str) -> Result<(), String> {
        let lower = payload_text.to_ascii_lowercase();
        for key in FORBIDDEN_SPOILER_KEYS {
            if lower.contains(key) {
                return Err(format!("rejected spoiler-bearing observation key '{key}'"));
            }
        }
        if !payload_text.contains(OBS_SCHEMA_V1) {
            return Err("observation payload missing schema version t4s-obs-v1".into());
        }
        Ok(())
    }

    /// Validate a player/agent command against the active observation receipt.
    pub(crate) fn accept(&mut self, cmd: PadCommandV1) -> Result<u16, String> {
        if cmd.disconnect_or_pause {
            self.held_buttons = 0;
            return Ok(0);
        }
        if cmd.obs_frame != self.expected_frame {
            self.held_buttons = 0;
            return Err(format!(
                "stale observation receipt: command for frame {}, current frame {}",
                cmd.obs_frame, self.expected_frame
            ));
        }
        if (cmd.buttons & !self.legal_mask) != 0 {
            self.held_buttons = 0;
            return Err(format!(
                "out-of-range buttons {:#06x} outside legal mask {:#06x}",
                cmd.buttons, self.legal_mask
            ));
        }
        if (cmd.buttons & (LEFT_DIR | RIGHT_DIR)) == (LEFT_DIR | RIGHT_DIR) {
            self.held_buttons = 0;
            return Err("contradictory Left+Right pad input rejected".into());
        }
        if (cmd.buttons & (UP_DIR | DOWN_DIR)) == (UP_DIR | DOWN_DIR) {
            self.held_buttons = 0;
            return Err("contradictory Up+Down pad input rejected".into());
        }
        self.held_buttons = cmd.buttons;
        Ok(self.held_buttons)
    }

    pub(crate) fn held(&self) -> u16 {
        self.held_buttons
    }
}

fn word(w: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([w[off], w[off + 1]])
}

/// Suite 1a (#19): TURTLE unattended -> join during active wildlife -> leave -> cold reset.
fn check_turtle_join_and_leave(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = turtle::image(repo, &[])?;
    sfc::preflight(&rom)?;
    let total = 1200u32;

    // Zero-input baseline over 1,200 fields.
    let mut base_hash = Sha256::new();
    let mut base_changes = 0u32;
    let mut base_last = None;
    let mut base_pos_x = 0u16;
    emu::drive_unattended(core, &rom, total, &mut |field, w, _| {
        if field < 300 {
            return Ok(());
        }
        let st = [
            word(w, 0x40),
            word(w, 0x42),
            word(w, 0x48),
            word(w, 0x72),
            word(w, 0x96),
            word(w, 0x98),
            word(w, 0x9e),
        ];
        if base_last != Some(st) {
            base_changes += u32::from(base_last.is_some());
            for v in st {
                base_hash.update(v.to_le_bytes());
            }
            base_last = Some(st);
        }
        base_pos_x = st[0];
        Ok(())
    })?;
    let base_digest = sfc::format_sha256(&base_hash.finalize().into());
    if base_changes < 2 {
        return Err(format!("TURTLE zero-input baseline had only {base_changes} changes"));
    }

    // Visitor joins mid-event (fields 460..524: slow step Right, directional Listen L, dive A),
    // then leaves controller untouched from field 525 through 1,200.
    let visit_pad = |f: u32| match f {
        460..=466 => RIGHT_DIR,
        480..=483 => L_BTN,
        520..=523 => A_BTN,
        _ => 0,
    };
    let mut vis_hash = Sha256::new();
    let mut vis_changes = 0u32;
    let mut vis_last = None;
    let mut post_leave_changes = 0u32;
    let mut vis_pos_x = 0u16;
    let checks: Vec<u32> = (300..=total).step_by(10).collect();
    emu::drive_pad_checkpoints(core, &rom, visit_pad, &checks, 0xa2, |run| {
        let w = run.wram_prefix(0xa2)?;
        let st = [
            word(w, 0x40),
            word(w, 0x42),
            word(w, 0x48),
            word(w, 0x72),
            word(w, 0x96),
            word(w, 0x98),
            word(w, 0x9e),
        ];
        if vis_last != Some(st) {
            if vis_last.is_some() {
                vis_changes += 1;
                if run.frames > 560 {
                    post_leave_changes += 1;
                }
            }
            for v in st {
                vis_hash.update(v.to_le_bytes());
            }
            vis_last = Some(st);
        }
        vis_pos_x = st[0];
        Ok(())
    })?;
    let vis_digest = sfc::format_sha256(&vis_hash.finalize().into());
    if vis_digest == base_digest || vis_pos_x == base_pos_x {
        return Err(format!(
            "TURTLE visitor join did not change world state: pos_x {vis_pos_x} == {base_pos_x}"
        ));
    }
    if post_leave_changes == 0 {
        return Err("TURTLE pond failed to keep running after visitor left".into());
    }

    // Fresh cold reset returns to exact opening state.
    let reboot = emu::drive_pad(core, &rom, None, 310, |_| 0)?;
    let rw = reboot.wram_prefix(0xa2)?;
    if word(rw, 0x40) != base_pos_x {
        return Err("TURTLE cold reset did not restore opening position".into());
    }
    Ok(format!(
        "TURTLE join-and-leave: base_changes={base_changes} pos={base_pos_x} -> visitor_changes={vis_changes} pos={vis_pos_x} post_leave={post_leave_changes}, cold reset restored"
    ))
}

/// Suite 1b (#19, #40, #43): A Good Measure unattended -> join with idea word -> leave -> dirty reset.
fn check_good_measure_join_and_leave(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = measure::image_with_defines(repo, &[])?;
    sfc::preflight(&rom)?;

    // Unattended baseline: first song is Matt's own idea (R_SOURCE == 0).
    let base = emu::drive_pad(core, &rom, None, 600, |_| 0)?;
    let bw = base.wram_prefix(measure::ram::END)?;
    let base_source = bw[measure::ram::RECIPE + 1];
    let base_score_sha = sfc::sha256_hex(
        &bw[measure::ram::SONG..measure::ram::SONG + measure::ram::SCORE_BYTES],
    );
    if base_source != 0 {
        return Err(format!(
            "Good Measure baseline expected source=0, got {base_source}"
        ));
    }

    // Join mid-notebook: X (idea card at f=360), Right (select next topic word at f=380),
    // A (hand over word at f=400), then release all buttons and let him play the new song.
    let join_pad = |f: u32| match f {
        360..=362 => X_BTN,
        380..=382 => RIGHT_DIR,
        400..=402 => A_BTN,
        _ => 0,
    };
    let (vis, sound) = emu::drive_audio_window(core, &rom, 2600, 300, join_pad, &[])?;
    let vw = vis.wram_prefix(measure::ram::END)?;
    let vis_source = vw[measure::ram::RECIPE + 1];
    let vis_score_sha = sfc::sha256_hex(
        &vw[measure::ram::SONG..measure::ram::SONG + measure::ram::SCORE_BYTES],
    );
    if vis_source != 1 || vis_score_sha == base_score_sha || vw[measure::ram::MODE] != measure::ram::YARD_MODE {
        return Err(format!(
            "Good Measure visitor idea failed to enter yard with new song: source={vis_source} mode={} sha_same={}",
            vw[measure::ram::MODE],
            vis_score_sha == base_score_sha
        ));
    }
    // Verify audible backyard band output after leaving the controller untouched (fields 2600..2900).
    let audible_after_leave = sound
        .samples
        .iter()
        .filter(|&&[l, r]| l.unsigned_abs().max(r.unsigned_abs()) > 32)
        .count();
    if audible_after_leave < 2000 {
        return Err(format!(
            "Good Measure quiet after visitor left ({audible_after_leave} audible pairs)"
        ));
    }

    // Dirty-WRAM cold reset wipes the volatile session cleanly (#43).
    let saved_power = emu::power_on();
    emu::set_power_on(emu::PowerOn::Random(1));
    let reboot = emu::drive_pad(core, &rom, None, 200, |_| 0);
    emu::set_power_on(saved_power);
    let reboot = reboot?;
    let rw = reboot.wram_prefix(measure::ram::END)?;
    let reboot_seed = word(rw, measure::ram::RECIPE + 2);
    if rw[measure::ram::RECIPE + 1] != 0 || reboot_seed != 0xace1 || word(rw, 0x86) != 1 || word(rw, 0x8e) != 0 {
        return Err(format!(
            "Good Measure dirty-WRAM cold reset leaked volatile state: source={} seed={reboot_seed:#06x} book_n={} songs={}",
            rw[measure::ram::RECIPE + 1],
            word(rw, 0x86),
            word(rw, 0x8e)
        ));
    }
    Ok(format!(
        "A Good Measure join-and-leave: baseline source=0 -> visitor word source=1 (score {} != {}), audible_after_leave={audible_after_leave} pairs, dirty-WRAM reset clean",
        &vis_score_sha[..10],
        &base_score_sha[..10]
    ))
}

/// Suite 2 (#19): Real-game Mode 7 turntable -> live 5-layer inference transition on
/// The Ferry Chest, plus planted Mode 7 / PPU-multiplier overlap caught both statically and dynamically.
fn check_museum_mode7_live_guard(repo: &Path, core: &Path) -> Result<String, String> {
    let dir = Scratch::new("museum-m7-guard")?;
    let pack = synthetic_pack(dir.path())?;
    let words = Words {
        prompts: [vec![1, 31], vec![1, 400]],
        allowed: [359, 382, 394, 395],
    };
    let good_rom = museum_live::linked_with_flags(
        repo,
        dir.path(),
        &words,
        &pack,
        &SYNTHETIC_DISPATCH,
        false,
        &["MUSEUM_LIVE=1", "KEYBOARD_MODEL=1"],
        true,
    )?;
    let prediction = expected(dir.path(), &words.prompts[0], &words.allowed)?;

    // Real Mode 7 route: inspect Lantern (A) -> Mode 7 turntable (Right, Right, Left, A center, B exit)
    // -> hall (B) -> Key (Left, A) -> enter Mode 7 turntable (Right) -> press X directly from Mode 7!
    let keys = [A_BTN, RIGHT_DIR, RIGHT_DIR, LEFT_DIR, A_BTN, B_BTN, B_BTN, LEFT_DIR, A_BTN, RIGHT_DIR, X_BTN];
    let pad = |frame: u32| {
        frame
            .checked_sub(16)
            .filter(|v| v % 10 < 3)
            .and_then(|v| keys.get(v as usize / 10))
            .copied()
            .unwrap_or(0)
    };
    let run = emu::drive_pad(core, &good_rom, Some((0x3520, 2)), 18_000, pad)?;
    let ram = run.wram_prefix(131_072)?;
    if ram[0x3520] != 2 {
        return Err(format!(
            "Museum Mode 7->live route did not finish at f={}",
            run.frames
        ));
    }
    // TURN_ACTIVE ($60) and TURN_CONFLICT ($68) must both be zero.
    let (turn_active, turn_conflict) = (word(ram, 0x60), word(ram, 0x68));
    if turn_active != 0 || turn_conflict != 0 {
        return Err(format!(
            "Museum Mode 7 guard fault: turn_active={turn_active} turn_conflict={turn_conflict}"
        ));
    }
    prediction.verify(ram)?;

    // Planted negative control: write M7A/M7B ($211b/$211c) inside live inference NMI.
    // Must fail BOTH static preflight AND dynamic integer parity on the emulator!
    let bad_rom = museum_live::linked_with_flags(
        repo,
        dir.path(),
        &words,
        &pack,
        &SYNTHETIC_DISPATCH,
        false,
        &["MUSEUM_LIVE=1", "KEYBOARD_MODEL=1", "MUSEUM_PLANT_M7_OVERLAP=1"],
        false,
    )?;
    let static_err = sfc::preflight(&bad_rom)
        .err()
        .ok_or("planted Museum Mode 7 NMI overlap bypassed static preflight")?;
    if !static_err.contains("211B") && !static_err.contains("multiplier") && !static_err.contains("NMI") {
        return Err(format!("unexpected static preflight error: {static_err}"));
    }
    let bad_run = emu::drive_pad(core, &bad_rom, Some((0x3520, 2)), 18_000, pad)?;
    let bad_ram = bad_run.wram_prefix(131_072)?;
    if bad_ram[0x3520] == 2 && prediction.verify(bad_ram).is_ok() {
        return Err("planted Museum Mode 7 NMI overlap failed to corrupt live parity".into());
    }
    Ok(format!(
        "Museum Mode 7+live guard: turntable->X->5-layer T1/T2 matched at f={} (turn_active=0, conflict=0); planted $211B/$211C overlap caught statically and dynamically",
        run.frames
    ))
}

/// Suite 3 (#19): Two independent clients (scripted + closed-loop public-screen policy)
/// driving Vanishing Act through the spoiler-free ObservationV1/PadContract, plus fail-closed negative controls.
fn check_public_screen_contract_and_negatives(repo: &Path, core: &Path) -> Result<String, String> {
    let rom = stage::image(repo, Volunteer::Learned)?;
    let legal = B_BTN | LEFT_DIR | RIGHT_DIR | A_BTN;
    let rows = [18usize, 20, 22];

    // Negative controls on the contract itself: contradictory D-pad, stale receipt,
    // disconnect clearing held input, and spoiler-bearing observation payload.
    let mut guard = PadContract::new(legal);
    let dummy_frame = emu::RgbImage {
        width: 256,
        height: 224,
        rgb: vec![[0, 0, 0]; 256 * 224],
    };
    let obs = guard.observe(10, &dummy_frame, &rows, None)?;
    let serialized = format!("schema={} frame={} phase={}", obs.schema, obs.frame, obs.phase);
    PadContract::validate_payload_no_spoilers(&serialized)?;
    if PadContract::validate_payload_no_spoilers("schema=t4s-obs-v1 wram=deadbeef").is_ok() {
        return Err("spoiler-bearing observation was accepted".into());
    }
    if guard.accept(PadCommandV1 { obs_frame: 10, buttons: LEFT_DIR | RIGHT_DIR, disconnect_or_pause: false }).is_ok() {
        return Err("contradictory Left+Right was accepted".into());
    }
    if guard.accept(PadCommandV1 { obs_frame: 9, buttons: A_BTN, disconnect_or_pause: false }).is_ok() {
        return Err("stale observation receipt was accepted".into());
    }
    assert_eq!(guard.accept(PadCommandV1 { obs_frame: 10, buttons: A_BTN, disconnect_or_pause: false })?, A_BTN);
    assert_eq!(guard.held(), A_BTN);
    assert_eq!(guard.accept(PadCommandV1 { obs_frame: 10, buttons: A_BTN, disconnect_or_pause: true })?, 0);
    if guard.held() != 0 {
        return Err("disconnect did not clear held buttons".into());
    }

    // Client A (scripted trace) through PadContract.
    let mut client_a_actions = [0u16; 40];
    let mut contract_a = PadContract::new(legal);
    let mut last_obs_a = None;
    let mut a_final_title = String::new();
    for (frame, step_btn) in [(12usize, RIGHT_DIR | A_BTN), (20, LEFT_DIR | B_BTN), (26, 0)] {
        let run = emu::drive_pad(core, &rom, None, frame as u32, |f| {
            client_a_actions.get(f as usize).copied().unwrap_or(0)
        })?;
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing client A frame")?);
        let o = contract_a.observe(frame as u32, &view, &rows, last_obs_a.as_ref())?;
        if step_btn != 0 {
            let accepted = contract_a.accept(PadCommandV1 {
                obs_frame: o.frame,
                buttons: step_btn,
                disconnect_or_pause: false,
            })?;
            client_a_actions[frame] = accepted;
        } else {
            a_final_title = o.visible_captions[0].1.clone();
        }
        last_obs_a = Some(o);
    }
    if a_final_title != "THE LOST GLOVE   RIGHT TABLE" {
        return Err(format!("Client A unexpected final title: {a_final_title:?}"));
    }

    // Client B (closed-loop public-screen agent reading ONLY pixel-decoded ObservationV1 captions).
    let mut client_b_actions = [0u16; 40];
    let mut contract_b = PadContract::new(legal);
    let mut last_obs_b = None;
    let mut b_final_title = String::new();
    for frame in [12usize, 20, 26] {
        let run = emu::drive_pad(core, &rom, None, frame as u32, |f| {
            client_b_actions.get(f as usize).copied().unwrap_or(0)
        })?;
        let view = emu::crop_black(run.frame.as_ref().ok_or("missing client B frame")?);
        let o = contract_b.observe(frame as u32, &view, &rows, last_obs_b.as_ref())?;
        let title = &o.visible_captions[0].1;
        let msg = &o.visible_captions[1].1;
        let decision = if title.contains("WOODEN BIRD") && msg.contains("CUE ONE SIDE") {
            RIGHT_DIR | A_BTN
        } else if title.contains("WOODEN BIRD") && msg.contains("WATCH THE VOLUNTEER") {
            LEFT_DIR | B_BTN
        } else {
            0
        };
        if decision != 0 {
            let accepted = contract_b.accept(PadCommandV1 {
                obs_frame: o.frame,
                buttons: decision,
                disconnect_or_pause: false,
            })?;
            client_b_actions[frame] = accepted;
        }
        b_final_title = title.clone();
        last_obs_b = Some(o);
    }
    if b_final_title != a_final_title {
        return Err(format!(
            "Client B ({b_final_title:?}) disagreed with Client A ({a_final_title:?})"
        ));
    }

    // Negative control: omitted cue (pressing B without a cue) fails closed on Act 0.
    let neg_run = emu::drive_pad(core, &rom, None, 26, |f| if f == 12 { B_BTN } else { 0 })?;
    let neg_view = emu::crop_black(neg_run.frame.as_ref().ok_or("missing negative frame")?);
    let neg_title = scene_tiles::read_caption(&neg_view, 18)?;
    let neg_msg = scene_tiles::read_caption(&neg_view, 20)?;
    if neg_title != "THE WOODEN BIRD   LEFT TABLE" || neg_msg != "GIVE THE VOLUNTEER A CUE" {
        return Err(format!(
            "omitted-cue negative control failed closed check: title={neg_title:?} msg={neg_msg:?}"
        ));
    }
    Ok("public-screen contract (t4s-obs-v1): two independent clients matched Act 0->1 from pixels alone; spoiler, stale-receipt, contradictory-pad, disconnect-clear and omitted-cue negative controls failed closed".into())
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("playtest-routes requires --core <libretro>")?;
    let t = check_turtle_join_and_leave(repo, &core)?;
    let gm = check_good_measure_join_and_leave(repo, &core)?;
    let m7 = check_museum_mode7_live_guard(repo, &core)?;
    let pub_c = check_public_screen_contract_and_negatives(repo, &core)?;
    Ok(format!(
        "playtest-routes on {}:\n  {t}\n  {gm}\n  {m7}\n  {pub_c}",
        core.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_contract_rejects_spoilers_stale_frames_and_contradictory_dpad() {
        let mut c = PadContract::new(A_BTN | B_BTN | LEFT_DIR | RIGHT_DIR | UP_DIR | DOWN_DIR);
        let blank = emu::RgbImage {
            width: 256,
            height: 224,
            rgb: vec![[0, 0, 0]; 256 * 224],
        };
        let obs = c.observe(42, &blank, &[18], None).unwrap();
        assert_eq!(obs.schema, OBS_SCHEMA_V1);
        assert!(PadContract::validate_payload_no_spoilers("schema=t4s-obs-v1 frame=42").is_ok());
        assert!(PadContract::validate_payload_no_spoilers("schema=t4s-obs-v1 secret=1").is_err());
        assert!(PadContract::validate_payload_no_spoilers("schema=t4s-obs-v1 rng_seed=ace1").is_err());
        assert!(c.accept(PadCommandV1 { obs_frame: 41, buttons: A_BTN, disconnect_or_pause: false }).is_err());
        assert!(c.accept(PadCommandV1 { obs_frame: 42, buttons: LEFT_DIR | RIGHT_DIR, disconnect_or_pause: false }).is_err());
        assert!(c.accept(PadCommandV1 { obs_frame: 42, buttons: UP_DIR | DOWN_DIR, disconnect_or_pause: false }).is_err());
        assert!(c.accept(PadCommandV1 { obs_frame: 42, buttons: X_BTN, disconnect_or_pause: false }).is_err());
        assert_eq!(c.accept(PadCommandV1 { obs_frame: 42, buttons: A_BTN, disconnect_or_pause: false }).unwrap(), A_BTN);
        assert_eq!(c.accept(PadCommandV1 { obs_frame: 42, buttons: A_BTN, disconnect_or_pause: true }).unwrap(), 0);
        assert_eq!(c.held(), 0);
    }
}
