//! Bounded zero-input replays for #19. A ticking animation and a game event
//! are different observations. No additional cartridge instrumentation.
use crate::{emu, measure, measure::ram, sfc, turtle};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, path::Path, time::Instant};

const WARMUP: u32 = 300;
const HISTORY: usize = 64;
const RANGE: &str = "expected --fields 600..20000000";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Game {
    Pond,
    Measure,
}

fn options(args: &[String]) -> Result<(Game, &Path, u32), String> {
    let mut it = args.iter().map(String::as_str);
    let (mut target, mut core, mut fields) = (None, None, None);
    while let Some(key) = it.next() {
        if key == "--json" {
            continue;
        }
        let value = it
            .next()
            .filter(|v| !v.starts_with("--") && !v.is_empty())
            .ok_or_else(|| format!("missing value after {key}"))?;
        match key {
            "--target" if target.is_none() => {
                target = Some(match value {
                    "turtle" => Game::Pond,
                    "good-measure" => Game::Measure,
                    _ => return Err("expected turtle or good-measure".into()),
                })
            }
            "--core" if core.is_none() => core = Some(Path::new(value)),
            "--fields" if fields.is_none() => {
                fields = Some(
                    value
                        .parse::<u32>()
                        .ok()
                        .filter(|n| (600..=20_000_000).contains(n))
                        .ok_or(RANGE)?,
                );
            }
            "--repo-root" => (),
            _ => return Err(format!("unknown or repeated {key}")),
        }
    }
    Ok((
        target.ok_or("missing --target")?,
        core.ok_or("missing --core")?,
        fields.ok_or(RANGE)?,
    ))
}

#[derive(Default)]
struct Audio {
    pairs: u64,
    quiet: u64,
    longest: u64,
    peak: u16,
    rails: u64,
    audible: u64,
}

impl Audio {
    fn add(&mut self, samples: &[[i16; 2]]) {
        self.pairs += samples.len() as u64;
        for &[l, r] in samples {
            let level = l.unsigned_abs().max(r.unsigned_abs());
            self.peak = self.peak.max(level);
            self.rails += u64::from(level >= 32767);
            self.audible += u64::from(level > 32);
            self.quiet = if level <= 32 { self.quiet + 1 } else { 0 };
            self.longest = self.longest.max(self.quiet);
        }
    }
}

#[derive(Default)]
struct Session {
    audio: Audio,
    ticks: u64,
    wraps: u32,
    last_tick: Option<u16>,
    stopped: u32,
    state: Option<[u16; 7]>,
    last_change: u32,
    longest_gap: u32,
    changes: u32,
    events: Sha256,
    scores: VecDeque<[u8; 32]>,
    performances: u32,
    repeats: u32,
    applause: u32,
    startup_audio: u64,
    audible_start: u64,
    returned: u32,
}

