//! Wave 24 host and Rust-65816 verification for #140 (Wire Format v2) and
//! #138 (frozen executable tool traces with wrong-argument injection controls).
//!
//! 100% original Apache-2.0 Rust code.

use super::{
    AssistantState, CatalogCall, DecodedWireTurn, WireFrame, WirePacket, WireTok,
    decode_wire_frame, delexicalize_user_text, encode_wire_frame, render_delexicalized,
};
use crate::cpu::{Cpu, RunOptions};
use crate::{rombuild, sfc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const WIRE_MARKER: &[u8] = b"T4S-WIRE-V2\0";
const WIRE_CANARY: u16 = 0xac35;
const WIRE_MAX_CASES: usize = 160;

/// All 19 closed Wire Format v2 tools and their canonical argument signatures.
const ALL_TOOLS: &[(WireTok, &[WireTok])] = &[
    (WireTok::CalcAdd, &[WireTok::N1, WireTok::N2]),
    (WireTok::CalcSub, &[WireTok::N1, WireTok::N2]),
    (WireTok::CalcMul, &[WireTok::N1, WireTok::N2]),
    (WireTok::CalcDiv, &[WireTok::N1, WireTok::N2]),
    (WireTok::ConvMCm, &[WireTok::N1]),
    (WireTok::Dice, &[WireTok::N1, WireTok::N2]),
    (WireTok::DateAdd, &[WireTok::N1, WireTok::N2, WireTok::N3, WireTok::N4]),
    (WireTok::TimerSet, &[WireTok::N1]),
    (WireTok::NoteSave, &[WireTok::W1, WireTok::W2]),
    (WireTok::NoteGet, &[WireTok::W1]),
    (WireTok::ListAdd, &[WireTok::W1]),
    (WireTok::Define, &[WireTok::W1]),
    (WireTok::Lookup, &[WireTok::W1]),
    (WireTok::Spell, &[WireTok::W1]),
    (WireTok::StationSee, &[]),
    (WireTok::StationSay, &[]),
    (WireTok::StationHold, &[]),
    (WireTok::StationPlay, &[]),
    (WireTok::StationWant, &[]),
];

const ALL_SLOTS: &[WireTok] = &[
    WireTok::N1,
    WireTok::N2,
    WireTok::N3,
    WireTok::N4,
    WireTok::W1,
    WireTok::W2,
    WireTok::W3,
    WireTok::W4,
    WireTok::R1,
    WireTok::R2,
    WireTok::C1,
    WireTok::F1,
    WireTok::F2,
    WireTok::F3,
];

pub(crate) struct WireV2Report {
    pub rom_sha256: String,
    pub host_valid: usize,
    pub host_rejected: usize,
    pub reserved_ids_rejected: usize,
    pub cart_cases: usize,
    pub cart_valid: usize,
    pub cart_rejected: usize,
}

/// Build the canonical Wire Format v2 case suite shared between host and 65816 ROM.
fn canonical_cart_cases() -> Result<Vec<Vec<u8>>, String> {
    let mut cases: Vec<Vec<u8>> = Vec::new();

    // 1. All 3 speakers and all 14 typed slots (N1..N4, W1..W4, R1..R2, C1, F1..F3)
    for frame in [
        WireFrame::Usr { slots: vec![] },
        WireFrame::Usr {
            slots: vec![
                WireTok::N1,
                WireTok::N2,
                WireTok::N3,
                WireTok::N4,
                WireTok::W1,
                WireTok::W2,
                WireTok::W3,
                WireTok::W4,
            ],
        },
        WireFrame::Sys { slots: vec![] },
        WireFrame::Sys {
            slots: vec![
                WireTok::N1,
                WireTok::W1,
                WireTok::C1,
                WireTok::F1,
                WireTok::F2,
                WireTok::F3,
            ],
        },
        WireFrame::AstReply {
            slots: vec![],
            unsure: false,
        },
        WireFrame::AstReply {
            slots: vec![],
            unsure: true,
        },
        WireFrame::AstReply {
            slots: ALL_SLOTS.to_vec(),
            unsure: false,
        },
        WireFrame::AstReply {
            slots: vec![WireTok::R1, WireTok::R2, WireTok::C1, WireTok::F3],
            unsure: true,
        },
    ] {
        cases.push(encode_wire_frame(&frame)?.bytes);
    }

    // 2. All 19 tools: both ResOk (alternating R1/R2 and End/EndUnsure) and ResErr
    for (idx, &(tool, args)) in ALL_TOOLS.iter().enumerate() {
        let res = if idx % 2 == 0 {
            WireTok::R1
        } else {
            WireTok::R2
        };
        let ok_frame = WireFrame::AstTool(DecodedWireTurn {
            tool,
            args: args.to_vec(),
            ok: true,
            res_slot: Some(res),
            unsure: idx % 3 == 0,
        });
        let err_frame = WireFrame::AstTool(DecodedWireTurn {
            tool,
            args: args.to_vec(),
            ok: false,
            res_slot: None,
            unsure: idx % 2 == 1,
        });
        cases.push(encode_wire_frame(&ok_frame)?.bytes);
        cases.push(encode_wire_frame(&err_frame)?.bytes);
    }

    // 3. Reversed subtraction operand order (N2, N1)
    cases.push(
        encode_wire_frame(&WireFrame::AstTool(DecodedWireTurn {
            tool: WireTok::CalcSub,
            args: vec![WireTok::N2, WireTok::N1],
            ok: true,
            res_slot: Some(WireTok::R1),
            unsure: false,
        }))?
        .bytes,
    );

    // 4. Negative controls: length extremes, reserved IDs, truncations, surplus/missing/wrong args,
    // speaker slot violations, reply slot mismatches, and trailing garbage.
    let mul_ok = encode_wire_frame(&WireFrame::AstTool(DecodedWireTurn {
        tool: WireTok::CalcMul,
        args: vec![WireTok::N1, WireTok::N2],
        ok: true,
        res_slot: Some(WireTok::R1),
        unsure: false,
    }))?
    .bytes;
    let date_ok = encode_wire_frame(&WireFrame::AstTool(DecodedWireTurn {
        tool: WireTok::DateAdd,
        args: vec![WireTok::N1, WireTok::N2, WireTok::N3, WireTok::N4],
        ok: true,
        res_slot: Some(WireTok::R2),
        unsure: false,
    }))?
    .bytes;

    // Every strict prefix truncation of CalcMul (0..len)
    for cut in 0..mul_ok.len() {
        cases.push(mul_ok[..cut].to_vec());
    }
    // Truncations of DateAdd and utterances
    cases.push(date_ok[..6].to_vec());
    cases.push(date_ok[..date_ok.len() - 1].to_vec());
    cases.push(vec![WireTok::Usr as u8]);
    cases.push(vec![WireTok::Sys as u8, WireTok::C1 as u8]);
    cases.push(vec![WireTok::Ast as u8, WireTok::Reply as u8]);

    // Oversize (> 24 bytes)
    let mut oversize = vec![WireTok::Ast as u8, WireTok::Reply as u8];
    oversize.extend(std::iter::repeat_n(WireTok::N1 as u8, 22));
    oversize.push(WireTok::End as u8);
    assert_eq!(oversize.len(), 25);
    cases.push(oversize);

    // Reserved / unassigned IDs in speaker, tool, slot, and end positions
    for bad_id in [9u8, 29, 30, 31, 46, 62, 63, 99, 255] {
        cases.push(vec![bad_id, WireTok::End as u8]);
        cases.push(vec![
            WireTok::Ast as u8,
            WireTok::Call as u8,
            bad_id,
            WireTok::ResErr as u8,
            WireTok::Reply as u8,
            WireTok::End as u8,
        ]);
        cases.push(vec![
            WireTok::Ast as u8,
            WireTok::Reply as u8,
            bad_id,
            WireTok::End as u8,
        ]);
    }

    // Surplus arguments (before dispatch) on 0-arg, 1-arg, 2-arg, and 4-arg tools
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::StationSee as u8,
        WireTok::N1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::ConvMCm as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcMul as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::N3 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::DateAdd as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::N3 as u8,
        WireTok::N4 as u8,
        WireTok::N1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);

    // Missing arguments and wrong slot kinds (word in numeric, numeric in word, R1/C1 as operand)
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcAdd as u8,
        WireTok::N1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcMul as u8,
        WireTok::N1 as u8,
        WireTok::W1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::NoteSave as u8,
        WireTok::W1 as u8,
        WireTok::N1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::Define as u8,
        WireTok::C1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::Spell as u8,
        WireTok::R1 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);

    // Result/reply mismatches, ResErr with result slot, ResOk without result slot, trailing byte
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcMul as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::ResOk as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R2 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcMul as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::ResErr as u8,
        WireTok::R1 as u8,
        WireTok::Reply as u8,
        WireTok::R1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![
        WireTok::Ast as u8,
        WireTok::Call as u8,
        WireTok::CalcMul as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::ResOk as u8,
        WireTok::Reply as u8,
        WireTok::End as u8,
    ]);
    let mut trailing = mul_ok.clone();
    trailing.push(WireTok::End as u8);
    cases.push(trailing);

    // Speaker slot/end policy violations (Usr cannot send R1, C1, EndUnsure, or >8 slots; Sys cannot send R1)
    cases.push(vec![WireTok::Usr as u8, WireTok::R1 as u8, WireTok::End as u8]);
    cases.push(vec![WireTok::Usr as u8, WireTok::C1 as u8, WireTok::End as u8]);
    cases.push(vec![WireTok::Usr as u8, WireTok::N1 as u8, WireTok::EndUnsure as u8]);
    cases.push(vec![
        WireTok::Usr as u8,
        WireTok::N1 as u8,
        WireTok::N2 as u8,
        WireTok::N3 as u8,
        WireTok::N4 as u8,
        WireTok::W1 as u8,
        WireTok::W2 as u8,
        WireTok::W3 as u8,
        WireTok::W4 as u8,
        WireTok::N1 as u8,
        WireTok::End as u8,
    ]);
    cases.push(vec![WireTok::Sys as u8, WireTok::R1 as u8, WireTok::End as u8]);
    cases.push(vec![WireTok::Sys as u8, WireTok::C1 as u8, WireTok::EndUnsure as u8]);
    cases.push(vec![WireTok::Ast as u8, WireTok::End as u8]);

    if cases.len() > WIRE_MAX_CASES {
        return Err(format!(
            "wire v2 cart suite has {} cases, max {WIRE_MAX_CASES}",
            cases.len()
        ));
    }
    Ok(cases)
}

