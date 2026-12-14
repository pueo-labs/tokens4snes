//! T0 native parity for intent features and sparse class scores.

use super::model::Model;
use crate::{emu, rombuild, sfc};
use std::{fmt::Write as _, path::Path};

const MARKER: &[u8] = b"TOKENS4SNES-INTENT-SCORE\0";
const MAX_CASES: usize = 128;
const MAX_FEATURES: usize = 10_000;
const FRAME_CAP: u32 = 120;
const TEXT_FRAME_CAP: u32 = 360;
const MAX_TEXT_BYTES: usize = 4096;
const BITMAP_BYTES: usize = 257;
const BITMAP_OUTPUT: usize = 0x4000;
const MAILBOX: usize = 0x10;
const OUTPUT: usize = 0x400;
const STRIDE: usize = 18;

struct Case {
    hits: Vec<u16>,
    scores: [i32; 4],
}

pub(super) fn predict(scores: [i32; 4]) -> u16 {
    let max = *scores.iter().max().unwrap();
    let mut winners = scores
        .iter()
        .enumerate()
        .filter(|&(_, &score)| score == max);
    let first = winners.next().unwrap().0;
    if winners.next().is_some() {
        0
    } else {
        first as u16
    }
}

fn table<T: std::fmt::Display>(out: &mut String, directive: &str, values: &[T]) {
    for row in values.chunks(16) {
        write!(out, "    .{directive} ").unwrap();
        for (i, value) in row.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            write!(out, "{value}").unwrap();
        }
        out.push('\n');
    }
}

fn source(model: &Model, cases: &[Case], text: Option<&[&str]>) -> String {
    let mut out = format!(
        "REQUESTS = {}\nINTENT_RANGED = {}\n.macro intent_weights\n",
        cases.len(),
        usize::from(model.ranged()),
    );
    let weights: Vec<_> = model.coefficients().iter().map(|&w| w as u8).collect();
    table(&mut out, "byte", &weights);
    out.push_str(".endmacro\n.macro intent_requests\n");
    if let Some(text) = text {
        for request in text {
            table(&mut out, "word", &[request.len()]);
            table(&mut out, "byte", request.as_bytes());
        }
    } else {
        for case in cases {
            table(&mut out, "word", &[case.hits.len()]);
            table(&mut out, "word", &case.hits);
        }
    }
    out.push_str(".endmacro\n");
    out
}

fn prove(wram: &[u8], cases: &[Case], offset: usize) -> Result<(), String> {
    if wram.get(MAILBOX..MAILBOX + 2) != Some(&[1, 0])
        || wram.get(0x18..0x1a) != Some(&(cases.len() as u16).to_le_bytes())
    {
        return Err("native intent fixture failed or has incomplete records".into());
    }
    for (i, case) in cases.iter().enumerate() {
        let start = OUTPUT + i * STRIDE;
        let row = wram
            .get(start..start + STRIDE)
            .ok_or("truncated native intent receipt")?;
        for (class, (&expected, word)) in case
            .scores
            .iter()
            .zip(row[..16].as_chunks::<4>().0)
            .enumerate()
        {
            let actual = i32::from_le_bytes(*word);
            if actual != expected {
                return Err(format!(
                    "native intent case {} class {class}: expected {expected}, got {actual}",
                    offset + i
                ));
            }
        }
        let actual_class = u16::from_le_bytes([row[16], row[17]]);
        let expected_class = predict(case.scores);
        if actual_class != expected_class {
            return Err(format!(
                "native intent case {} class decision: expected {expected_class}, got {actual_class}",
                offset + i
            ));
        }
    }
    Ok(())
}

