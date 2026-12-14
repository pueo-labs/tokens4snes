//! Exercise the same first song twice. The book opens over a different draft.
use super::*;

pub(super) fn check(
    bench: &Bench,
    first: &song::Song,
    songs: &Option<PathBuf>,
    capture: Option<PathBuf>,
) -> Result<String, String> {
    let (core, rom) = (bench.core, bench.rom);
    let pad = |f| match f {
        400 | 520 => START,
        700 | 710 => SELECT,
        720 => X,
        _ => 0,
    };
    let score = song::compile(&first.recipe);
    let draft = song::write(first.next, &Idea::Own);
    let duration = (song::seconds(&score) * FIELD_HZ).round() as u32;
    let seen = observe(core, rom, 1020, pad, |_, _| false)?;
    let playing = &seen.states.last().ok_or("no deck state")?.1;
    if playing[ram::CARD] != 4
        || playing[ram::ROOM] != 0
        || playing[8] != 0
        || playing[ram::STARTED] != 1
        || playing[ram::SONG..ram::SONG + score.len()] != score[..]
    {
        return Err(format!(
            "studio score, venue or playback differs: {:?}",
            &playing[6..16]
        ));
    }
    // Exactly one command (all notes off) follows play, even if B
    // interrupts the score. The SPC700 advances bars independently.
    let stopped_epoch = playing[ram::EPOCH].wrapping_add(1).max(1);
    let back = |w: &[u8]| -> Result<(), String> {
        if w[ram::EPOCH] != stopped_epoch
            || w[ram::CARD] != 3
            || w[0x8a] != 1
            || w[ram::STARTED] != 0
            || word(w, ram::SONGS) != 0
            || w[ram::RECIPE..ram::RECIPE + song::RECIPE_BYTES] != draft.recipe
        {
            return Err(format!(
                "deck lost draft or selection: card {}, started {}, phase {}, bar {}",
                w[ram::CARD],
                w[ram::STARTED],
                w[0xb2],
                w[ram::BAND_BAR]
            ));
        }
        Ok(())
    };
    let (stopped, stop) = emu::drive_audio_window(
        core,
        rom,
        900,
        240,
        |f| if f == 1000 { 1 } else { pad(f) },
        &[],
    )?;
    back(stopped.wram_prefix(ram::END)?)?;
    if !stop.samples[..stop.ends[90]]
        .iter()
        .flatten()
        .any(|p| p.unsigned_abs() > 512)
    {
        return Err("stop test never sounded".into());
    }
    crate::sound::verify_windows(&stop, &[(114, 240, 0)])?;
    let (run, audio) = emu::drive_audio_song(
        core,
        rom,
        840 + duration + 240,
        pad,
        &[800, 900, 840 + duration / 2, 840 + duration + 90],
    )?;
    back(run.wram_prefix(ram::END)?)?;
    let picture = |i: usize| emu::crop_black(&audio.views[i].1);
    let deck = picture(1);
    let panel = art::STUDIO_RGB[0];
    let secs = song::seconds(&score) as u32;
    for line in [
        row(20, "[O-----O]  STUDIO TAPE", Ink::Cream),
        row(22, title(&first.recipe), Ink::Gold),
        row(
            23,
            format!("{} MIN {:02} SEC   {} BARS", secs / 60, secs % 60, score[1]),
            Ink::Dusk,
        ),
        row(25, "PLAYING   BAR 1", Ink::Cream),
        row(26, "B STOP", Ink::Cream),
    ] {
        check_row(&deck, panel, &line, 0)?;
    }
    for (i, label) in [(0, "LEAD IN"), (3, "TAIL")] {
        let frame = picture(i);
        check_row(&frame, panel, &row(25, label, Ink::Cream), 0)?;
        if frame.rgb[..152 * 256] != deck.rgb[..152 * 256] {
            return Err("studio moved during the take".into());
        }
    }
    check_row(
        &picture(2),
        panel,
        &row(
            25,
            format!("PLAYING   BAR {}", score[1] / 2 + 1),
            Ink::Cream,
        ),
        0,
    )?;
    let start = audio.ends[719];
    let take = excerpt(&audio, start, audio.samples.len());
    let active = |p: &[i16; 2]| p.iter().any(|s| s.unsigned_abs() > 32);
    let first_note = take.samples.iter().position(active).ok_or("empty tape")?;
    let last = take.samples.iter().rposition(active).unwrap();
    let lead = first_note as f64 / take.sample_rate;
    let tail = (take.samples.len() - last - 1) as f64 / take.sample_rate;
    let peak = take
        .samples
        .iter()
        .flatten()
        .map(|s| s.unsigned_abs())
        .max()
        .unwrap_or(0);
    // The last chord is followed by two scored rest bars. Verify that
    // it actually sounds and that the tail after the score stays quiet.
    let bar = f64::from(score[0]) * 0.032;
    let final_chord = lead + song::seconds(&score) - 3.0 * bar;
    let end = last as f64 / take.sample_rate;
    if !(final_chord - 0.5..final_chord + 2.0 * bar).contains(&end) {
        return Err(format!(
            "last chord expected near {final_chord:.3}, audio ends at {end:.3}"
        ));
    }
    for (i, &pixel) in art::tape().0.iter().enumerate() {
        if !close(deck.rgb[i], rgb8(art::STUDIO_RGB[pixel as usize])) {
            return Err(format!("cassette differs at {},{}", i % 256, i / 256));
        }
    }
    if !(1.95..2.25).contains(&lead) || tail < 3.0 || peak >= 32000 {
        return Err(format!("tape lead {lead:.3}, tail {tail:.3}, peak {peak}"));
    }
    let (hit, count) = listen(&audio, audio.ends[839], &score)?;
    if hit < 0.75 {
        return Err(format!("studio melody only {hit:.3} of {count} notes"));
    }
    let trimmed = excerpt(&take, 0, last + 1 + (3.0 * take.sample_rate) as usize);
    if let Some(dir) = songs {
        publish_song(dir, "studio-tape.wav", &trimmed)?;
    }
    publish(&bench.pages, "studio-tape.png", &deck)?;
    if let Some(path) = capture {
        scene_tiles::publish_capture(&deck, &path)?;
    }
    Ok(format!(
        "studio tape: {lead:.3} s leader, 3 s tail, peak {peak}, melody {:.0}% of {count}, score {}, B stop and draft restored",
        hit * 100.0,
        crate::sfc::sha256_hex(&score)
    ))
}