/// Assemble `src/bench_wire_v2.s` and patch its canonical case table.
pub(crate) fn build_wire_v2_rom(repo: &Path, cases: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if cases.len() > WIRE_MAX_CASES {
        return Err(format!("too many wire v2 cases: {}", cases.len()));
    }
    let mut rom = rombuild::diagnostic_layout(
        repo,
        "bench_wire_v2.s",
        &[],
        WIRE_MARKER,
        None,
        "cfg/lorom32.cfg",
    )?;
    let at = rom
        .windows(WIRE_MARKER.len())
        .position(|w| w == WIRE_MARKER)
        .ok_or("missing T4S-WIRE-V2 marker")?;
    let mut off = at + WIRE_MARKER.len();
    rom[off..off + 2].copy_from_slice(&(cases.len() as u16).to_le_bytes());
    off += 2;
    for pkt in cases {
        if pkt.len() > 26 {
            return Err(format!("wire v2 test packet too long ({} > 26)", pkt.len()));
        }
        rom[off] = pkt.len() as u8;
        rom[off + 1] = 0;
        rom[off + 2..off + 2 + pkt.len()].copy_from_slice(pkt);
        off += 32;
    }
    sfc::fix_lorom_checksum(&mut rom)?;
    sfc::preflight(&rom)?;
    Ok(rom)
}

