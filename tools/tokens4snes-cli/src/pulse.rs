//! Eight-bar stock groovebox. The SPC700 clocks the entire arrangement.
use crate::{emu, flag_path, rombuild, scene_tiles, sfc, sound, voice};
use std::{fmt::Write, path::Path};
#[path = "pulse_art.rs"]
mod art;
#[path = "pulse_jam.rs"]
mod jam;
const AUDIO: &[u8] = b"TOKENS4SNES-AUDIO\0";
const ART: &[u8] = b"PULSE-DECK-ART\0";
const ROOTS: [usize; 8] = [0, 0, 3, 5, 0, 7, 5, 3];
const STEPS: [u16; 13] = [
    1024, 1085, 1149, 1218, 1290, 1367, 1448, 1534, 1625, 1722, 1825, 1933, 2048,
];

fn keys(i: usize, answer: bool, breaks: bool) -> u8 {
    let (bar, s) = (i / 16, i % 16);
    let kick = matches!(s, 0 | 8) || (s == 10 && bar % 2 == 1) || (s == 14 && bar == 7);
    let bass = matches!(s, 0 | 3 | 6 | 10 | 14) || (s == 13 && bar == 3);
    let hat = matches!(s, 2 | 6 | 10 | 14) || (s == 15 && bar % 2 == 1);
    let glass = if answer {
        matches!(s, 3 | 7 | 11 | 14) || (s == 15 && bar % 2 == 1)
    } else {
        matches!(s, 4 | 12) || (s == 15 && bar == 7)
    };
    let kick = if breaks {
        matches!(s, 0 | 7 | 10) || (bar % 2 == 1 && s == 13)
    } else {
        kick
    };
    let hat = if breaks {
        matches!(s, 2 | 4 | 6 | 11 | 14) || (bar % 2 == 1 && s == 15)
    } else {
        hat
    };
    let glass = if breaks && !answer {
        matches!(s, 4 | 12) || (s == 9 && bar % 2 == 0)
    } else {
        glass
    };
    u8::from(kick) | u8::from(bass) << 1 | u8::from(hat) << 2 | u8::from(glass) << 3
}
fn pitch(i: usize, answer: bool) -> u16 {
    let (bar, s) = (i / 16, i % 16);
    let degree = if answer && matches!(s, 10 | 14) {
        7
    } else if s == 6 {
        5
    } else {
        0
    };
    let n = ROOTS[bar] + degree;
    STEPS[n % 12] << (n / 12)
}
fn triangle(t: usize, period: usize) -> i32 {
    let x = (t % period) * 1024 / period;
    if x < 256 {
        x as i32
    } else if x < 768 {
        512 - x as i32
    } else {
        x as i32 - 1024
    }
}
fn sample(id: usize) -> Vec<u8> {
    let n = [768, 1408, 448, 1152][id];
    let mut noise = 0xace1u16;
    let mut last = 0;
    let mut phase = 0;
    let mut pcm = vec![0i16; n];
    for (i, out) in pcm.iter_mut().enumerate() {
        let tail = (n - i) as i32;
        noise = (noise >> 1) ^ (0xb400 & 0u16.wrapping_sub(noise & 1));
        let grain = i32::from(noise as i16) / 4;
        let high = grain - last;
        last = grain;
        phase += if i < 128 { 15 - i / 12 } else { 4 };
        let wave = match id {
            0 => triangle(phase, 512) * 80,
            1 => triangle(i, 96) * 49 + triangle(i * 2, 96) * 11,
            2 => high,
            _ => triangle(i, 36) * 32 + triangle(i, 15) * 17 + triangle(i, 11) * 8,
        };
        let v = wave * tail / n as i32 * tail / n as i32;
        *out = (v * i.min(8) as i32 / 8) as i16;
    }
    let mut b: Vec<u8> = pcm.chunks(16).flat_map(|row| voice::block(row).0).collect();
    b.extend([1, 0, 0, 0, 0, 0, 0, 0, 0]);
    b
}
pub(crate) fn four_voice_setup(pans: [(u8, u8); 4]) -> String {
    let mut setup = String::from("clrp\n");
    let mut dsp =
        |reg: u8, value: u8| writeln!(setup, "mov $f2,#${reg:02x}\nmov $f3,#${value:02x}").unwrap();
    // Reset leaves FLG muted with echo writes off, so an undefined power-on
    // ESA never overwrites code or samples. Zero EVOL and EDL while muted,
    // then unmute, so the power-on ring never reaches the output.
    for (reg, val) in [
        (0x2c, 0),
        (0x3c, 0),
        (0x7d, 0),
        (0x6c, 0x20),
        (0x0c, 104),
        (0x1c, 104),
        (0x5d, 5),
        (0x2d, 0),
        (0x3d, 0),
        (0x4d, 0),
        (0x5c, 0),
    ] {
        dsp(reg, val);
    }
    for (id, (l, r)) in pans.into_iter().enumerate() {
        for (reg, v) in [
            (0, l),
            (1, r),
            (2, 0),
            (3, 4),
            (4, id as u8),
            (5, 0),
            (7, 102),
        ] {
            dsp(id as u8 * 16 + reg, v);
        }
    }
    setup
}
pub(crate) fn bank(echo: bool) -> Result<Vec<u8>, String> {
    arrange(echo, false)
}
fn arrange(echo: bool, duet: bool) -> Result<Vec<u8>, String> {
    let mut setup = four_voice_setup([(84, 84), (86, 54), (42, 53), (0, 83)]);
    let step = include_str!("../../../src/audio/pulse_step.spcasm");
    let echo_step;
    let step = if echo {
        setup.push_str("call $1c00\n");
        echo_step = format!("call $1d00\n{step}");
        &echo_step
    } else {
        step
    };
    let mut clock = include_str!("../../../src/audio/pulse_clock.spcasm").to_owned();
    if duet {
        setup.push_str("call $1c00\n");
        for (hook, code) in [
            ("; jam command", "call $1b20"),
            ("; jam step", "call $1a00"),
        ] {
            if clock.matches(hook).count() != 1 {
                return Err(format!("missing or duplicate Pulse Deck hook {hook}"));
            }
            clock = clock.replace(hook, code);
        }
    }
    setup.push_str("ret\n");
    let mut b = vec![0u8; 0x0f00];
    for (at, src) in [(0, clock.as_str()), (0x100, setup.as_str()), (0x200, step)] {
        let p = sound::assemble(src)?;
        if p.len() > 0x100 {
            return Err(format!(
                "Pulse Deck program at ${:04x} is {} bytes and overlaps the next page",
                at + 0x200,
                p.len()
            ));
        }
        b[at..at + p.len()].copy_from_slice(&p);
    }
    // Pitch tables share identical values across all voicings. Only the
    // final four-voice trigger mask needs the eight choices per score step.
    for group in 0..4 {
        let page = 0x0d00 + group * 256;
        let merge = if duet { "or a,$15\n" } else { "" };
        let select = format!("mov a,${page:04x}+x\n{merge}mov $f2,#$4c\nmov $f3,a\nret\n");
        let code = sound::assemble(&select)?;
        let at = 0x600 + group * 64; // ARAM $0800..$08ff
        b[at..at + code.len()].copy_from_slice(&code);
    }
    for i in 0..128 {
        b[0x400 + i] = u8::from(i % 16 == 0);
        b[0x480 + i] = ((i % 32) * 8 + 7) as u8;
        b[0x780 + i] = (i * 2 + 1) as u8;
        let glass = 2 * STEPS[[0, 3, 7, 10][(i / 4 + i / 16) % 4]];
        b[0x800 + i] = glass as u8;
        b[0x880 + i] = (glass >> 8) as u8;
        for v in 0..2 {
            let bass = pitch(i, v == 1);
            b[0x900 + i * 2 + v] = bass as u8;
            b[0xa00 + i * 2 + v] = (bass >> 8) as u8;
        }
        for mode in 0..8 {
            b[0xb00 + i * 8 + mode] = keys(i, mode & 1 != 0, mode & 4 != 0);
        }
    }
    for mode in 0..8 {
        b[0x500 + mode] = (7 - mode) as u8;
        b[0x508 + mode] = u8::from(mode & 2 == 0);
    }
    for id in 0..4 {
        let where_ = (b.len() + 0x200) as u16;
        let d = 0x300 + id * 4;
        b[d..d + 2].copy_from_slice(&where_.to_le_bytes());
        b[d + 2..d + 4].copy_from_slice(&where_.to_le_bytes());
        b.extend(sample(id));
    }
    if echo {
        let program = sound::assemble(include_str!("../../../src/audio/pulse_echo.spcasm"))?;
        let enable = sound::assemble(include_str!("../../../src/audio/pulse_echo_send.spcasm"))?;
        if b.len() + 0x200 > 0x1c00 || program.len() > 0x100 || enable.len() > 0x100 {
            return Err("Pulse Deck sample bank overlaps echo code or delay line".into());
        }
        b.resize(0x3000 - 0x200, 0);
        b[0x1a00..0x1a00 + program.len()].copy_from_slice(&program);
        b[0x1b00..0x1b00 + enable.len()].copy_from_slice(&enable);
    }
    if duet {
        jam::install(&mut b)?;
    }
    b.resize(b.len().next_multiple_of(16), 0);
    Ok(b)
}
pub(crate) fn put(rom: &mut [u8], marker: &[u8], payload: &[u8]) -> Result<(), String> {
    let at = rom
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or("missing Pulse Deck slot")?
        + marker.len();
    rom.get_mut(at..at + payload.len())
        .ok_or("Pulse Deck payload exceeds ROM")?
        .copy_from_slice(payload);
    Ok(())
}
pub(crate) fn image_bytes(repo: &Path, echo: bool) -> Result<Vec<u8>, String> {
    image(repo, echo, false).map(|(rom, _)| rom)
}