impl Session {
    fn observe(
        &mut self,
        game: Game,
        field: u32,
        w: &[u8],
        pcm: &[[i16; 2]],
    ) -> Result<(), String> {
        self.audio.add(pcm);
        // Let the APU boot and the cartridges finish clearing their direct page.
        if field < WARMUP {
            self.startup_audio = self.audio.audible;
            return Ok(());
        }
        if w.len() < ram::END {
            return Err("short work RAM".into());
        }
        let word = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
        let tick = word(if game == Game::Pond { 0x44 } else { 0 });
        if let Some(prev) = self.last_tick.replace(tick) {
            let delta = tick.wrapping_sub(prev);
            self.stopped = if delta == 0 { self.stopped + 1 } else { 0 };
            if self.stopped >= 120 || delta > 2 {
                return Err(format!(
                    "game clock stalled or jumped at field {field} ({prev} to {tick})"
                ));
            }
            self.ticks += u64::from(delta);
            self.wraps += u32::from(tick < prev);
        }
        let state = match game {
            // Position, shore, day, dive, animal loc/mood, cause/clue and fish state.
            // Ignore animation clock (FRAME), simulation clock (SIM_LO/HI) and timer.
            Game::Pond => [
                word(0x40),
                word(0x42),
                word(0x48),
                word(0x72),
                word(0x96),
                word(0x98),
                word(0x9e),
            ],
            Game::Measure => {
                let mode = w[ram::MODE];
                let position = match mode {
                    ram::STAGE_MODE => w[ram::STAGE],
                    ram::YARD_MODE => w[ram::BAND_BAR],
                    ram::CLAP_MODE => 0,
                    _ => {
                        return Err(format!(
                            "unexpected unattended mode {mode} at field {field}"
                        ));
                    }
                };
                if w[ram::EPOCH] == 0 || w[ram::COZY] != 1 {
                    return Err(format!("lost band or cozy mode at field {field}"));
                }
                [mode.into(), position.into(), 0, 0, 0, 0, 0]
            }
        };
        if self.state.is_some() {
            let gap = field - self.last_change;
            self.longest_gap = self.longest_gap.max(gap);
            if game == Game::Measure && gap > 1200 {
                return Err(format!(
                    "no page, bar or mode change for {gap} fields at {field}"
                ));
            }
        }
        if self.state != Some(state) {
            self.changes += u32::from(self.state.is_some());
            self.last_change = field;
            let hashed = if game == Game::Measure { &state[..4] } else { &state[..] };
            for &v in hashed {
                self.events.update(v.to_le_bytes());
            }
            if game == Game::Measure && self.state.map(|s| s[0]) != Some(state[0]) {
                match (self.state.map(|s| s[0] as u8), w[ram::MODE]) {
                    (Some(ram::STAGE_MODE), ram::YARD_MODE) => {
                        self.audible_start = self.audio.audible;
                        // Full compiled score (including arrangement and lyric map).
                        // No seeds, frame counters, unused WRAM or pixels in this key.
                        let key = sfc::sha256_bytes(&w[ram::SONG..ram::SONG + ram::SCORE_BYTES]);
                        self.events.update(key);
                        self.performances += 1;
                        self.repeats += u32::from(self.scores.contains(&key));
                        if self.scores.len() == HISTORY {
                            self.scores.pop_front();
                        }
                        self.scores.push_back(key);
                    }
                    (Some(ram::YARD_MODE), ram::CLAP_MODE) => {
                        if self.audio.audible - self.audible_start < 8000 {
                            return Err(format!("too little audible band audio by field {field}"));
                        }
                        self.applause += 1;
                    }
                    (None, ram::STAGE_MODE) => (),
                    (Some(ram::CLAP_MODE), ram::STAGE_MODE) => {
                        self.returned += 1;
                    }
                    _ => return Err(format!("unexpected concert transition at field {field}")),
                }
            }
            self.state = Some(state);
        }
        Ok(())
    }