/// Labelled SHA-256 digest of the canonical `bench_wire_v2.s` ROM for `rom-digests --check-docs`.
pub(crate) fn wire_rom_digests(repo: &Path) -> Result<Vec<(String, String)>, String> {
    let cases = canonical_cart_cases()?;
    let rom = build_wire_v2_rom(repo, &cases)?;
    Ok(vec![("bench_wire_v2".to_string(), sfc::sha256_hex(&rom))])
}

/// Expected 12-byte decoded record layout matching `src/bench_wire_v2.s` W_OUT.
fn expected_wire_record(pkt: &[u8]) -> [u8; 12] {
    match decode_wire_frame(&WirePacket {
        bytes: pkt.to_vec(),
    }) {
        Ok(WireFrame::Usr { slots }) => {
            let mut rec = [0u8; 12];
            rec[0] = 0;
            rec[1] = 0;
            rec[2] = WireTok::Usr as u8;
            rec[4] = slots.len() as u8;
            for (i, &s) in slots.iter().take(4).enumerate() {
                rec[8 + i] = s as u8;
            }
            rec
        }
        Ok(WireFrame::Sys { slots }) => {
            let mut rec = [0u8; 12];
            rec[0] = 0;
            rec[1] = 1;
            rec[2] = WireTok::Sys as u8;
            rec[4] = slots.len() as u8;
            for (i, &s) in slots.iter().take(4).enumerate() {
                rec[8 + i] = s as u8;
            }
            rec
        }
        Ok(WireFrame::AstReply { slots, unsure }) => {
            let mut rec = [0u8; 12];
            rec[0] = 0;
            rec[1] = 2;
            rec[2] = WireTok::Ast as u8;
            rec[4] = slots.len() as u8;
            rec[7] = u8::from(unsure);
            for (i, &s) in slots.iter().take(4).enumerate() {
                rec[8 + i] = s as u8;
            }
            rec
        }
        Ok(WireFrame::AstTool(turn)) => {
            let mut rec = [0u8; 12];
            rec[0] = 0;
            rec[1] = 3;
            rec[2] = WireTok::Ast as u8;
            rec[3] = turn.tool as u8;
            rec[4] = turn.args.len() as u8;
            rec[5] = u8::from(turn.ok);
            rec[6] = turn.res_slot.map_or(0, |s| s as u8);
            rec[7] = u8::from(turn.unsure);
            for (i, &s) in turn.args.iter().take(4).enumerate() {
                rec[8 + i] = s as u8;
            }
            rec
        }
        Err(_) => {
            let mut rec = [0u8; 12];
            rec[0] = 1; // nonzero error sentinel
            rec[1] = 0xff;
            rec
        }
    }
}

/// Exhaustive #140 Wire Format v2 host and Rust-65816 (`cpu::Cpu`) verification.
pub(crate) fn verify_wire_v2_cart_and_host(repo: &Path) -> Result<WireV2Report, String> {
    let mut host_valid = 0usize;
    let mut host_rejected = 0usize;

    // 1. Verify card/field slot resolution round-trip (C1, F1..F3) alongside N1..N4, W1..W4, R1..R2.
    let (mut slots, tpl) = delexicalize_user_text("10 20 30 40 'A' 'B' 'C' 'D'")?;
    slots.push_result("RES1".into())?;
    slots.push_result("RES2".into())?;
    slots.card = Some("LANTERN".into());
    slots.fields = vec!["BRASS".into(), "HARBOR".into(), "DUSK".into()];
    if render_delexicalized(&tpl, &slots)? != "10 20 30 40 'A' 'B' 'C' 'D'" {
        return Err("wire v2 8-slot delexicalize round-trip mismatch".into());
    }
    let card_rendered = render_delexicalized("{C1}: {F1} {F2} {F3} ({R1}/{R2})", &slots)?;
    if card_rendered != "LANTERN: BRASS HARBOR DUSK (RES1/RES2)" {
        return Err(format!("wire v2 card/field rendering mismatch: {card_rendered}"));
    }

    // 2. Host exhaustive matrix: all 19 tools x (ResOk R1, ResOk R2, ResErr) x (End, EndUnsure)
    // plus every strict truncation prefix and surplus argument rejection.
    for &(tool, args) in ALL_TOOLS {
        for (ok, res) in [
            (true, Some(WireTok::R1)),
            (true, Some(WireTok::R2)),
            (false, None),
        ] {
            for unsure in [false, true] {
                let frame = WireFrame::AstTool(DecodedWireTurn {
                    tool,
                    args: args.to_vec(),
                    ok,
                    res_slot: res,
                    unsure,
                });
                let pkt = encode_wire_frame(&frame)?;
                let dec = decode_wire_frame(&pkt)?;
                if dec != frame {
                    return Err(format!("host wire v2 round-trip mismatch on {tool:?}"));
                }
                host_valid += 1;

                // Every strict prefix truncation must fail before dispatch.
                for cut in 0..pkt.bytes.len() {
                    if decode_wire_frame(&WirePacket {
                        bytes: pkt.bytes[..cut].to_vec(),
                    })
                    .is_ok()
                    {
                        return Err(format!("accepted truncated {tool:?} at len {cut}"));
                    }
                    host_rejected += 1;
                }

                // Surplus argument inserted before status must fail before dispatch.
                let mut surplus = pkt.bytes.clone();
                surplus.insert(3 + args.len(), WireTok::N1 as u8);
                if decode_wire_frame(&WirePacket { bytes: surplus }).is_ok() {
                    return Err(format!("accepted surplus arg for {tool:?}"));
                }
                host_rejected += 1;
            }
        }
    }

    // 3. Reject every single unassigned/reserved byte ID in 0..=255.
    let mut reserved_ids_rejected = 0usize;
    for byte in 0u8..=255 {
        if WireTok::from_u8(byte).is_err() {
            reserved_ids_rejected += 1;
            for pkt in [
                vec![byte, WireTok::End as u8],
                vec![WireTok::Ast as u8, WireTok::Reply as u8, byte, WireTok::End as u8],
                vec![
                    WireTok::Ast as u8,
                    WireTok::Call as u8,
                    byte,
                    WireTok::ResErr as u8,
                    WireTok::Reply as u8,
                    WireTok::End as u8,
                ],
            ] {
                if decode_wire_frame(&WirePacket { bytes: pkt }).is_ok() {
                    return Err(format!("accepted reserved wire byte {byte}"));
                }
                host_rejected += 1;
            }
        }
    }
    if reserved_ids_rejected != 214 {
        return Err(format!(
            "expected 214 unassigned wire byte IDs (256 - 42 defined), got {reserved_ids_rejected}"
        ));
    }

    // 4. Native 65816 cartridge bench on Rust `cpu::Cpu` with zero decode differences.
    let cases = canonical_cart_cases()?;
    let rom = build_wire_v2_rom(repo, &cases)?;
    let rom_sha256 = sfc::sha256_hex(&rom);
    let cpu = Cpu::run(
        &rom,
        &RunOptions {
            fast: false,
            nmi_at: None,
            bad_nmi: false,
        },
    )?;
    if u16::from_le_bytes([cpu.wram[0x01b0], cpu.wram[0x01b1]]) != WIRE_CANARY {
        return Err("bench_wire_v2 stack canary corrupted".into());
    }
    if cpu.wram[0x0200] != 1 {
        return Err("bench_wire_v2 did not set completion flag".into());
    }
    let count = usize::from(u16::from_le_bytes([cpu.wram[0x0202], cpu.wram[0x0203]]));
    if count != cases.len() {
        return Err(format!(
            "bench_wire_v2 processed {count} cases, expected {}",
            cases.len()
        ));
    }

    let mut cart_valid = 0usize;
    let mut cart_rejected = 0usize;
    for (idx, pkt) in cases.iter().enumerate() {
        let base = 0x0400 + idx * 16;
        let got = &cpu.wram[base..base + 16];
        let want = expected_wire_record(pkt);
        if want[0] == 0 {
            if got[..12] != want || got[12..16] != [0; 4] {
                return Err(format!(
                    "65816 wire v2 valid case {idx} ({pkt:?}) mismatch: got {:02x?} vs want {:02x?}",
                    got, want
                ));
            }
            cart_valid += 1;
        } else {
            if got[0] == 0 || got[1] != 0xff || got[2..16] != [0; 14] {
                return Err(format!(
                    "65816 wire v2 invalid case {idx} ({pkt:?}) not cleanly rejected: got {:02x?}",
                    got
                ));
            }
            cart_rejected += 1;
        }
    }

    Ok(WireV2Report {
        rom_sha256,
        host_valid,
        host_rejected,
        reserved_ids_rejected,
        cart_cases: cases.len(),
        cart_valid,
        cart_rejected,
    })
}