fn image(repo: &Path, echo: bool, duet: bool) -> Result<(Vec<u8>, usize), String> {
    let apu = if duet {
        arrange(false, true)?
    } else {
        bank(echo)?
    };
    let (mut gfx, map, tiles) = if duet {
        art::panel(false, true)
    } else {
        art::build(echo)
    };
    let size = format!("APU_IMAGE_BYTES={}", apu.len());
    let count = format!("TILE_BYTES={}", tiles.len());
    let mut flags = vec![size.as_str(), count.as_str()];
    if duet {
        flags.push("JAM_GAME");
    }
    let mut rom = rombuild::diagnostic(repo, "examples/pulse_deck/deck.s", &flags, ART)?;
    gfx.extend(map);
    for mode in 0..8 {
        for bar in 0..8 {
            for part in 0..4 {
                for s in 0..16 {
                    let i = bar * 16 + s;
                    let hit = keys(i, mode & 1 != 0, mode & 4 != 0) & (1 << part) != 0;
                    gfx.push(if hit {
                        if part == 1 && mode & 2 != 0 && matches!(s, 10 | 14) {
                            3
                        } else {
                            2
                        }
                    } else if s % 4 == 0 {
                        4
                    } else {
                        1
                    });
                }
            }
        }
    }
    gfx.extend(tiles);
    put(&mut rom, ART, &gfx)?;
    put(&mut rom, AUDIO, &apu)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok((rom, apu.len()))
}
pub(crate) fn run(repo: &Path, args: &[String], check: bool) -> Result<String, String> {
    let echo = args.iter().any(|arg| arg == "--echo");
    let duet = args.iter().any(|a| a == "--jam");
    if duet && echo {
        return Err("choose either Jam or Glass Echo".into());
    }
    let (rom, aram) = image(repo, echo, duet)?;
    let digest = sfc::sha256_hex(&rom);
    if !check {
        let file = flag_path(args, "--out").unwrap_or_else(|| {
            repo.join(if duet {
                "build/pulse-deck-jam.sfc"
            } else if echo {
                "build/pulse-deck-echo.sfc"
            } else {
                "build/pulse-deck.sfc"
            })
        });
        if file.extension().and_then(|s| s.to_str()) != Some("sfc") {
            return Err("expected .sfc output".into());
        }
        if !args.iter().any(|a| a == "--dry-run") {
            rombuild::publish_file(&file, &rom, args.iter().any(|a| a == "--force"))?;
        }
        return Ok(format!(
            "Super Pulse Deck, 32 KiB LoROM, {aram} uploaded ARAM bytes, SHA256 {digest}"
        ));
    }
    if echo {
        return check_echo(args, &rom, &digest);
    }
    if duet {
        return jam::check(args, &rom, &digest);
    }
    check_game(args, &rom, aram, &digest)
}
fn check_echo(args: &[String], rom: &[u8], digest: &str) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("pulse-check needs --core")?;
    let fields = 175usize;
    let capture = flag_path(args, "--capture");
    let views = &[100][..];
    let (performance, wet) = emu::drive_audio_views(&core, rom, fields as u32, |_| 0, views)?;
    let (steps, sampled) = events(&performance)?;
    let boot = fields
        .checked_sub(sampled)
        .ok_or("invalid echo boot field")?;
    let start = steps
        .iter()
        .find(|s| s.1 == 4)
        .ok_or("echo send never opened")?
        .0
        + boot;
    let mut control = rom.to_vec();
    let code = sound::assemble(include_str!("../../../src/audio/pulse_echo.spcasm"))?;
    let at = rom
        .windows(code.len())
        .position(|w| w == code)
        .ok_or("missing echo setup")?;
    let send = sound::assemble("mov $f2,#$4d\nmov $f3,#$08\nret")?;
    if !code.ends_with(&send) {
        return Err("missing glass echo send".into());
    }
    control[at + code.len() - 3] = 0; // immediate value written to DSP EON
    sfc::fix_lorom_checksum(&mut control)?;
    sfc::preflight(&control)?;
    let (dry_run, dry) = emu::drive_audio(&core, &control, fields as u32, |_| 0)?;
    if events(&dry_run)? != (steps.clone(), sampled)
        || steps.len() < 16
        || wet.ends != dry.ends
        || wet.samples.len() != dry.samples.len()
    {
        return Err("dry control changed playback timing".into());
    }
    let change = differences(&wet, &dry, start + 4, fields - 1, 2)?;
    let first = wet
        .samples
        .iter()
        .zip(&dry.samples)
        .position(|(a, b)| i32::from(a[1]).abs_diff(i32::from(b[1])) > 2)
        .ok_or("echo produced no delayed glass")?;
    let first_field = wet.ends.partition_point(|&end| end <= first);
    if change[0] != 0
        || change[1] < 500
        || first_field.abs_diff(start + 2) > 2
        || differences(&wet, &dry, 1, start.saturating_sub(1), 0)? != [0, 0]
    {
        return Err(format!(
            "echo route differs: step four field {start}, first echo {first_field}, changed samples {change:?}"
        ));
    }
    // Isolate the dry glass instrument with the same clocks and mixing levels.
    // Change only its KON bit in all eight score rows at each of 128 steps.
    let apu = control
        .windows(AUDIO.len())
        .position(|w| w == AUDIO)
        .ok_or("missing pulse upload")?
        + AUDIO.len();
    for mask in &mut control[apu + 0xb00..apu + 0xf00] {
        *mask &= !8;
    }
    sfc::fix_lorom_checksum(&mut control)?;
    let (muted_run, muted) = emu::drive_audio(&core, &control, fields as u32, |_| 0)?;
    if events(&muted_run)? != (steps.clone(), sampled)
        || wet.ends != muted.ends
        || wet.samples.len() != muted.samples.len()
    {
        return Err("glass control changed playback timing".into());
    }
    let echo_signal = |i: usize| f64::from(wet.samples[i][1]) - f64::from(dry.samples[i][1]);
    let glass_signal = |i: usize| f64::from(dry.samples[i][1]) - f64::from(muted.samples[i][1]);
    let correlation = |lag: usize| {
        let (mut cross, mut a, mut b) = (0., 0., 0.);
        for i in (wet.ends[start + 5]..wet.samples.len()).step_by(4) {
            let x = glass_signal(i - lag);
            let y = echo_signal(i);
            cross += x * y;
            a += x * x;
            b += y * y;
        }
        cross / (a * b).sqrt()
    };
    let nominal = (wet.sample_rate * 0.032).round() as usize;
    let (lag, agreement) = (nominal - 64..=nominal + 64)
        .map(|lag| (lag, correlation(lag)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or("empty echo delay range")?;
    let immediate = correlation(0);
    if !agreement.is_finite()
        || !immediate.is_finite()
        || agreement < 0.90
        || lag.abs_diff(nominal) > 12
        || agreement - immediate < 0.5
    {
        return Err(format!(
            "unexpected glass echo delay {lag} pairs versus {nominal}, waveform correlation {agreement:.5} versus {immediate:.5} immediate"
        ));
    }
    let (_, frame) = wet.views.first().ok_or("missing echo performance screen")?;
    verify_faceplate(&emu::crop_black(frame), true)?;
    if let Some(path) = capture {
        scene_tiles::publish_capture(&emu::crop_black(frame), &path)?;
    }
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&wet, &path)?;
    }
    Ok(format!(
        "Pulse Deck glass echo {digest}, cleared 4096-byte delay at $2000. {} equal step reports, score step four field {start}, first delayed sample field {first_field}, left/right changed samples {change:?}, glass delay {lag} output pairs, waveform correlation {agreement:.5} versus {immediate:.5} at zero lag.",
        steps.len()
    ))
}
type Step = (usize, u8, u8);
fn events(run: &emu::EmuRun) -> Result<(Vec<Step>, usize), String> {
    let w = run.wram_prefix(0x1240)?;
    let n = usize::from(u16::from_le_bytes([w[0x40], w[0x41]]));
    if !(2..=144).contains(&n) {
        return Err(format!("invalid sequencer event count {n}"));
    }
    let steps = w[0x1000..0x1000 + 4 * n]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|r| (usize::from(u16::from_le_bytes([r[0], r[1]])), r[2], r[3]))
        .collect();
    Ok((steps, usize::from(u16::from_le_bytes([w[0x3e], w[0x3f]]))))
}

