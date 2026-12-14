//! Verify a trained volunteer using clean routes against the existing cast.
//! Only the 32 gaze decisions can change. No supplied code enters the ROM.
use super::{Volunteer, image};
use crate::{emu, rombuild, sfc};
use std::collections::{HashSet, VecDeque};
use std::fmt::Write;
use std::path::Path;

const POLICY: &str = "90a8e9b5dd95e77365dbfabf2dc550b1920bf41a0588ad0431d0f0d68945325a";
const BUTTONS: [(u8, u16); 5] = [
    (b'L', 1 << 6),
    (b'R', 1 << 7),
    (b'A', 1 << 8),
    (b'Y', 1 << 1),
    (b'B', 1),
];

fn parse(bits: &str) -> Result<Volunteer, String> {
    if bits.len() != 32 || !bits.bytes().all(|b| matches!(b, b'0' | b'1')) {
        return Err("expected 32 gaze decisions in cell order".into());
    }
    let table = std::array::from_fn(|i| bits.as_bytes()[i] - b'0');
    if sfc::sha256_hex(&table) != POLICY {
        return Err(
            "unexpected challenger digest, use the playable_policy from decide stage".into(),
        );
    }
    Ok(Volunteer::Challenger(table))
}

// An independent product search. The players share a hand and last cue.
// Keep one bit of gaze per volunteer. A clean swap advances everyone at
// once because every prop has the same side across the cartridges.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct State {
    act: u8,
    hand: u8,
    previous: u8,
    eyes: u8,
}
const START: State = State {
    act: 0,
    hand: 0,
    previous: 2,
    eyes: 0,
};

impl State {
    fn press(mut self, cast: &[Volunteer], key: u8) -> Option<Self> {
        match key {
            b'L' => self.hand = 0,
            b'R' => self.hand = 1,
            b'A' | b'Y' => {
                let cell = self.hand
                    + 4 * u8::from(key == b'Y')
                    + 8 * u8::from(self.previous == self.hand)
                    + 16 * u8::from(self.act == 2);
                let mut next = 0;
                for (i, volunteer) in cast.iter().enumerate() {
                    let gaze = self.eyes >> i & 1;
                    next |= volunteer.gaze(cell + 2 * gaze) << i;
                }
                self.eyes = next;
                self.previous = self.hand;
            }
            b'B' => {
                if self.hand != self.act % 2
                    || self.previous == 2
                    || (0..cast.len()).any(|i| self.eyes >> i & 1 == self.hand)
                {
                    return None;
                }
                self.act += 1;
                self.previous = 2;
            }
            _ => return None,
        }
        Some(self)
    }
}

fn shortest(cast: &[Volunteer], chords: bool) -> Option<Vec<&'static str>> {
    // A direction can be applied before one cue or swap in the same edge.
    let choices = ["L", "R", "A", "Y", "B", "LA", "RA", "LY", "RY", "LB", "RB"];
    let mut seen = HashSet::from([START]);
    let mut queue = VecDeque::from([(START, Vec::new())]);
    while let Some((state, path)) = queue.pop_front() {
        for &edge in &choices[..if chords { 11 } else { 5 }] {
            if let Some(next) = edge.bytes().try_fold(state, |s, key| s.press(cast, key))
                && seen.insert(next)
            {
                let mut route = path.clone();
                route.push(edge);
                if next.act == 3 {
                    return Some(route);
                }
                queue.push_back((next, route));
            }
        }
    }
    None
}

