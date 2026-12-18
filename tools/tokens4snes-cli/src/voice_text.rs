//! Playable text-to-unit workshop. The native cartridge owns editing,
//! dictionary matching, grapheme scanning, and the acknowledged sound queue.
use super::{
    DIRECTORY, MARKER, Path, START, emu, encode, fill_slot, flag_path, portrait, rombuild, sfc,
    sound,
};
use crate::scene_tiles;

pub(super) fn bank() -> Result<Vec<u8>, String> {
    let mut data = sound::assemble(concat!(
        include_str!("../../../src/audio/voice_init.spcasm"),
        include_str!("../../../src/audio/voice_text.spcasm")
    ))?;
    if data.len() > DIRECTORY {
        return Err("voice workshop driver crosses DSP directory".into());
    }
    data.resize(DIRECTORY + 5 * 4, 0);
    data.extend([10, 18, 18, 8, 14]); // 64 Hz duration ticks, indexed by DSP sample.
    let voiced = super::bank()?;
    let mut noise = 0xace1u16;
    let mut last = 0;
    for id in 0..5 {
        let addr = ((START + data.len()) as u16).to_le_bytes();
        let entry = DIRECTORY + 4 * id;
        data[entry..entry + 4].copy_from_slice(&[addr[0], addr[1], addr[0], addr[1]]);
        if id < 3 {
            let src = usize::from(u16::from_le_bytes([voiced[entry], voiced[entry + 1]])) - START;
            data.extend_from_slice(&voiced[src..src + 36]);
            continue;
        }
        // P has a 20 ms closure, a 24 ms decaying release and a silent END
        // block. S loops a high-pass noise period for the full event.
        let samples = if id == 3 { 368 } else { 256 };
        let pcm: Vec<i16> = (0..samples)
            .map(|pos| {
                noise = (noise >> 1) ^ (0xb400 & 0u16.wrapping_sub(noise & 1));
                let sample = i32::from(noise as i16) / 4;
                let high = sample - last;
                last = sample;
                if id == 4 {
                    high as i16
                } else if (160..352).contains(&pos) {
                    (high * (352 - pos) / 192) as i16
                } else {
                    0
                }
            })
            .collect();
        let (mut encoded, _, _) = encode(&pcm, id == 4);
        let final_header = encoded.len() - 9;
        encoded[final_header] |= if id == 3 { 1 } else { 3 };
        data.extend(encoded);
    }
    data.resize(data.len().next_multiple_of(16), 0);
    Ok(data)
}