fn differences(
    a: &emu::AudioTrace,
    b: &emu::AudioTrace,
    lo: usize,
    hi: usize,
    tolerance: u32,
) -> Result<[usize; 2], String> {
    if hi <= lo
        || hi >= a.ends.len()
        || a.sample_rate != b.sample_rate
        || a.samples.len() != b.samples.len()
    {
        return Err("unmatched audio windows".into());
    }
    let range = a.ends[lo]..a.ends[hi];
    let mut changed = [0; 2];
    for (x, y) in a.samples[range.clone()].iter().zip(&b.samples[range]) {
        for ch in 0..2 {
            changed[ch] += usize::from(i32::from(x[ch]).abs_diff(i32::from(y[ch])) > tolerance);
        }
    }
    Ok(changed)
}

// Each chart keys kick and bass on the downbeat, with the same attack even
// when the next bar is restarted or its genre changes. Look at the first
// five video fields after the step report; both stereo channels must speak.
fn downbeat_pcm(audio: &emu::AudioTrace, events: &[Step], boot: usize) -> Result<usize, String> {
    let mut beats = 0;
    for &(f, s, _) in events {
        if s % 16 != 0 {
            continue;
        }
        let frame = f + boot;
        let Some(&last) = audio.ends.get(frame + 4) else {
            continue;
        };
        let Some(&first) = audio.ends.get(frame) else {
            return Err("missing downbeat field".into());
        };
        let pcm = audio
            .samples
            .get(first..last)
            .ok_or("missing downbeat PCM")?;
        if !audible_downbeat(pcm) {
            return Err(format!(
                "silent or truncated downbeat at score step {s}, frame {frame}"
            ));
        }
        beats += 1;
    }
    if beats < 4 {
        return Err("too few audible bar boundaries".into());
    }
    Ok(beats)
}
fn audible_downbeat(pcm: &[[i16; 2]]) -> bool {
    // Accumulated energy rejects a single spike and a missing channel.
    if pcm.is_empty() {
        return false;
    }
    (0..2).all(|ch| {
        let power = pcm
            .iter()
            .map(|p| i64::from(p[ch]).pow(2) as u64)
            .sum::<u64>();
        power > pcm.len() as u64 * 100 * 100
    })
}