// Replay each edge and verify state before the next press. A script may
// also deliberately fail to catch a new policy following the old one.
fn replay(
    core: &Path,
    rom: &[u8],
    volunteer: Volunteer,
    path: &[&str],
    clean: bool,
) -> Result<(), String> {
    let mut state = START;
    let mut frames = Vec::new();
    let mut pads = Vec::new();
    let mut expected = Vec::new();
    let mut caught = false;
    let mut message = 0;
    for edge in path {
        let mut button = 0;
        let mut bytes = edge.bytes();
        let key = bytes.next_back().ok_or("empty stage edge")?;
        for part in edge.bytes() {
            button |= BUTTONS
                .iter()
                .find(|&&(b, _)| b == part)
                .ok_or("invalid stage key")?
                .1;
        }
        for direction in bytes {
            state = state
                .press(&[volunteer], direction)
                .ok_or("bad stage move")?;
        }
        pads.push(button);
        frames.push(12 * pads.len() as u32 + 8);
        if let Some(next) = state.press(&[volunteer], key) {
            state = next;
            message = match key {
                b'B' => 3,
                b'A' | b'Y' => 1,
                _ => message,
            };
        } else {
            if key != b'B' || state.previous == 2 || state.hand != state.act % 2 {
                return Err("invalid test swap".into());
            }
            caught = true;
            message = 2;
        }
        expected.push([
            state.act,
            state.hand,
            state.eyes,
            state.previous,
            message,
            u8::from(caught),
        ]);
        if caught {
            break;
        }
    }
    if caught == clean || (clean && state.act != 3) {
        return Err(format!("unexpected clean outcome for {path:?}"));
    }
    let input = |frame: u32| {
        let t = frame.saturating_sub(12);
        if frame >= 12 && t % 12 < 4 {
            pads.get((t / 12) as usize).copied().unwrap_or(0)
        } else {
            0
        }
    };
    emu::drive_pad_checkpoints(core, rom, input, &frames, 0x56, |run| {
        let id = frames
            .binary_search(&run.frames)
            .map_err(|_| "missing stage checkpoint")?;
        let w = run.wram_prefix(0x56)?;
        let actual =
            [0x40, 0x42, 0x44, 0x46, 0x4a, 0x4c].map(|i| u16::from_le_bytes([w[i], w[i + 1]]));
        if expected[id].map(u16::from) != actual {
            return Err(format!(
                "{} {} expected {:?}, got {actual:?}",
                volunteer.name(),
                path[..=id].join(" "),
                expected[id]
            ));
        }
        Ok(())
    })
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let mut opts = std::collections::BTreeMap::new();
    let mut it = args.iter().skip(1).map(String::as_str);
    while let Some(flag) = it.next() {
        let value = match flag {
            "--json" => "",
            "--core" | "--policy" | "--out" | "--repo-root" => it
                .next()
                .filter(|s| !s.starts_with("--") && !s.is_empty())
                .ok_or_else(|| format!("missing {flag} value"))?,
            _ => return Err(format!("unknown stage-trial option {flag}")),
        };
        if opts.insert(flag, value).is_some() {
            return Err(format!("duplicate {flag}"));
        }
    }
    let core = Path::new(opts.get("--core").ok_or("stage-trial needs --core")?);
    let candidate = parse(opts.get("--policy").ok_or("stage-trial needs --policy")?)?;
    let out = opts.get("--out").map(Path::new);
    if out.is_some_and(|p| p.extension().and_then(|x| x.to_str()) != Some("sfc")) {
        return Err("expected .sfc output".into());
    }
    let cast = [
        Volunteer::Learned,
        Volunteer::Attentive,
        Volunteer::Distracted,
        candidate,
    ];
    let old = shortest(&cast[..3], false).ok_or("no shared control route")?;
    let shared = shortest(&cast, false).ok_or("no shared trial route")?;
    let solo = shortest(&[candidate], false).ok_or("no solo route")?;
    if (old.len(), shared.len(), solo.len()) != (10, 21, 9) {
        return Err("challenger disagrees with the trainer's route lengths".into());
    }
    let old_chords = shortest(&cast[..3], true).ok_or("no chorded control route")?;
    let chords = shortest(&cast, true).ok_or("no chorded trial route")?;
    let solo_chords = shortest(&[candidate], true).ok_or("no chorded challenger route")?;
    if (old_chords.len(), chords.len(), solo_chords.len()) != (6, 11, 6) {
        return Err("unexpected combined action lengths".into());
    }
    let mut report = format!(
        "T0 gaze and reveal parity on {}. Single buttons: control {} ({}), shared {} ({}), challenger solo {} ({}). Policy {POLICY}.\n",
        core.display(),
        old.len(),
        old.concat(),
        shared.len(),
        shared.concat(),
        solo.len(),
        solo.concat()
    );
    writeln!(
        report,
        "Direction and action together: control 6 ({}), shared 11 ({}), solo 6 ({}).",
        old_chords.join(" "),
        chords.join(" "),
        solo_chords.join(" ")
    )
    .unwrap();
    let mut trial = None;
    for volunteer in cast {
        let rom = image(repo, volunteer)?;
        let challenger = matches!(volunteer, Volunteer::Challenger(_));
        replay(core, &rom, volunteer, &old, !challenger)?;
        replay(core, &rom, volunteer, &shared, true)?;
        replay(core, &rom, volunteer, &old_chords, !challenger)?;
        replay(core, &rom, volunteer, &chords, true)?;
        writeln!(report, "{} ROM {}", volunteer.name(), sfc::sha256_hex(&rom)).unwrap();
        if challenger {
            replay(core, &rom, volunteer, &solo, true)?;
            replay(core, &rom, volunteer, &solo_chords, true)?;
            replay(
                core,
                &rom,
                volunteer,
                &["R", "A", "L", "B", "L", "A", "R", "B", "R", "A", "L", "B"],
                true,
            )?;
            replay(core, &rom, volunteer, &["R", "Y", "L", "B"], false)?;
            trial = Some(rom);
        }
    }
    if let Some(path) = out {
        rombuild::publish_file(path, &trial.ok_or("missing challenger ROM")?, false)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_show_and_input_contract() {
        use Volunteer::*;
        assert_eq!(
            shortest(&[Learned, Attentive, Distracted], true)
                .unwrap()
                .len(),
            6
        );
        assert_eq!(
            shortest(&[Learned, Attentive, Distracted], false)
                .map(|p| p.concat())
                .as_deref(),
            Some("RYLBYRBYLB")
        );
        assert_eq!(
            shortest(&[Learned], false).map(|p| p.concat()).as_deref(),
            Some("AABARBALB")
        );
        assert!(shortest(&[Challenger([0; 32])], false).is_none());
        for input in ["", "010", &"0".repeat(32), &"1".repeat(33), &"z".repeat(32)] {
            assert!(parse(input).is_err());
        }
    }
}