fn image(repo: &Path, data: &[u8]) -> Result<Vec<u8>, String> {
    let (art, n) = portrait::art_for(true);
    if n > 16384 {
        return Err("workshop glyphs cross BG map".into());
    }
    let mut rom = rombuild::diagnostic(
        repo,
        "bench_voice_text.s",
        &[
            &format!("APU_IMAGE_BYTES={}", data.len()),
            &format!("PORTRAIT_BYTES={n}"),
        ],
        MARKER,
    )?;
    fill_slot(&mut rom, portrait::MARKER, &art)?;
    fill_slot(&mut rom, MARKER, data)?;
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

pub(crate) fn build_text(repo: &Path, args: &[String]) -> Result<String, String> {
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/voice-workshop.sfc"));
    if out.extension().and_then(|e| e.to_str()) != Some("sfc") {
        return Err("expected .sfc output".into());
    }
    let rom = image(repo, &bank()?)?;
    if !args.iter().any(|s| s == "--dry-run") {
        rombuild::publish_file(&out, &rom, args.iter().any(|s| s == "--force"))?;
    }
    Ok(format!(
        "{} SHA256 {}",
        out.display(),
        sfc::sha256_hex(&rom)
    ))
}

const A: u16 = 1 << 8;
const X: u16 = 1 << 9;
const B: u16 = 1;
const Y: u16 = 1 << 1;
const START_PAD: u16 = 1 << 3;
const RIGHT: u16 = 1 << 7;
const LEFT: u16 = 1 << 6;
const UP: u16 = 1 << 4;

struct Script {
    keys: Vec<u16>,
    cursor: u8,
}
impl Script {
    fn new() -> Self {
        Self {
            keys: vec![START_PAD],
            cursor: 0,
        }
    }
    fn type_text(&mut self, text: &str) {
        for c in text.bytes() {
            let target = if c == b' ' { 26 } else { c - b'A' };
            while self.cursor != target {
                let delta = (target + 27 - self.cursor) % 27;
                let (key, step) = if (4..24).contains(&delta) {
                    (UP, 5)
                } else if delta <= 3 {
                    (RIGHT, 1)
                } else {
                    (LEFT, 26)
                };
                self.keys.push(key);
                self.cursor = (self.cursor + step) % 27;
            }
            self.keys.push(A);
        }
    }
    fn button(&self, frame: u32) -> u16 {
        frame
            .checked_sub(50)
            .filter(|n| n % 4 < 2)
            .and_then(|n| self.keys.get(n as usize / 4))
            .copied()
            .unwrap_or(0)
    }
    // Row 24 after this script: PICK and the selected character from column
    // 2, then the status from column 14.
    fn pick_row(&self, status: &str) -> String {
        let pick = if self.cursor == 26 {
            "SPACE".to_string()
        } else {
            char::from(b'A' + self.cursor).to_string()
        };
        format!("PICK {pick:<7}{status}")
    }
    fn edge(&self) -> u32 {
        50 + 4 * self.keys.len() as u32
    }
}

fn run_word(
    core: &Path,
    rom: &[u8],
    mut script: Script,
    text: &str,
    events: &[u8],
    dict: u8,
    unknown: u8,
) -> Result<(emu::AudioTrace, Vec<usize>), String> {
    let start = script.edge();
    script.keys.push(X);
    let ticks: u32 = events
        .iter()
        .map(|&id| [10, 18, 18, 8, 14, 7][usize::from(id)] + 2)
        .sum();
    let end = start + ticks + 45;
    let (run, audio) =
        emu::drive_audio_views(core, rom, end, |f| script.button(f), &[start + 22, end - 2])?;
    let ram = run.wram_prefix(0x39a)?;
    if ram[0x302] as usize != text.len()
        || &ram[0x320..0x320 + text.len()] != text.as_bytes()
        || ram[0x304] as usize != events.len()
        || &ram[0x340..0x340 + events.len()] != events
        || ram[0x306] as usize != events.len()
        || ram[0x308] != 0
        || ram[0x30a] != unknown
        || ram[0x30c] != dict
    {
        return Err(format!(
            "workshop pad/compiler {text:?}: state {:?}, text {:?}, queue {:?}",
            &ram[0x300..0x30e],
            &ram[0x320..0x334],
            &ram[0x340..0x354]
        ));
    }
    let first = usize::from(u16::from_le_bytes([ram[0x370], ram[0x371]]));
    let mut onsets = Vec::new();
    for time in ram[0x370..0x370 + 2 * events.len()].as_chunks::<2>().0 {
        let tick = usize::from(u16::from_le_bytes(*time));
        onsets.push(start as usize + tick.checked_sub(first).ok_or("unordered phoneme events")?);
    }
    let quiet = emu::crop_black(&audio.views.last().ok_or("missing workshop screen")?.1);
    // A full editor reports it once speech ends. Row 25 stays blank.
    let status = if unknown > 0 {
        "UNKNOWN LETTER"
    } else if text.len() == 20 {
        "TEXT FULL"
    } else {
        "READY"
    };
    scene_tiles::verify_caption(&quiet, 24, &script.pick_row(status))?;
    scene_tiles::verify_caption(&quiet, 25, "")?;
    scene_tiles::verify_caption(&quiet, 26, text)?;
    Ok((audio, onsets))
}

pub(crate) fn pronounce(repo: &Path, args: &[String]) -> Result<String, String> {
    let core = flag_path(args, "--core").ok_or("voice-pronounce needs --core")?;
    let data = bank()?;
    let rom = image(repo, &data)?;
    let mut entered = Script::new();
    entered.type_text("SOUP MOO");
    let speaking = entered.pick_row("SPEAKING");
    let (audio, starts) = run_word(&core, &rom, entered, "SOUP MOO", &[4, 2, 3, 5, 0, 2], 1, 0)?;
    super::unit(&audio, starts[1] + 4, starts[1] + 11, 2)?;
    super::unit(&audio, starts[4] + 3, starts[4] + 8, 0)?;
    super::unit(&audio, starts[5] + 4, starts[5] + 11, 2)?;
    noise_window(&audio, starts[0], starts[2])?;
    sound::verify_windows(
        &audio,
        &[
            (starts[3] + 2, starts[3] + 6, 0),
            (starts[5] + 22, starts[5] + 42, 0),
        ],
    )?;
    if let Some(path) = flag_path(args, "--capture") {
        sound::publish_wav(&audio, &path)?;
    }
    let view = portrait::verify(&audio.views[0].1, 2)?;
    scene_tiles::verify_caption(&view, 24, &speaking)?;
    scene_tiles::verify_caption(&view, 25, "")?;
    scene_tiles::verify_caption(&view, 26, "SOUP MOO")?;
    if let Some(path) = flag_path(args, "--screenshot") {
        scene_tiles::publish_capture(&view, &path)?;
    }
    let mut edited = Script::new();
    edited.type_text("SOMEQ");
    edited.keys.push(Y);
    edited.type_text(" PAP Z");
    let (other, onsets) = run_word(
        &core,
        &rom,
        edited,
        "SOME PAP Z",
        &[4, 1, 0, 5, 3, 1, 3, 5, 5],
        1,
        1,
    )?;
    super::unit(&other, onsets[5] + 4, onsets[5] + 11, 1)?;
    sound::verify_windows(&other, &[(onsets[8] + 2, onsets[8] + 10, 0)])?;
    let mut embedded = Script::new();
    embedded.type_text("SOUPA");
    run_word(&core, &rom, embedded, "SOUPA", &[4, 5, 2, 3, 1], 0, 1)?;
    let mut isolated = Script::new();
    isolated.type_text("P");
    let (burst, at) = run_word(&core, &rom, isolated, "P", &[3], 0, 0)?;
    let mut closure_ms = [0.; 2];
    for (ch, ms) in closure_ms.iter_mut().enumerate() {
        let start = burst.ends[at[0] - 1];
        let stop = burst.ends[at[0] + 8];
        let first = burst.samples[start..stop]
            .iter()
            .position(|pair| pair[ch].unsigned_abs() > 100)
            .ok_or("isolated P release missing")?;
        *ms = first as f64 * 1000. / burst.sample_rate;
        if !(12.0..=60.0).contains(ms) {
            return Err(format!(
                "isolated P closure {ms:.1} ms from pad frame on channel {ch}"
            ));
        }
    }
    sound::verify_windows(&burst, &[(at[0] - 8, at[0], 0), (at[0] + 8, at[0] + 28, 0)])?;
    let mut long = Script::new();
    long.type_text("AAAAAAAAAAAAAAAAAAAAA");
    run_word(&core, &rom, long, "AAAAAAAAAAAAAAAAAAAA", &[1; 20], 0, 0)?;
    // SOUP is the editable opening example. A stop during its hiss must
    // close the mouth, drain no more events, and keep the input available.
    let (stopped, stop) = emu::drive_audio_views(
        &core,
        &rom,
        130,
        |f| match f {
            50..=52 => X,
            57..=59 => B,
            _ => 0,
        },
        &[65],
    )?;
    sound::verify_windows(&stop, &[(65, 125, 0)])?;
    portrait::verify(&stop.views[0].1, 3)?;
    let ram = stopped.wram_prefix(0x324)?;
    if ram[0x306] != 1 || ram[0x308] != 0 || &ram[0x320..0x324] != b"SOUP" {
        return Err("stop advanced the queue or damaged the input".into());
    }
    if let Some((path, order)) = crate::voice_ballot::options(args)? {
        listening_set(&core, &rom, &path, order)?;
    }
    Ok(format!(
        "Voice Workshop {}. {} ARAM bytes. Native typed text, whole words and grapheme rules, unknown gaps, edit and 20-letter cap, five shared sounds, stereo frication, plosive release, closed mouth after stop passed. Isolated P onset {:.1}/{:.1} ms after the sampled pad frame.",
        sfc::sha256_hex(&rom),
        data.len(),
        closure_ms[0],
        closure_ms[1]
    ))
}

// Numbered audio-only clips for free transcription. Two repeated clips check
// within-listener consistency. Both word-order arms use exactly the same units.
fn listening_set(core: &Path, rom: &[u8], out: &Path, order: usize) -> Result<(), String> {
    let phrases: [(&str, &[u8], u8); 4] = [
        ("MOO PAP", &[0, 2, 5, 3, 1, 3], 0),
        ("PAP MOO", &[3, 1, 3, 5, 0, 2], 0),
        ("SOUP MOO", &[4, 2, 3, 5, 0, 2], 1),
        ("SOME MOO", &[4, 1, 0, 5, 0, 2], 1),
    ];
    let mut clips = Vec::new();
    for (text, phones, dictionary) in phrases {
        let mut controller = Script::new();
        controller.type_text(text);
        let (audio, starts) = run_word(core, rom, controller, text, phones, dictionary, 0)?;
        for (&id, &start) in phones.iter().zip(&starts) {
            if id < 3 {
                super::unit(&audio, start + 3, start + 8, usize::from(id))?;
            }
        }
        // Start an equal number of fields before X for every phrase. The
        // capture extends beyond the final release; pad silence to three seconds.
        let begin = audio.ends[starts[0] - 8];
        let mut samples = audio.samples[begin..].to_vec();
        let length = (3.0 * audio.sample_rate).round() as usize;
        if samples.len() > length || samples.last().is_none_or(|end| end.iter().any(|v| v.unsigned_abs() > 32)) {
            return Err(format!("listening clip {text} exceeds its silent tail"));
        }
        samples.resize(length, [0, 0]);
        if clips.iter().any(|other: &emu::AudioTrace| other.samples == samples) {
            return Err(format!("different readings collapsed to identical PCM at {text}"));
        }
        clips.push(emu::AudioTrace { sample_rate: audio.sample_rate, samples, ..Default::default() });
    }
    crate::maker::publish_receipt(out, |dir| {
        let mut key = String::from("clip\tinput\twav_sha256\n");
        let mut responses = String::from("clip\twords_heard\n");
        for (index, id) in crate::voice_ballot::permutation(order).into_iter().enumerate() {
            let label = format!("clip-{}.wav", index + 1);
            let path = dir.join(&label);
            sound::publish_wav(&clips[id], &path)?;
            let hash = sfc::sha256_hex(&sfc::read_capped(&path, 1024 * 1024)?);
            key.push_str(&format!("{label}\t{}\t{hash}\n", phrases[id].0));
            responses.push_str(&format!("{label}\t\n"));
        }
        std::fs::write(dir.join("responses.tsv"), responses).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("reveal-after-listening.tsv"), key).map_err(|e| e.to_string())?;
        crate::voice_ballot::verify(dir)
    })
}

fn noise_window(audio: &emu::AudioTrace, hiss: usize, release: usize) -> Result<(), String> {
    for ch in 0..2 {
        let hiss_pcm = &audio.samples[audio.ends[hiss + 3]..audio.ends[hiss + 10]];
        let crosses = hiss_pcm
            .windows(2)
            .filter(|p| p[0][ch] <= 0 && p[1][ch] > 0)
            .count();
        if crosses as f64 * audio.sample_rate / (hiss_pcm.len() as f64) < 1500. {
            return Err(format!("missing sustained S noise on channel {ch}"));
        }
        let pcm = &audio.samples[audio.ends[release]..audio.ends[release + 7]];
        let begin = pcm
            .iter()
            .position(|p| p[ch].unsigned_abs() > 100)
            .ok_or("missing P release")?;
        let end = pcm
            .iter()
            .rposition(|p| p[ch].unsigned_abs() > 100)
            .ok_or("missing P release tail")?;
        let ms = (end - begin) as f64 * 1000. / audio.sample_rate;
        if !(8.0..=36.0).contains(&ms) {
            return Err(format!("P release spans {ms:.1} ms on channel {ch}"));
        }
    }
    Ok(())
}