/// The title strip, including the echo edition's GLASS ECHO label, and the
/// part names must match the original faceplate pixel for pixel.
fn verify_faceplate(view: &emu::RgbImage, echo: bool) -> Result<(), String> {
    let art = art::canvas(echo);
    for (y, xs) in [(32..42, 16..170), (102..136, 16..72)] {
        for y in y {
            for x in xs.clone() {
                let pixel = view.rgb[y * 256 + x];
                let color = art::RGB[usize::from(art[y * 256 + x])];
                if pixel.iter().zip(color).any(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) > 6) {
                    return Err(format!("Pulse Deck faceplate differs at {x},{y}, echo={echo}"));
                }
            }
        }
    }
    Ok(())
}

fn verify_hud(view: &emu::RgbImage, mode: u8, pending: bool, pin: bool) -> Result<(), String> {
    if (view.width, view.height) != (256, 224) {
        return Err("Pulse Deck needs a 256 by 224 native view".into());
    }
    let close = |col: usize, row: usize, id: usize| {
        let pixel = view.rgb[(8 * row + 4) * 256 + 8 * col + 4];
        pixel
            .iter()
            .zip(art::RGB[id])
            .all(|(&v, c)| v.abs_diff((c * 255 / 31) as u8) <= 6)
    };
    if !close(2, 20, if mode & 1 != 0 { 12 } else { 2 })
        || !close(12, 20, if pending { 12 } else { 2 })
        || !close(23, 20, if pin { 12 } else { 2 })
        || !close(23, 6, if mode & 4 == 0 { 14 } else { 2 })
        || !close(27, 6, if mode & 4 != 0 { 14 } else { 2 })
    {
        return Err(format!(
            "incorrect visible lamps for voicing {mode}, queued={pending}, pin={pin}"
        ));
    }
    // The bar rail and all 64 step cells must describe the same score row.
    let bars: Vec<usize> = (0..8).filter(|&bar| close(12 + bar, 9, 14)).collect();
    let [bar] = bars.as_slice() else {
        return Err("expected one visible score bar".into());
    };
    for focus in 0..16 {
        let valid = (0..4).all(|part| {
            (0..16).all(|s| {
                let hit = keys(bar * 16 + s, mode & 1 != 0, mode & 4 != 0) & (1 << part) != 0;
                let color = if hit && part == 1 && mode & 2 != 0 && matches!(s, 10 | 14) {
                    if s == focus {
                        15
                    } else {
                        14
                    }
                } else if hit {
                    if s == focus {
                        11
                    } else {
                        12
                    }
                } else if s % 4 == 0 {
                    if s == focus {
                        12
                    } else {
                        10
                    }
                } else if s == focus {
                    4
                } else {
                    2
                };
                close(10 + s, 13 + part, color)
            })
        });
        if valid {
            return Ok(());
        }
    }
    Err("step grid disagrees with the active score and playhead".into())
}
fn check_game(args: &[String], rom: &[u8], aram: usize, digest: &str) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("pulse-check needs --core")?;
    let route = |f| match f {
        62..=64 => 1 << 9,
        75..=77 => 1 << 8,
        170..=172 => 1,
        275..=277 => 1 << 9,
        285..=287 => 1 << 8,
        405..=407 => 1,
        460..=462 => 1 << 3,
        _ => 0,
    };
    let (run, edited) = emu::drive_audio_views(&core, rom, 590, route, &[90, 148, 325, 589])?;
    if edited.views.len() != 4 {
        return Err("missing performance screen checkpoint".into());
    }
    let (steps, sampled) = events(&run)?;
    let (_, baseline) = emu::drive_audio(&core, rom, 590, |_| 0)?;
    let commits: Vec<_> = steps
        .windows(2)
        .filter(|p| p[0].2 != p[1].2)
        .map(|p| p[1])
        .collect();
    if commits.iter().map(|e| e.2).collect::<Vec<_>>() != [1, 0, 3, 0]
        || commits.iter().any(|e| e.1 % 16 != 0)
    {
        return Err(format!("unexpected bar commits {commits:?}, {steps:?}"));
    }
    let mut rewind = 0;
    for pair in steps.windows(2) {
        let (f, step, _) = pair[1];
        let (prev, p, _) = pair[0];
        if !(6..=9).contains(&f.saturating_sub(prev)) {
            return Err(format!("step at {f} follows {prev}"));
        }
        if step != (p + 1) % 128 {
            if step != 0 || p % 16 != 15 || f < 460 {
                return Err(format!("step skipped at {f}: {p} to {step}"));
            }
            rewind += 1;
        }
    }
    if rewind != 1 {
        return Err(format!("expected one boundary restart, got {rewind}"));
    }

    let compare = |lo, hi| differences(&edited, &baseline, lo, hi, 0);
    let boot = 590usize
        .checked_sub(sampled)
        .ok_or("game clock leads the emulator")?;
    let first = commits[0].0 + boot;
    let second = commits[1].0 + boot;
    let third = commits[2].0 + boot;
    let fourth = commits[3].0 + boot;
    let pristine = compare(45, 57)?;
    // Servicing a queued epoch can shift the mixer output by one or two
    // least-significant PCM counts. No audible note may change early.
    let staged = differences(&edited, &baseline, 58, first - 5, 2)?;
    let locked = compare(first + 10, second - 5)?;
    let undo = compare(second + 16, third - 5)?;
    let unlocked = compare(third + 10, fourth - 5)?;
    if pristine != [0, 0]
        || staged != [0, 0]
        || locked[0] != 0
        || locked[1] < 100
        || undo != [0, 0]
        || unlocked.iter().any(|&n| n < 100)
    {
        return Err(format!("stereo edit differences: pristine {pristine:?}, staged {staged:?}, pinned {locked:?}, restored {undo:?}, open {unlocked:?}"));
    }
    for ((_, frame), (mode, pending, pin)) in
        edited
            .views
            .iter()
            .zip([(0, true, true), (1, false, true), (0, true, false), (0, false, false)])
    {
        verify_hud(&emu::crop_black(frame), mode, pending, pin)?;
    }
    verify_faceplate(&emu::crop_black(&edited.views[1].1), false)?;
    // With no other edit waiting, Start alone lights QUEUED at once and the
    // lamp goes out when the restarted bar one sounds.
    let (restart_run, restart_views) =
        emu::drive_audio_views(&core, rom, 240, |f| if (70..=72).contains(&f) { 1 << 3 } else { 0 }, &[76, 236])?;
    let (restart_steps, restart_sampled) = events(&restart_run)?;
    let restart_boot = 240usize.checked_sub(restart_sampled).ok_or("game clock leads the emulator")?;
    let bar_one = restart_steps
        .iter()
        .find(|&&(f, step, _)| f + restart_boot > 76 && step == 0)
        .map(|&(f, _, _)| f + restart_boot);
    if restart_views.views.len() != 2 || !bar_one.is_some_and(|f| f < 234) {
        return Err(format!("Start did not restart at the next bar one: {bar_one:?}"));
    }
    verify_hud(&emu::crop_black(&restart_views.views[0].1), 0, true, false)?;
    verify_hud(&emu::crop_black(&restart_views.views[1].1), 0, false, false)?;
    let genres = |frame| match frame {
        65..=68 => 1 << 7,   // Right: breakbeat
        200..=203 => 1 << 6, // Left: house
        309..=312 => 1 << 8,
        329..=332 => 1, // cancel a queued answer before the next bar
        _ => 0,
    };
    let (genres_run, genre_audio) =
        emu::drive_audio_views(&core, rom, 590, genres, &[155, 319, 345])?;
    if genre_audio.views.len() != 3 {
        return Err("missing genre screen checkpoint".into());
    }
    let (genre_steps, _) = events(&genres_run)?;
    let boundaries: Vec<_> = genre_steps
        .windows(2)
        .filter(|p| p[0].2 != p[1].2)
        .map(|p| p[1])
        .collect();
    if boundaries
        .iter()
        .map(|&(_, s, m)| (s, m))
        .collect::<Vec<_>>()
        != [(16, 4), (32, 0)]
        || genre_steps.windows(2).any(|p| {
            p[1].1 != p[0].1.wrapping_add(1) || !(6..=9).contains(&p[1].0.saturating_sub(p[0].0))
        })
    {
        return Err(format!(
            "genre transport or cancellation changed: {boundaries:?}"
        ));
    }
    for ((_, frame), (mode, pending)) in
        genre_audio
            .views
            .iter()
            .zip([(4, false), (0, true), (0, false)])
    {
        verify_hud(&emu::crop_black(frame), mode, pending, false)?;
    }
    let beats =
        downbeat_pcm(&edited, &steps, boot)? + downbeat_pcm(&genre_audio, &genre_steps, boot)?;
    let genre_diff = differences(&genre_audio, &baseline, 150, 230, 0)?;
    if genre_diff.iter().any(|&n| n < 100)
        || differences(&genre_audio, &baseline, 275, 560, 2)? != [0, 0]
    {
        return Err(format!(
            "genre change or cancelled edit altered the wrong window: {genre_diff:?}"
        ));
    }
    // The long native run verifies the complete authored phrase and natural
    // wrap without relying on a multi-second audio capture or CPU wall clock.
    let full = emu::drive_pad(&core, rom, None, 1150, |_| 0)?;
    let (sequence, _) = events(&full)?;
    if sequence.len() != 144
        || sequence[0].1 != 0
        || sequence
            .iter()
            .enumerate()
            .any(|(i, &(_, s, m))| usize::from(s) != i % 128 || m != 0)
        || sequence
            .windows(2)
            .any(|p| !(6..=9).contains(&p[1].0.saturating_sub(p[0].0)))
    {
        return Err("eight-bar sequencer lost a step at natural wrap".into());
    }
    if let Some(path) = flag_path(args, "--capture") {
        scene_tiles::publish_capture(&emu::crop_black(&edited.views[1].1), &path)?;
    }
    if let Some(path) = flag_path(args, "--wav") {
        sound::publish_wav(&edited, &path)?;
    }
    Ok(format!("Super Pulse Deck {digest}, {aram} ARAM bytes, {} successive SPC steps, commits {commits:?}, pinned/undone/open stereo differences {locked:?}/{undo:?}/{unlocked:?}, one bar-boundary restart, breakbeat differences {genre_diff:?}, {beats} audible downbeats spanning edits, cancelled edit, nine native HUDs including a queued restart and all 128 steps through natural wrap.",steps.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_sample_bank_cannot_overlap_the_stock_header() {
        let repo = rombuild::repo_root_from_manifest();
        let (_, _, tiles) = art::build(true);
        let count = format!("TILE_BYTES={}", tiles.len());
        let error = rombuild::diagnostic(
            &repo,
            "examples/pulse_deck/deck.s",
            &["APU_IMAGE_BYTES=24576", &count],
            ART,
        )
        .expect_err("oversized audio upload must not link");
        assert!(
            error.contains("pulse assets cross header") || error.contains("overflows memory area"),
            "{error}"
        );
    }
    #[test]
    fn beat_check_rejects_silence_a_single_impulse_and_muted_output() {
        assert!(!audible_downbeat(&[[0, 0]; 2000]));
        let mut impulse = vec![[0, 0]; 2000];
        impulse[0] = [2000, 2000];
        assert!(!audible_downbeat(&impulse));
        assert!(!audible_downbeat(&[[2000, 0]; 2000]));
        assert!(audible_downbeat(&[[2000, -2000]; 2000]));
    }
}