fn prove_bitmaps(wram: &[u8], cases: &[Case], offset: usize) -> Result<(), String> {
    for (i, case) in cases.iter().enumerate() {
        let start = BITMAP_OUTPUT + i * BITMAP_BYTES;
        let observed = wram
            .get(start..start + BITMAP_BYTES)
            .ok_or("truncated native intent bitmap receipt")?;
        let mut expected = [0u8; BITMAP_BYTES];
        for &id in &case.hits {
            let id = usize::from(id);
            expected[id / 8] |= 1 << (id % 8);
        }
        for (byte, (&got, &want)) in observed.iter().zip(&expected).enumerate() {
            if got != want {
                let bit = (got ^ want).trailing_zeros() as usize;
                return Err(format!(
                    "native intent case {} bitmap differs first at feature {}",
                    offset + i,
                    byte * 8 + bit,
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn verify(
    repo: &Path,
    model: &Model,
    requests: &[&str],
    core: &Path,
) -> Result<String, String> {
    verify_mode(repo, model, requests, core, false)
}

pub(super) fn verify_text(
    repo: &Path,
    model: &Model,
    requests: &[&str],
    core: &Path,
) -> Result<String, String> {
    verify_mode(repo, model, requests, core, true)
}

fn run_batch(
    repo: &Path,
    core: &Path,
    model: &Model,
    cases: &[Case],
    text: Option<&[&str]>,
    offset: usize,
) -> Result<String, String> {
    let raw_text = text.is_some();
    let src = source(model, cases, text);
    let defines: &[&str] = if raw_text { &["INTENT_TEXT"] } else { &[] };
    let rom = rombuild::diagnostic_with_include(
        repo,
        "bench_intent.s",
        defines,
        MARKER,
        Some(("intent_fixture.inc", &src)),
    )?;
    let cap = if raw_text { TEXT_FRAME_CAP } else { FRAME_CAP };
    let run = emu::run_core(core, &rom, MAILBOX, 1, cap, false)?;
    if raw_text {
        prove_bitmaps(&run.wram, cases, offset)?;
    }
    prove(&run.wram, cases, offset)?;
    let fields = if raw_text {
        "all 2056 bitmap bits, "
    } else {
        ""
    };
    Ok(format!(
        "\nCases {offset}..{} matched {fields}all signed scores and class decisions, ROM {}.",
        offset + cases.len(),
        sfc::sha256_hex(&rom),
    ))
}

fn extreme_cases() -> [Case; 3] {
    [
        Case {
            hits: (0..768).collect(),
            scores: [-97536, 97536, 97535, -97536],
        },
        Case {
            hits: (0..767).collect(),
            scores: [-97409, 97409, 97409, -97409],
        },
        Case {
            hits: vec![2048],
            scores: [0, 0, 0, 1],
        },
    ]
}

pub(super) fn bounds(repo: &Path, core: &Path) -> Result<String, String> {
    let report = run_batch(repo, core, &Model::extremes(), &extreme_cases(), None, 0)?;
    Ok(format!(
        "T0 prehashed carry, borrow and tie cases on {}.{report}",
        core.display()
    ))
}

fn verify_mode(
    repo: &Path,
    model: &Model,
    requests: &[&str],
    core: &Path,
    raw_text: bool,
) -> Result<String, String> {
    if requests.is_empty() {
        return Err("native intent verification requires at least one request".into());
    }
    let scope = if raw_text {
        "raw ASCII intent features and scoring"
    } else {
        "prehashed intent scoring"
    };
    let digits = if model.ranged() { "range" } else { "masked" };
    let mut report = format!(
        "T0 {scope} ({digits} digits) on {}. {} request(s).",
        core.display(),
        requests.len(),
    );
    let execute = |cases: &[Case], offset: usize, out: &mut String| -> Result<(), String> {
        let text = raw_text.then(|| &requests[offset..offset + cases.len()]);
        out.push_str(&run_batch(repo, core, model, cases, text, offset)?);
        Ok(())
    };

    let mut batch = Vec::new();
    let mut payload = 0;
    let limit = if raw_text {
        MAX_TEXT_BYTES
    } else {
        MAX_FEATURES
    };
    let mut offset = 0;
    for &request in requests {
        let hits = model.hits(request)?;
        let size = if raw_text { request.len() } else { hits.len() };
        if batch.len() == MAX_CASES || payload + size > limit {
            execute(&batch, offset, &mut report)?;
            offset += batch.len();
            batch.clear();
            payload = 0;
        }
        payload += size;
        batch.push(Case {
            hits,
            scores: model.scores(request)?,
        });
    }
    execute(&batch, offset, &mut report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(cases: &[Case]) -> Vec<u8> {
        let mut ram = vec![0; OUTPUT];
        ram[MAILBOX] = 1;
        ram[0x18..0x1a].copy_from_slice(&(cases.len() as u16).to_le_bytes());
        for case in cases {
            for score in case.scores {
                ram.extend(score.to_le_bytes());
            }
            ram.extend(predict(case.scores).to_le_bytes());
        }
        ram
    }

    #[test]
    fn native_input_tables_match_the_independent_extremes() {
        let model = Model::extremes();
        let cases = extreme_cases();
        for (case, decision) in cases.iter().zip([1, 0, 3]) {
            assert_eq!(predict(case.scores), decision);
            for (row, score) in model
                .coefficients()
                .as_chunks::<2049>()
                .0
                .iter()
                .zip(case.scores)
            {
                assert_eq!(
                    case.hits
                        .iter()
                        .map(|&i| i32::from(row[usize::from(i)]))
                        .sum::<i32>(),
                    score
                );
            }
        }
        let source_ids = source(&model, &cases, None);
        assert!(source_ids.contains("REQUESTS = 3\nINTENT_RANGED = 0"));
        assert!(source_ids.contains(".word 768\n    .word 0,1,2,3"));
        let raw = source(&model, &cases[..1], Some(&["X!"]));
        assert!(raw.ends_with(".word 2\n    .byte 88,33\n.endmacro\n"));
        let repo = Path::new(".");
        assert!(verify(repo, &model, &[], repo).is_err());
        assert!(verify_text(repo, &model, &["\t"], repo).is_err());
    }

    #[test]
    fn bitmap_receipt_checks_every_feature_and_unused_padding() {
        let cases = [
            Case {
                hits: vec![0, 7, 8, 2047, 2048],
                scores: [0; 4],
            },
            Case {
                hits: vec![16, 2048],
                scores: [0; 4],
            },
        ];
        let mut ram = vec![0; BITMAP_OUTPUT + 2 * BITMAP_BYTES];
        for (case, changes) in [
            (0, [(0, 129), (1, 1), (255, 128), (256, 1)].as_slice()),
            (1, [(2, 1), (256, 1)].as_slice()),
        ] {
            for &(byte, value) in changes {
                ram[BITMAP_OUTPUT + case * BITMAP_BYTES + byte] = value;
            }
        }
        assert!(prove_bitmaps(&ram, &cases, 10).is_ok());
        assert!(prove_bitmaps(&ram[..ram.len() - 1], &cases, 10).is_err());
        ram[BITMAP_OUTPUT + 256] ^= 128;
        assert!(
            prove_bitmaps(&ram, &cases, 10)
                .unwrap_err()
                .contains("2055")
        );
    }

    #[test]
    fn proves_signed_scores_including_cross_word_and_tied_cases() {
        let cases = [
            Case {
                hits: vec![2048],
                scores: [-97_536, 97_536, -65_536, 65_536],
            },
            Case {
                hits: vec![2048],
                scores: [-999, 65_537, 65_537, -1],
            },
            Case {
                hits: vec![2048],
                scores: [-99, -98, -97, -96],
            },
        ];
        assert_eq!(predict(cases[0].scores), 1);
        assert_eq!(predict(cases[1].scores), 0);
        assert_eq!(predict(cases[2].scores), 3);
        let ram = receipt(&cases);
        assert!(prove(&ram, &cases, 10).is_ok());
        assert!(prove(&ram[..ram.len() - 1], &cases, 10).is_err());
        for byte in [0x11, 0x18, OUTPUT + 2, OUTPUT + STRIDE + 16] {
            let mut bad = ram.clone();
            bad[byte] ^= 1;
            assert!(prove(&bad, &cases, 10).is_err());
        }
    }
}