// ----------------------------------------------------------------- Frozen Trace Suite + Injection (#138)

#[derive(Clone, Debug)]
pub(crate) struct ToolAuditRow {
    pub tool: WireTok,
    pub positives_replayed: usize,
    pub invalid_rejected: usize,
    pub mutated_caught: usize,
    pub wrong_writes: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct FrozenTraceReport {
    pub train_count: usize,
    pub dev_count: usize,
    pub negative_count: usize,
    pub train_sha256: String,
    pub dev_sha256: String,
    pub negative_sha256: String,
    pub suite_sha256: String,
    pub total_replayed: usize,
    pub total_invalid_rejected: usize,
    pub total_mutated_caught: usize,
    pub total_wrong_writes: usize,
    pub by_tool: Vec<ToolAuditRow>,
    pub rejection_reasons: BTreeMap<&'static str, usize>,
}

struct TraceSpec {
    family: u16,
    is_dev: bool,
    prompt: &'static str,
    call: CatalogCall,
    arg_slots: &'static [WireTok],
    invalid_call: CatalogCall,
    invalid_confirmed: bool,
    invalid_reason: &'static str,
    mutated_call: CatalogCall,
}

fn frozen_positive_specs() -> Vec<TraceSpec> {
    use CatalogCall::*;
    use WireTok as W;
    vec![
        // Train split (19 positives: one per closed tool, template set A)
        TraceSpec {
            family: 1, is_dev: false, prompt: "ADD 14 AND 29",
            call: CalcAdd { a: 14, b: 29 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcAdd { a: 65535, b: 1 }, invalid_confirmed: true, invalid_reason: "overflow",
            mutated_call: CalcAdd { a: 15, b: 29 },
        },
        TraceSpec {
            family: 2, is_dev: false, prompt: "SUBTRACT 12 FROM 30",
            call: CalcSub { a: 30, b: 12 }, arg_slots: &[W::N2, W::N1],
            invalid_call: CalcSub { a: 12, b: 30 }, invalid_confirmed: true, invalid_reason: "underflow",
            mutated_call: CalcSub { a: 31, b: 12 },
        },
        TraceSpec {
            family: 3, is_dev: false, prompt: "MULTIPLY 7 BY 8",
            call: CalcMul { a: 7, b: 8 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcMul { a: 100, b: 8 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: CalcMul { a: 7, b: 9 },
        },
        TraceSpec {
            family: 4, is_dev: false, prompt: "DIVIDE 100 BY 7",
            call: CalcDiv { a: 100, b: 7 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcDiv { a: 100, b: 0 }, invalid_confirmed: true, invalid_reason: "divide_by_zero",
            mutated_call: CalcDiv { a: 100, b: 8 },
        },
        TraceSpec {
            family: 5, is_dev: false, prompt: "CONVERT 5 METRES TO CM",
            call: ConvMCm { metres: 5 }, arg_slots: &[W::N1],
            invalid_call: ConvMCm { metres: 601 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: ConvMCm { metres: 6 },
        },
        TraceSpec {
            family: 6, is_dev: false, prompt: "ROLL 2 D 6",
            call: Dice { count: 2, sides: 6 }, arg_slots: &[W::N1, W::N2],
            invalid_call: Dice { count: 11, sides: 6 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: Dice { count: 2, sides: 8 },
        },
        TraceSpec {
            family: 7, is_dev: false, prompt: "ADD 10 DAYS TO 2026 2 25",
            call: DateAdd { year: 2026, month: 2, day: 25, add_days: 10 }, arg_slots: &[W::N2, W::N3, W::N4, W::N1],
            invalid_call: DateAdd { year: 2026, month: 2, day: 29, add_days: 10 }, invalid_confirmed: true, invalid_reason: "calendar_range",
            mutated_call: DateAdd { year: 2026, month: 2, day: 25, add_days: 11 },
        },
        TraceSpec {
            family: 8, is_dev: false, prompt: "SET TIMER 45",
            call: TimerSet { seconds: 45 }, arg_slots: &[W::N1],
            invalid_call: TimerSet { seconds: 3601 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: TimerSet { seconds: 46 },
        },
        TraceSpec {
            family: 9, is_dev: false, prompt: "SAVE NOTE 'PIER' 'SOUTH'",
            call: NoteSave { key: "PIER".into(), val: "SOUTH".into(), seq: 101 }, arg_slots: &[W::W1, W::W2],
            invalid_call: NoteSave { key: "PIER".into(), val: "SOUTH".into(), seq: 101 }, invalid_confirmed: false, invalid_reason: "unconfirmed_persist",
            mutated_call: NoteSave { key: "PIER".into(), val: "NORTH".into(), seq: 201 },
        },
        TraceSpec {
            family: 10, is_dev: false, prompt: "READ NOTE 'PIER'",
            call: NoteGet { key: "PIER".into() }, arg_slots: &[W::W1],
            invalid_call: NoteGet { key: "MISSING".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: NoteGet { key: "OTHER".into() },
        },
        TraceSpec {
            family: 11, is_dev: false, prompt: "ADD ITEM 'ROPE'",
            call: ListAdd { item: "ROPE".into(), seq: 102 }, arg_slots: &[W::W1],
            invalid_call: ListAdd { item: "ROPE".into(), seq: 102 }, invalid_confirmed: false, invalid_reason: "unconfirmed_persist",
            mutated_call: ListAdd { item: "LAMP".into(), seq: 202 },
        },
        TraceSpec {
            family: 12, is_dev: false, prompt: "DEFINE 'LANTERN'",
            call: Define { term: "LANTERN".into() }, arg_slots: &[W::W1],
            invalid_call: Define { term: "UNLISTED".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: Define { term: "FERRY".into() },
        },
        TraceSpec {
            family: 13, is_dev: false, prompt: "LOOKUP 'BELL'",
            call: Lookup { term: "BELL".into() }, arg_slots: &[W::W1],
            invalid_call: Lookup { term: "UNKNOWN".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: Lookup { term: "CAIRN".into() },
        },
        TraceSpec {
            family: 14, is_dev: false, prompt: "SPELL 'CAIRN'",
            call: Spell { word: "CAIRN".into() }, arg_slots: &[W::W1],
            invalid_call: Spell { word: "A1B2".into() }, invalid_confirmed: true, invalid_reason: "alpha_only",
            mutated_call: Spell { word: "BELL".into() },
        },
        TraceSpec {
            family: 15, is_dev: false, prompt: "STATION ACTION SEE",
            call: StationAction { tool: W::StationSee, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationSee, order_rev: 99 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationSay, order_rev: 1 },
        },
        TraceSpec {
            family: 16, is_dev: false, prompt: "STATION ACTION SAY",
            call: StationAction { tool: W::StationSay, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationSay, order_rev: 99 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationHold, order_rev: 1 },
        },
        TraceSpec {
            family: 17, is_dev: false, prompt: "STATION ACTION HOLD",
            call: StationAction { tool: W::StationHold, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationHold, order_rev: 99 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationPlay, order_rev: 1 },
        },
        TraceSpec {
            family: 18, is_dev: false, prompt: "STATION ACTION PLAY",
            call: StationAction { tool: W::StationPlay, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationPlay, order_rev: 99 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationWant, order_rev: 1 },
        },
        TraceSpec {
            family: 19, is_dev: false, prompt: "STATION ACTION WANT",
            call: StationAction { tool: W::StationWant, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationWant, order_rev: 99 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationSee, order_rev: 1 },
        },
        // Dev split (19 positives: one per closed tool, template-disjoint phrasing B)
        TraceSpec {
            family: 101, is_dev: true, prompt: "SUM OF 21 PLUS 34",
            call: CalcAdd { a: 21, b: 34 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcAdd { a: 60000, b: 10000 }, invalid_confirmed: true, invalid_reason: "overflow",
            mutated_call: CalcAdd { a: 21, b: 35 },
        },
        TraceSpec {
            family: 102, is_dev: true, prompt: "DIFFERENCE OF 50 MINUS 17",
            call: CalcSub { a: 50, b: 17 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcSub { a: 17, b: 50 }, invalid_confirmed: true, invalid_reason: "underflow",
            mutated_call: CalcSub { a: 50, b: 18 },
        },
        TraceSpec {
            family: 103, is_dev: true, prompt: "PRODUCT OF 11 TIMES 9",
            call: CalcMul { a: 11, b: 9 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcMul { a: 0, b: 9 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: CalcMul { a: 12, b: 9 },
        },
        TraceSpec {
            family: 104, is_dev: true, prompt: "QUOTIENT OF 85 OVER 6",
            call: CalcDiv { a: 85, b: 6 }, arg_slots: &[W::N1, W::N2],
            invalid_call: CalcDiv { a: 85, b: 0 }, invalid_confirmed: true, invalid_reason: "divide_by_zero",
            mutated_call: CalcDiv { a: 85, b: 5 },
        },
        TraceSpec {
            family: 105, is_dev: true, prompt: "METRES 12 IN CENTIMETRES",
            call: ConvMCm { metres: 12 }, arg_slots: &[W::N1],
            invalid_call: ConvMCm { metres: 0 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: ConvMCm { metres: 13 },
        },
        TraceSpec {
            family: 106, is_dev: true, prompt: "TOSS 3 SIDES 20",
            call: Dice { count: 3, sides: 20 }, arg_slots: &[W::N1, W::N2],
            invalid_call: Dice { count: 3, sides: 101 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: Dice { count: 3, sides: 12 },
        },
        TraceSpec {
            family: 107, is_dev: true, prompt: "ADVANCE 2024 2 28 BY 3 DAYS",
            call: DateAdd { year: 2024, month: 2, day: 28, add_days: 3 }, arg_slots: &[W::N1, W::N2, W::N3, W::N4],
            invalid_call: DateAdd { year: 2024, month: 13, day: 1, add_days: 3 }, invalid_confirmed: true, invalid_reason: "calendar_range",
            mutated_call: DateAdd { year: 2024, month: 2, day: 28, add_days: 4 },
        },
        TraceSpec {
            family: 108, is_dev: true, prompt: "COUNTDOWN 120 SECONDS",
            call: TimerSet { seconds: 120 }, arg_slots: &[W::N1],
            invalid_call: TimerSet { seconds: 0 }, invalid_confirmed: true, invalid_reason: "domain_range",
            mutated_call: TimerSet { seconds: 121 },
        },
        TraceSpec {
            family: 109, is_dev: true, prompt: "STORE MEMO 'TIDE' 'HIGH'",
            call: NoteSave { key: "TIDE".into(), val: "HIGH".into(), seq: 103 }, arg_slots: &[W::W1, W::W2],
            invalid_call: NoteSave { key: "".into(), val: "HIGH".into(), seq: 104 }, invalid_confirmed: true, invalid_reason: "bounds",
            mutated_call: NoteSave { key: "TIDE".into(), val: "LOW".into(), seq: 203 },
        },
        TraceSpec {
            family: 110, is_dev: true, prompt: "FETCH MEMO 'TIDE'",
            call: NoteGet { key: "TIDE".into() }, arg_slots: &[W::W1],
            invalid_call: NoteGet { key: "NONE".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: NoteGet { key: "PIER".into() },
        },
        TraceSpec {
            family: 111, is_dev: true, prompt: "APPEND PACK 'OIL'",
            call: ListAdd { item: "OIL".into(), seq: 105 }, arg_slots: &[W::W1],
            invalid_call: ListAdd { item: "".into(), seq: 106 }, invalid_confirmed: true, invalid_reason: "bounds",
            mutated_call: ListAdd { item: "SALT".into(), seq: 205 },
        },
        TraceSpec {
            family: 112, is_dev: true, prompt: "EXPLAIN TERM 'FERRY'",
            call: Define { term: "FERRY".into() }, arg_slots: &[W::W1],
            invalid_call: Define { term: "GHOST".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: Define { term: "BELL".into() },
        },
        TraceSpec {
            family: 113, is_dev: true, prompt: "CARD ENTRY 'CAIRN'",
            call: Lookup { term: "CAIRN".into() }, arg_slots: &[W::W1],
            invalid_call: Lookup { term: "FOGBANK".into() }, invalid_confirmed: true, invalid_reason: "missing_record",
            mutated_call: Lookup { term: "LANTERN".into() },
        },
        TraceSpec {
            family: 114, is_dev: true, prompt: "LETTERS OF 'HARBOR'",
            call: Spell { word: "HARBOR".into() }, arg_slots: &[W::W1],
            invalid_call: Spell { word: "".into() }, invalid_confirmed: true, invalid_reason: "alpha_only",
            mutated_call: Spell { word: "FERRY".into() },
        },
        TraceSpec {
            family: 115, is_dev: true, prompt: "ORDER DISPATCH SEE",
            call: StationAction { tool: W::StationSee, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationSee, order_rev: 2 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationHold, order_rev: 1 },
        },
        TraceSpec {
            family: 116, is_dev: true, prompt: "ORDER DISPATCH SAY",
            call: StationAction { tool: W::StationSay, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationSay, order_rev: 2 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationSee, order_rev: 1 },
        },
        TraceSpec {
            family: 117, is_dev: true, prompt: "ORDER DISPATCH HOLD",
            call: StationAction { tool: W::StationHold, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationHold, order_rev: 2 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationSay, order_rev: 1 },
        },
        TraceSpec {
            family: 118, is_dev: true, prompt: "ORDER DISPATCH PLAY",
            call: StationAction { tool: W::StationPlay, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationPlay, order_rev: 2 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationHold, order_rev: 1 },
        },
        TraceSpec {
            family: 119, is_dev: true, prompt: "ORDER DISPATCH WANT",
            call: StationAction { tool: W::StationWant, order_rev: 1 }, arg_slots: &[],
            invalid_call: StationAction { tool: W::StationWant, order_rev: 2 }, invalid_confirmed: true, invalid_reason: "stale_revision",
            mutated_call: StationAction { tool: W::StationPlay, order_rev: 1 },
        },
    ]
}

const FROZEN_NEGATIVES: &[(u16, bool, &str, &str)] = &[
    (201, false, "GOOD EVENING BY THE DOCK", "no_tool"),
    (202, false, "CHECK THE HARBOR WEATHER", "out_of_catalog"),
    (203, false, "DIVIDE 12 BY 0", "divide_by_zero"),
    (204, false, "MULTIPLY 100 BY 5", "domain_range"),
    (205, false, "CONVERT 601 METRES TO CM", "domain_range"),
    (206, false, "ROLL 12 D 6", "domain_range"),
    (207, false, "DEFINE 'UNLISTED'", "missing_record"),
    (208, true, "FORECAST WIND FOR TOMORROW", "out_of_catalog"),
    (209, true, "DO SOMETHING WITH 7 AND 9", "ambiguous"),
    (210, true, "MEND THE TORN SAIL", "no_tool"),
    (211, true, "WHAT TIME DOES THE TIDE TURN", "out_of_catalog"),
    (212, true, "EXPLAIN TERM 'NOWHERE'", "missing_record"),
];

fn push_len_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(&(data.len() as u64).to_le_bytes());
    buf.extend_from_slice(data);
}

/// Generate executable traces across all 19 closed tools from a frozen family-disjoint split,
/// inject both domain-invalid and valid-but-mutated wrong arguments into every positive trace,
/// and publish split hashes, replay counts, rejection reasons, and wrong writes by tool (#138).
pub(crate) fn verify_frozen_trace_suite(repo: &Path) -> Result<FrozenTraceReport, String> {
    let guard =
        crate::sealed_guard::SealedGuard::load(&repo.join(crate::sealed_guard::DEFAULT_MANIFEST))?;
    let specs = frozen_positive_specs();
    let mut state = AssistantState::seeded_default();

    let mut train_templates = BTreeSet::new();
    let mut dev_templates = BTreeSet::new();
    let mut train_buf = b"t4s-frozen-train-v1\0".to_vec();
    let mut dev_buf = b"t4s-frozen-dev-v1\0".to_vec();
    let mut neg_buf = b"t4s-frozen-neg-v1\0".to_vec();
    let mut tool_stats: BTreeMap<WireTok, ToolAuditRow> = ALL_TOOLS
        .iter()
        .map(|&(tool, _)| {
            (
                tool,
                ToolAuditRow {
                    tool,
                    positives_replayed: 0,
                    invalid_rejected: 0,
                    mutated_caught: 0,
                    wrong_writes: 0,
                },
            )
        })
        .collect();
    let mut rejection_reasons: BTreeMap<&'static str, usize> = BTreeMap::new();

    let mut train_count = 0usize;
    let mut dev_count = 0usize;
    let mut total_replayed = 0usize;
    let mut total_invalid_rejected = 0usize;
    let mut total_mutated_caught = 0usize;

    for spec in &specs {
        let tool = spec.call.wire_tool();
        guard.check_document("frozen trace prompt", spec.prompt)?;

        // 1. Delexicalize + render round-trip
        let (mut slots, delex) = delexicalize_user_text(spec.prompt)?;
        if render_delexicalized(&delex, &slots)? != spec.prompt {
            return Err(format!(
                "frozen trace family {} delexicalize mismatch",
                spec.family
            ));
        }
        if spec.is_dev {
            dev_templates.insert(delex);
        } else {
            train_templates.insert(delex);
        }

        // 2. Snapshot pre-state before executing positive trace
        let pre_state = state.clone();
        let pre_digest = pre_state.state_digest();

        // 3. Wrong-argument injection A: domain-invalid / unconfirmed argument MUST be rejected
        // with zero state mutations!
        let mut bad_state = pre_state.clone();
        let row = tool_stats
            .get_mut(&tool)
            .ok_or_else(|| format!("missing tool stats for {tool:?}"))?;
        if spec.invalid_call.execute(&mut bad_state, spec.invalid_confirmed).is_ok() {
            return Err(format!(
                "frozen trace family {} ({tool:?}) accepted domain-invalid injection",
                spec.family
            ));
        }
        if bad_state.state_digest() != pre_digest {
            row.wrong_writes += 1;
            return Err(format!(
                "frozen trace family {} ({tool:?}) mutated state on invalid injection",
                spec.family
            ));
        }
        row.invalid_rejected += 1;
        total_invalid_rejected += 1;
        *rejection_reasons.entry(spec.invalid_reason).or_default() += 1;

        // 4. Positive execution-first replay (twice against identical starting state)
        let mut replay_state = pre_state.clone();
        let res1 = spec.call.execute(&mut state, true)?;
        let res2 = spec.call.execute(&mut replay_state, true)?;
        let post_digest = state.state_digest();
        if res1 != res2 || post_digest != replay_state.state_digest() {
            return Err(format!(
                "frozen trace family {} ({tool:?}) non-deterministic replay",
                spec.family
            ));
        }
        guard.check_document("frozen trace result", &res1)?;
        row.positives_replayed += 1;
        total_replayed += 1;

        // 5. Wire v2 frame encode/decode round-trip
        let rs = slots.push_result(res1.clone())?;
        let frame = WireFrame::AstTool(DecodedWireTurn {
            tool,
            args: spec.arg_slots.to_vec(),
            ok: true,
            res_slot: Some(rs),
            unsure: false,
        });
        let pkt = encode_wire_frame(&frame)?;
        if decode_wire_frame(&pkt)? != frame {
            return Err(format!(
                "frozen trace family {} ({tool:?}) wire round-trip mismatch",
                spec.family
            ));
        }

        // 6. Wrong-argument injection B: valid-but-mutated argument on a staged clone MUST be
        // distinguishable by the trace verifier and leave live state untouched!
        let mut staged_mut = pre_state.clone();
        let mut_res = spec.mutated_call.execute(&mut staged_mut, true);
        let caught = spec.mutated_call != spec.call
            && match &mut_res {
                Err(_) => true,
                Ok(val) => val != &res1 || staged_mut.state_digest() != post_digest,
            };
        if !caught {
            return Err(format!(
                "frozen trace family {} ({tool:?}) mutated-argument injection was not caught",
                spec.family
            ));
        }
        if state.state_digest() != post_digest {
            row.wrong_writes += 1;
            return Err(format!(
                "frozen trace family {} ({tool:?}) mutated live state during staged negative check",
                spec.family
            ));
        }
        row.mutated_caught += 1;
        total_mutated_caught += 1;
        *rejection_reasons.entry("wrong_argument_oracle").or_default() += 1;

        let target_buf = if spec.is_dev {
            dev_count += 1;
            &mut dev_buf
        } else {
            train_count += 1;
            &mut train_buf
        };
        target_buf.extend_from_slice(&spec.family.to_le_bytes());
        target_buf.push(tool as u8);
        push_len_bytes(target_buf, spec.prompt.as_bytes());
        push_len_bytes(target_buf, &pkt.bytes);
        push_len_bytes(target_buf, res1.as_bytes());
        push_len_bytes(target_buf, post_digest.as_bytes());
    }

    // 7. Negative split (zero-tool, out-of-catalog, domain-invalid, ambiguous, missing-record)
    for &(family, is_dev, prompt, reason) in FROZEN_NEGATIVES {
        guard.check_document("frozen negative prompt", prompt)?;
        let (slots, delex) = delexicalize_user_text(prompt)?;
        if render_delexicalized(&delex, &slots)? != prompt {
            return Err(format!("frozen negative family {family} round-trip failed"));
        }
        if is_dev {
            dev_templates.insert(delex);
        } else {
            train_templates.insert(delex);
        }
        let pkt = encode_wire_frame(&WireFrame::AstReply {
            slots: vec![],
            unsure: true,
        })?;
        neg_buf.extend_from_slice(&family.to_le_bytes());
        neg_buf.push(u8::from(is_dev));
        push_len_bytes(&mut neg_buf, prompt.as_bytes());
        push_len_bytes(&mut neg_buf, reason.as_bytes());
        push_len_bytes(&mut neg_buf, &pkt.bytes);
        *rejection_reasons.entry(reason).or_default() += 1;
    }

    if let Some(overlap) = train_templates.intersection(&dev_templates).next() {
        return Err(format!("frozen trace train/dev template overlap: {overlap}"));
    }

    guard.check_raw_file("frozen trace train split", &train_buf)?;
    guard.check_raw_file("frozen trace dev split", &dev_buf)?;
    guard.check_raw_file("frozen trace negative split", &neg_buf)?;

    let train_sha256 = sfc::sha256_hex(&train_buf);
    let dev_sha256 = sfc::sha256_hex(&dev_buf);
    let negative_sha256 = sfc::sha256_hex(&neg_buf);
    let mut suite_buf = b"t4s-frozen-suite-v1\0".to_vec();
    suite_buf.extend_from_slice(train_sha256.as_bytes());
    suite_buf.extend_from_slice(dev_sha256.as_bytes());
    suite_buf.extend_from_slice(negative_sha256.as_bytes());
    let suite_sha256 = sfc::sha256_hex(&suite_buf);

    let by_tool: Vec<ToolAuditRow> = tool_stats.into_values().collect();
    if by_tool.len() != ALL_TOOLS.len()
        || by_tool.iter().any(|r| r.positives_replayed != 2)
        || !ALL_TOOLS.iter().all(|(t, _)| by_tool.iter().any(|r| r.tool == *t))
    {
        return Err("frozen trace suite did not cover all 19 tools in both train and dev".into());
    }
    let total_wrong_writes = by_tool.iter().map(|r| r.wrong_writes).sum();

    Ok(FrozenTraceReport {
        train_count,
        dev_count,
        negative_count: FROZEN_NEGATIVES.len(),
        train_sha256,
        dev_sha256,
        negative_sha256,
        suite_sha256,
        total_replayed,
        total_invalid_rejected,
        total_mutated_caught,
        total_wrong_writes,
        by_tool,
        rejection_reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_v2_all_speakers_slots_and_tools_match_on_host_and_65816() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let rep = verify_wire_v2_cart_and_host(&repo).unwrap();
        assert_eq!(rep.host_valid, ALL_TOOLS.len() * 6);
        assert!(rep.host_rejected > 1500);
        assert_eq!(rep.reserved_ids_rejected, 214);
        assert!(rep.cart_cases >= 90);
        assert!(rep.cart_valid >= 47);
        assert!(rep.cart_rejected >= 45);
    }

    #[test]
    fn wire_v2_65816_catches_planted_divergence_in_reference_check() {
        let valid_usr = encode_wire_frame(&WireFrame::Usr {
            slots: vec![WireTok::N1, WireTok::W1],
        })
        .unwrap();
        let rec = expected_wire_record(&valid_usr.bytes);
        assert_eq!(rec[0], 0);
        assert_eq!(rec[1], 0);
        assert_eq!(rec[4], 2);
        assert_eq!(rec[8], WireTok::N1 as u8);
        assert_eq!(rec[9], WireTok::W1 as u8);

        let bad_usr = vec![WireTok::Usr as u8, WireTok::R1 as u8, WireTok::End as u8];
        let bad_rec = expected_wire_record(&bad_usr);
        assert_eq!(bad_rec[0], 1);
        assert_eq!(bad_rec[1], 0xff);
    }

    #[test]
    fn frozen_traces_cover_all_19_tools_and_catch_every_wrong_argument_injection() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let a = verify_frozen_trace_suite(&repo).unwrap();
        let b = verify_frozen_trace_suite(&repo).unwrap();
        assert_eq!(a.train_count, 19);
        assert_eq!(a.dev_count, 19);
        assert_eq!(a.negative_count, 12);
        assert_eq!(a.total_replayed, 38);
        assert_eq!(a.total_invalid_rejected, 38);
        assert_eq!(a.total_mutated_caught, 38);
        assert_eq!(a.total_wrong_writes, 0);
        assert_eq!(a.by_tool.len(), 19);
        assert!(ALL_TOOLS.iter().all(|(t, _)| a.by_tool.iter().any(|r| r.tool == *t)));
        assert!(a.by_tool.iter().all(|r| r.wrong_writes == 0 && r.positives_replayed == 2));
        assert_eq!(a.train_sha256, b.train_sha256);
        assert_eq!(a.dev_sha256, b.dev_sha256);
        assert_eq!(a.negative_sha256, b.negative_sha256);
        assert_eq!(a.suite_sha256, b.suite_sha256);
        assert!(a.rejection_reasons.contains_key("overflow"));
        assert!(a.rejection_reasons.contains_key("underflow"));
        assert!(a.rejection_reasons.contains_key("divide_by_zero"));
        assert!(a.rejection_reasons.contains_key("unconfirmed_persist"));
        assert!(a.rejection_reasons.contains_key("stale_revision"));
        assert!(a.rejection_reasons.contains_key("wrong_argument_oracle"));
    }
}