    fn report(self, game: Game, fields: u32, fps: f64, rate: f64) -> Result<String, String> {
        let seconds = f64::from(fields) / fps;
        let audio = self.audio;
        let duration = audio.pairs as f64 / rate;
        if audio.pairs == 0 || (duration - seconds).abs() > seconds * 0.01 + 0.1 {
            return Err(format!(
                "PCM duration {duration:.3}s inconsistent with {seconds:.3}s"
            ));
        }
        if game == Game::Pond && fields >= 900 && self.changes < 2 {
            return Err(format!(
                "expected at least 2 unattended pond wildlife events by field {fields}, got {}",
                self.changes
            ));
        }
        if game == Game::Measure && (self.changes == 0 || audio.audible == self.startup_audio) {
            return Err("expected page progress and audio".into());
        }
        if game == Game::Measure && fields >= 16_000 && self.returned == 0 {
            return Err("no completed concert and return to the notebook".into());
        }
        let span = u64::from(fields - WARMUP);
        if self.ticks.abs_diff(span) > span / 20 {
            return Err(format!(
                "game clock drifted, {} ticks in {span} fields",
                self.ticks
            ));
        }
        let digest = sfc::format_sha256(&self.events.finalize().into());
        Ok(format!(
            "fields={fields} fps={fps:.6} emulated_s={seconds:.3} state_from_field={WARMUP} ticks={} wraps={} changes={} longest_gap_fields={} performances={} applause={} returns={} repeat_last_{HISTORY}={} events_sha256={digest}\npcm_hz={rate:.3} stereo_pairs={} peak={} near_rail_pairs={} longest_quiet_pairs={} longest_quiet_s={:.3}",
            self.ticks,
            self.wraps,
            self.changes,
            self.longest_gap,
            self.performances,
            self.applause,
            self.returned,
            self.repeats,
            audio.pairs,
            audio.peak,
            audio.rails,
            audio.longest,
            audio.longest as f64 / rate,
        ))
    }
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let (game, path, fields) = options(args)?;
    let core = emu::CoreSnapshot::new(path)?;
    let rom = match game {
        Game::Pond => turtle::image(repo, &[])?,
        Game::Measure => measure::image(repo)?,
    };
    sfc::preflight(&rom)?;
    let mut session = Session::default();
    let start = Instant::now();
    let (fps, rate) = emu::drive_unattended(&core.path, &rom, fields, &mut |field, w, pcm| {
        session.observe(game, field, w, pcm)
    })?;
    let elapsed = start.elapsed().as_secs_f64();
    let stats = session.report(game, fields, fps, rate)?;
    Ok(format!(
        "watch-check {game:?} model=off pad=0 fresh_boot power={:?} country_byte={} rom_sha256={} core_sha256={} host_s={elapsed:.3}\n{stats}",
        emu::power_on(),
        rom[0x7fd9],
        sfc::sha256_hex(&rom),
        core.sha256
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_request_and_known_carts_only() {
        let parse = |s: &str| {
            let args = s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            options(&args).map(|(game, _, n)| (game, n))
        };
        assert_eq!(
            parse("--core x --fields 600 --target turtle --json"),
            Ok((Game::Pond, 600))
        );
        assert_eq!(
            parse("--target good-measure --fields 20000000 --core y --repo-root z"),
            Ok((Game::Measure, 20_000_000))
        );
        for bad in [
            "--core x --fields 599",
            "--core x --fields 20000001",
            "--fields 600",
            "--core x --fields 600 --fields 601",
            "--fields 600 --core --json",
            "--core x --fields -1",
            "--core x --fields 600 --model-on yes",
            "--core x --fields 600 --target other",
            "--core x --core y --fields 600",
        ] {
            assert!(parse(&format!("--target turtle {bad}")).is_err(), "{bad}");
        }
        assert!(parse("--target other --fields 600 --core x").is_err());
    }

    #[test]
    fn quiet_pcm_is_distinct_from_dropped_pcm_and_runs_span_fields() {
        let mut s = Session::default();
        assert!(
            Session::default()
                .report(Game::Pond, 600, 60., 8000.)
                .is_err()
        );
        s.audio.add(&[[32, -32]; 40_000]);
        s.ticks = 300;
        s.audio.add(&[[0, 0]; 40_000]);
        assert_eq!(s.audio.longest, 80_000);
        assert!(
            s.report(Game::Pond, 600, 60., 8000.)
                .unwrap()
                .contains("longest_quiet_s=10.000")
        );
        let mut a = Audio::default();
        a.add(&[[0, i16::MIN], [i16::MAX, 0], [0, -33], [0, 0]]);
        assert_eq!((a.peak, a.rails, a.longest), (32768, 2, 1));
    }

    #[test]
    fn pond_animation_is_not_an_event_and_rollover_is_not_a_reset() {
        let mut s = Session::default();
        let mut w = [0; ram::END];
        assert!(s.observe(Game::Pond, 300, &[], &[]).is_err());
        for i in 0..=600u32 {
            w[0x44..0x46].copy_from_slice(&u16::MAX.wrapping_add(i as u16).to_le_bytes());
            // Changing simulation clock (SIM_LO/HI) or timer alone must not count as an event.
            w[0x90..0x92].copy_from_slice(&(i as u16).to_le_bytes());
            w[0x9a..0x9c].copy_from_slice(&(i as u16).to_le_bytes());
            s.observe(Game::Pond, 300 + i, &w, &[]).unwrap();
        }
        assert_eq!(
            (s.ticks, s.wraps, s.changes, s.longest_gap),
            (600, 1, 0, 600)
        );
        w[0x96] = 1; // Kingfisher moves to willow -> real wildlife event.
        s.observe(Game::Pond, 901, &w, &[]).unwrap();
        assert_eq!(s.changes, 1);
        for i in 902..1020 {
            s.observe(Game::Pond, i, &w, &[]).unwrap();
        }
        assert!(
            s.observe(Game::Pond, 1020, &w, &[])
                .unwrap_err()
                .contains("stalled")
        );
    }

    fn cozy() -> [u8; ram::END] {
        let mut w = [0; ram::END];
        w[ram::MODE] = ram::STAGE_MODE;
        w[ram::COZY] = 1;
        w[ram::EPOCH] = 1;
        w
    }

    #[test]
    fn catch_silent_or_stuck_performer_even_when_clock_moves() {
        let mut w = cozy();
        let mut s = Session::default();
        for i in 0..=1201u16 {
            w[..2].copy_from_slice(&i.to_le_bytes());
            let result = s.observe(Game::Measure, 300 + u32::from(i), &w, &[]);
            assert_eq!(result.is_err(), i == 1201);
        }
        w[ram::MODE] = ram::REST_MODE;
        assert!(
            Session::default()
                .observe(Game::Measure, 300, &w, &[])
                .is_err()
        );
        w[ram::MODE] = ram::YARD_MODE;
        w[ram::EPOCH] = 0;
        assert!(
            Session::default()
                .observe(Game::Measure, 300, &w, &[])
                .is_err()
        );
        s.changes = 1;
        s.audio.add(&[[0, 0]; 80_000]);
        assert!(
            s.report(Game::Measure, 600, 60., 8000.)
                .unwrap_err()
                .contains("audio")
        );
    }

    #[test]
    fn reject_half_speed_and_startup_noise_masking_a_silent_concert() {
        let mut s = Session {
            ticks: 150,
            ..Session::default()
        };
        s.audio.add(&[[0, 0]; 80_000]);
        assert!(
            s.report(Game::Pond, 600, 60., 8000.)
                .unwrap_err()
                .contains("drifted")
        );
        let mut s = Session::default();
        let mut w = cozy();
        s.observe(Game::Measure, 299, &w, &[[0, 100]; 10_000])
            .unwrap();
        s.observe(Game::Measure, 300, &w, &[]).unwrap();
        w[ram::MODE] = ram::YARD_MODE;
        s.observe(Game::Measure, 301, &w, &[]).unwrap();
        w[ram::MODE] = ram::CLAP_MODE;
        assert!(
            s.observe(Game::Measure, 302, &w, &[])
                .unwrap_err()
                .contains("audible band")
        );
    }

    #[test]
    fn score_history_ignores_seed_and_passage_of_time_and_expires_old_keys() {
        let mut w = cozy();
        let mut s = Session::default();
        let mut f = 300;
        for code in (0..=64u8).chain([0, 0]) {
            w[ram::SONG + ram::SCORE_BYTES - 1] = code;
            w[ram::SONGS] = s.performances as u8;
            w[ram::RECIPE] = f as u8;
            for mode in [
                ram::STAGE_MODE,
                ram::YARD_MODE,
                ram::YARD_MODE,
                ram::CLAP_MODE,
            ] {
                w[ram::MODE] = mode;
                w[..2].copy_from_slice(&(f as u16).to_le_bytes());
                s.observe(Game::Measure, f, &w, &[[0, 100]; 8000]).unwrap();
                f += 1;
            }
        }
        assert_eq!(
            (s.performances, s.applause, s.repeats, s.scores.len()),
            (67, 67, 1, 64)
        );
    }
}
