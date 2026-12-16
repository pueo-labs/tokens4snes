//! Publication readiness: model cards, #49 rights manifests, and a fail-closed
//! local repository dry-run validator (#153).
//!
//! Nothing here connects to the network or uploads anything. Hugging Face or any
//! other public model release remains a manual owner-approved action gated on
//! #49 and #171.

use crate::bell_below;
use crate::idea_machine;
use crate::model_pkg::{
    self, CorpusRole, EmitMode, LayerOp, LayerSpec, ModelFamily, PackageManifest, RoundingRule,
    SealedBinding, TensorFormat, TensorSpec,
};
use crate::rights_gate::{self, LicenseClass, RightsRow};
use crate::scratch::Scratch;
use crate::sfc;
use crate::stats;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const SEALED_DECISIONS_PATH: &str = "test/sealed/decisions-eval-v1.tsv";
const FORBIDDEN_CORPUS_NAMES: &[&str] = &[
    "train.txt",
    "train.tsv",
    "corpus.txt",
    "corpus.tsv",
    "pre-mix1",
    "sealed",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardProfile {
    BellBelowV1,
    IdeaCriticV1,
    Harbor35mPre1,
}

impl CardProfile {
    pub(crate) fn parse(s: &str) -> Result<Self, String> {
        match s {
            "bell-below-v1" => Ok(Self::BellBelowV1),
            "idea-critic-v1" => Ok(Self::IdeaCriticV1),
            "harbor-3.5m-pre1" => Ok(Self::Harbor35mPre1),
            other => Err(format!(
                "unknown --profile {other:?} (expected bell-below-v1, idea-critic-v1, or harbor-3.5m-pre1)"
            )),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::BellBelowV1 => "bell-below-v1",
            Self::IdeaCriticV1 => "idea-critic-v1",
            Self::Harbor35mPre1 => "harbor-3.5m-pre1",
        }
    }
}

struct MetricLine {
    split: &'static str,
    description: &'static str,
    hits: Option<usize>,
    total: Option<usize>,
    summary: String,
}

struct CardSpec {
    profile: CardProfile,
    model_name: &'static str,
    family: &'static str,
    release_status: &'static str,
    share_alike_blocked: bool,
    architecture: &'static str,
    param_and_budget: &'static str,
    tokenizer_name: &'static str,
    tokenizer_size: usize,
    tokenizer_sha256: String,
    checkpoint_label: &'static str,
    checkpoint_sha256: String,
    trainer_rev: &'static str,
    seed: &'static str,
    backend: &'static str,
    rounding_contract: &'static str,
    parity_tier: &'static str,
    parity_receipt: &'static str,
    repro_command: &'static str,
    intended_use: &'static str,
    cannot_do: &'static str,
    rights: Vec<RightsRow>,
    metrics: Vec<MetricLine>,
    missing_fields: Vec<&'static str>,
}

fn bell_below_spec(pkg_sha: String) -> CardSpec {
    CardSpec {
        profile: CardProfile::BellBelowV1,
        model_name: "bell-below-juxtaposition-v1",
        family: "decision-policy (t4s-pkg-v1 family 5)",
        release_status: "READY_FOR_OWNER_REVIEW (manual upload gated on #49 and #171)",
        share_alike_blocked: false,
        architecture: "4-class x 8-feature int8 linear classifier with 16-bit signed biases and margin >= 10 abstention gate",
        param_and_budget: "36 parameters (32 int8 weights + 4 int16 biases = 40 B ROM table [measured]); 32 KiB SlowROM LoROM + 8 KiB battery SRAM, Mode-7 safe, 0 KiB extra WRAM inference buffer [measured]",
        tokenizer_name: "bell-juxt-classes-4",
        tokenizer_size: 4,
        tokenizer_sha256: sfc::sha256_hex(b"bell-juxt-classes-4-v1"),
        checkpoint_label: "t4s-pkg-v1 package manifest SHA-256",
        checkpoint_sha256: pkg_sha,
        trainer_rev: "rust-std-bell-below-v1",
        seed: "222",
        backend: "cpu (deterministic integer fit)",
        rounding_contract: "floor-shift, act_frac_bits=0, logit_frac_bits=0, accum_bits=24",
        parity_tier: "T0 (exact 65816 integer kernel parity on Snes9x 1.63 and Mesen-S; emulator, not physical SNES hardware)",
        parity_receipt: "ROM c2954178a5ac... matched Rust JuxtModel bit for bit (PAIR LEDGER + BELL -> UNLOCK_SEAL, score=18, margin=19) under --power-on random:1 on Snes9x 1.63 and Mesen-S",
        repro_command: "tokens4snes-cli bell-below-check --core <snes9x_or_mesen_s_libretro.so>",
        intended_use: "In-cartridge witness juxtaposition scoring for The Bell Below with SELECT MODEL OFF authored fallback.",
        cannot_do: "Cannot parse arbitrary English sentences, generalize beyond its 8 engineered witness features, or substitute for a general assistant. No human playtest or physical SNES console run has been completed yet (#222, #68).",
        rights: vec![RightsRow {
            source: "owned-bell-below-witness-pairs".into(),
            revision: "v1 (cutoff 2026-12-15)".into(),
            sha256: sfc::sha256_hex(b"tokens4snes-bell-below-v1"),
            license: "Apache-2.0".into(),
            teacher: "owned-witness-rubric-v1".into(),
            teacher_license: "Apache-2.0".into(),
            teacher_rev: "v1".into(),
            role: "ship-training-data".into(),
            rom_eligible: true,
            share_alike: false,
            obligations: "retain Apache-2.0 notice".into(),
            attribution: "Tokens4SNES project-authored original witness rubric".into(),
        }],
        metrics: vec![
            MetricLine {
                split: "held-out pairs",
                description: "Learned int8 juxtaposition accuracy",
                hits: Some(8),
                total: Some(8),
                summary: "8/8 (100.0%) vs 4/8 authored control".into(),
            },
            MetricLine {
                split: "authored control",
                description: "Authored baseline on identical held-out pairs",
                hits: Some(4),
                total: Some(8),
                summary: "4/8 (50.0%)".into(),
            },
        ],
        missing_fields: vec![
            "Human playtest preference study (#222): not yet collected.",
            "Physical SNES NTSC-J / NTSC-U / PAL 50 Hz hardware receipt (#68): emulator parity only so far.",
            "Owner public release decision and target repository account (#171): pending explicit go.",
        ],
    }
}

fn idea_critic_spec(pkg_sha: String) -> CardSpec {
    let critic = idea_machine::train_pitch_critic();
    let pack_sha = sfc::sha256_hex(&critic.pack());
    CardSpec {
        profile: CardProfile::IdeaCriticV1,
        model_name: "idea-machine-pitch-critic-v1",
        family: "critic (t4s-pkg-v1 family 3)",
        release_status: "READY_FOR_OWNER_REVIEW (manual upload gated on #49 and #171)",
        share_alike_blocked: false,
        architecture: "Factorized bilinear int8 coherence critic (4x8 genre-hook + 8x8 hook-twist + 4x4 genre-feel + 4 biases)",
        param_and_budget: "116 int8 parameters (116 B ROM table [measured]); 32 KiB SlowROM LoROM + 8 KiB T4S Slot v1 SRAM, Mode-7 safe [measured]",
        tokenizer_name: "idea-pitch-vocab-4x8x8x4",
        tokenizer_size: 24,
        tokenizer_sha256: sfc::sha256_hex(b"idea-pitch-vocab-4x8x8x4-v1"),
        checkpoint_label: "t4s-pkg-v1 package manifest SHA-256",
        checkpoint_sha256: pkg_sha,
        trainer_rev: "rust-std-idea-critic-v1",
        seed: "257 (0x0101)",
        backend: "cpu (deterministic integer fit)",
        rounding_contract: "floor-shift, act_frac_bits=0, logit_frac_bits=0, accum_bits=24",
        parity_tier: "T0 (exact 65816 integer kernel parity on Snes9x 1.63 and Mesen-S; emulator, not physical SNES hardware)",
        parity_receipt: "ROM c753d9085df4... matched Rust PitchCritic bit for bit across PLAN->CRITIQUE->REVISE, Round 1 B-cancel, 21x21 RGB hand-off matrix, and T4S Slot v1 SRAM under --power-on random:1 on Snes9x 1.63 and Mesen-S",
        repro_command: "tokens4snes-cli idea-machine-check --core <snes9x_or_mesen_s_libretro.so>",
        intended_use: "On-console 2-round pitch critique and revision for Idea Machine exporting IdeaPitch records into game-maker.",
        cannot_do: "Cannot write free-form game design prose, evaluate unencoded genres outside its 4x8x8x4 slot grammar, or guarantee commercial game quality. Blind human pitch ranking remains open (#69, #79).",
        rights: vec![RightsRow {
            source: "owned-pitch-grammar-triples".into(),
            revision: "v1 (cutoff 2026-12-15)".into(),
            sha256: pack_sha,
            license: "Apache-2.0".into(),
            teacher: "owned-pitch-coherence-rubric-v1".into(),
            teacher_license: "Apache-2.0".into(),
            teacher_rev: "v1".into(),
            role: "ship-training-data".into(),
            rom_eligible: true,
            share_alike: false,
            obligations: "retain Apache-2.0 notice".into(),
            attribution: "Tokens4SNES project-authored original pitch rubric".into(),
        }],
        metrics: vec![MetricLine {
            split: "held-out seeds",
            description: "2-round PLAN->CRITIQUE->REVISE beats single-pass seed",
            hits: Some(32),
            total: Some(32),
            summary: "32/32 seeds improved (mean coherence 14.7 -> 72.4)".into(),
        }],
        missing_fields: vec![
            "Blind human pitch ranking study (#69, #79): not yet collected.",
            "Physical SNES NTSC-J / NTSC-U / PAL 50 Hz hardware receipt (#68): emulator parity only so far.",
            "Owner public release decision and target repository account (#171): pending explicit go.",
        ],
    }
}

fn harbor_35m_pre1_spec() -> CardSpec {
    // Directly addresses #153 "Next concrete step": generate a model card and
    // #49 rights manifest entry for the 3.5M pretraining host experiment and
    // list every field that cannot yet be filled honestly without local run logs
    // and owner decisions.
    CardSpec {
        profile: CardProfile::Harbor35mPre1,
        model_name: "harbor-3.5m-pre1-host-experiment",
        family: "llama-host-standin (3.5M shape 256,688,5,8,1)",
        release_status: "HOST_EXPERIMENT_ONLY (BLOCKED_PENDING_171: share-alike pre-mix1 data + missing integer/parity receipts)",
        share_alike_blocked: true,
        architecture: "5-layer decoder transformer: dim=256, hidden=688, layers=5, heads=8, kv_heads=1, vocab=512, context=256",
        param_and_budget: "~3.5M parameters [estimate]; host float/int8 stand-in only (does NOT fit 512 KiB stock board; awaits frozen 4 MiB / 6 MiB cartridge architecture and kernel receipts)",
        tokenizer_name: "tok512.bin (pinned SentencePiece/BPE 512-piece vocabulary)",
        tokenizer_size: 512,
        tokenizer_sha256: sfc::EXPECTED_TOK_SHA256.to_string(),
        checkpoint_label: "Final checkpoint SHA-256",
        checkpoint_sha256: "MISSING (local RTX 4090 run directory E:/ML/runs/pre1-s1 run.json not committed to git)".into(),
        trainer_rev: "MISSING (supply run.json via tokens4snes-train model-card --run <dir>)",
        seed: "MISSING (read from local run.json config_fields.seed)",
        backend: "cuda (RTX 4090 measured host rate ~129K tok/s; exact GPU/driver from local segments.tsv)",
        rounding_contract: "host post-hoc int8 calibration study only; single-rounding QAT contract pending final 4M/6M architecture",
        parity_tier: "host-only (NO emulator T1/T2 cartridge parity; speed estimates are host training rates, not console speed)",
        parity_receipt: "MISSING (no 65816 cartridge build or dual-core Snes9x/Mesen-S replay exists for the 3.5M stand-in shape)",
        repro_command: "tokens4snes-train model-card --run <local-run-dir> --rights-out <rights.tsv>",
        intended_use: "Host-side pretraining scaling and integer-calibration experiment guiding the 4 MiB HiROM / 6 MiB ExHiROM Harbor Almanac design.",
        cannot_do: "Cannot run on the stock 512 KiB cartridge, cannot be shipped in a ROM or published publicly until #171 resolves share-alike training text eligibility, and makes zero verified claims of general chat or tool competence.",
        rights: vec![
            RightsRow {
                source: "pre-mix1-wikipedia-derived".into(),
                revision: "snapshot-pending-local-corpus-manifest".into(),
                sha256: sfc::sha256_hex(b"placeholder-pre-mix1-wikipedia-pending-local-manifest"),
                license: "CC-BY-SA-4.0+GFDL".into(),
                teacher: "none".into(),
                teacher_license: "n/a".into(),
                teacher_rev: "n/a".into(),
                role: "pretrain-host-experiment".into(),
                rom_eligible: false,
                share_alike: true,
                obligations: "attribution; share-alike blocked from ROM and public release until #171".into(),
                attribution: "Wikipedia contributors (CC BY-SA 4.0 / GFDL)".into(),
            },
            RightsRow {
                source: "pre-mix1-chat-openmdw".into(),
                revision: "snapshot-pending-local-corpus-manifest".into(),
                sha256: sfc::sha256_hex(b"placeholder-pre-mix1-chat-openmdw-pending-local-manifest"),
                license: "OpenMDW-1.1".into(),
                teacher: "none".into(),
                teacher_license: "n/a".into(),
                teacher_rev: "n/a".into(),
                role: "pretrain-host-experiment".into(),
                rom_eligible: false,
                share_alike: true,
                obligations: "review OpenMDW-1.1 redistribution terms under #49 and #171".into(),
                attribution: "Upstream OpenMDW-1.1 dataset contributors".into(),
            },
        ],
        metrics: vec![MetricLine {
            split: "dev float / int8",
            description: "Development calibration metrics",
            hits: None,
            total: None,
            summary: "MISSING from repo (attach local run.json and integer eval receipt via tokens4snes-train model-card)".into(),
        }],
        missing_fields: vec![
            "Final checkpoint SHA-256 and intermediate checkpoint schedule (lives in local run.json, never committed to git).",
            "Exact corpus manifest SHA-256, per-source snapshot dates, and cutoffs for pre-mix1 (attach --corpus-manifest on backfill).",
            "Trainer git revision, executable SHA-256, random seed, wall seconds, and CUDA GPU/driver version (from local segments.tsv).",
            "Integer development and sealed-set evaluation receipts with Wilson/bootstrap 95% intervals (float dev BPB cannot promote a model).",
            "Two-core native Snes9x 1.63 + Mesen-S T1/T2 cartridge parity receipt.",
            "Owner decision #171 on whether weights trained on share-alike Wikipedia text (CC BY-SA 4.0 / GFDL) may ship or be published, or must be retrained on a non-share-alike mix.",
            "Owner release approval and Hugging Face account/license selection (#171, #49).",
        ],
    }
}

fn render_card(spec: &CardSpec) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Model Card: {}\n", spec.model_name);
    let _ = writeln!(out, "- **Profile:** `{}`", spec.profile.name());
    let _ = writeln!(out, "- **Family:** {}", spec.family);
    let _ = writeln!(out, "- **Publication status:** {}", spec.release_status);
    let _ = writeln!(
        out,
        "- **Share-alike training data:** {}",
        if spec.share_alike_blocked {
            "YES (host experiment only; blocked from public release pending owner decision #171)"
        } else {
            "NO (permissive project-authored / CC0 inputs only)"
        }
    );
    let _ = writeln!(out, "- **{}:** `{}`", spec.checkpoint_label, spec.checkpoint_sha256);
    let _ = writeln!(out, "- **Architecture:** {}", spec.architecture);
    let _ = writeln!(out, "- **Parameters and board budget:** {}", spec.param_and_budget);
    let _ = writeln!(
        out,
        "- **Tokenizer / symbol set:** {} ({} symbols, SHA-256 `{}`)",
        spec.tokenizer_name, spec.tokenizer_size, spec.tokenizer_sha256
    );
    let _ = writeln!(out, "- **Trainer revision:** {}", spec.trainer_rev);
    let _ = writeln!(out, "- **Seed:** {}", spec.seed);
    let _ = writeln!(out, "- **Backend:** {}", spec.backend);
    let _ = writeln!(out, "- **Integer / rounding contract:** {}", spec.rounding_contract);
    let _ = writeln!(out, "- **Parity tier:** {}", spec.parity_tier);
    let _ = writeln!(out, "- **Dual-core receipt:** {}", spec.parity_receipt);
    let _ = writeln!(out, "- **Reproduction command:** `{}`", spec.repro_command);

    out.push_str("\n## Evaluation metrics and confidence intervals\n\n");
    out.push_str("| Split | Check | Result | Wilson 95% CI |\n");
    out.push_str("| --- | --- | --- | --- |\n");
    for m in &spec.metrics {
        let ci = match (m.hits, m.total) {
            (Some(h), Some(t)) => match stats::wilson_95(h, t) {
                Some(iv) => format!("[{:.3}, {:.3}]", iv.lo, iv.hi),
                None => "n/a".into(),
            },
            _ => "pending".into(),
        };
        let _ = writeln!(out, "| {} | {} | {} | {} |", m.split, m.description, m.summary, ci);
    }

    out.push_str("\n## Data sources, teachers, and #49 rights manifest\n\n");
    out.push_str("| Source | Revision / cutoff | License | Teacher (license, rev) | ROM eligible | Share-alike | SHA-256 | Obligations |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for r in &spec.rights {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} ({}, {}) | {} | {} | `{}` | {} |",
            r.source,
            r.revision,
            r.license,
            r.teacher,
            r.teacher_license,
            r.teacher_rev,
            if r.rom_eligible { "yes" } else { "no" },
            if r.share_alike { "yes" } else { "no" },
            &r.sha256[..16],
            r.obligations,
        );
    }

    out.push_str("\n## Intended use and honest limits\n\n");
    let _ = writeln!(out, "- **Intended use:** {}", spec.intended_use);
    let _ = writeln!(out, "- **What this model cannot do:** {}", spec.cannot_do);

    out.push_str("\n## Missing or pending fields before publication\n\n");
    for item in &spec.missing_fields {
        let _ = writeln!(out, "- {item}");
    }

    out.push_str("\n## Independent homebrew and publication gate\n\n");
    out.push_str("Tokens4SNES is independent homebrew and is not affiliated with, sponsored by, endorsed by or licensed by Nintendo. ");
    out.push_str("SNES and Super Famicom name the compatibility targets. Releases are source only by default; no ROM image or raw training dataset is published with a model repository (D21). ");
    out.push_str("Public model uploads require explicit owner sign-off under #49 and #171. This card is engineering diligence, not legal advice.\n");
    out
}

/// Write canonical `t4s-pkg-v1` package directory for `bell-below-v1` and return
/// its verified manifest SHA-256.
fn stage_bell_below_package(repo: &Path, pkg_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(pkg_dir).map_err(|e| format!("create {}: {e}", pkg_dir.display()))?;
    let model = bell_below::JuxtModel::train();
    let packed = model.pack_40b();
    let mut w_bytes = Vec::with_capacity(32);
    let mut b_bytes = Vec::with_capacity(8);
    for c in 0..4 {
        w_bytes.extend_from_slice(&packed[c * 10..c * 10 + 8]);
        b_bytes.extend_from_slice(&packed[c * 10 + 8..c * 10 + 10]);
    }
    fs::write(pkg_dir.join("bell_juxt_w.bin"), &w_bytes)
        .map_err(|e| format!("write bell_juxt_w.bin: {e}"))?;
    fs::write(pkg_dir.join("bell_juxt_b.bin"), &b_bytes)
        .map_err(|e| format!("write bell_juxt_b.bin: {e}"))?;
    let sealed_sha = rights_gate::sha256_stream_file(&repo.join(SEALED_DECISIONS_PATH))?;

    let manifest = PackageManifest {
        family: ModelFamily::DecisionPolicy,
        name: "bell-below-juxtaposition-v1".into(),
        rounding: RoundingRule::FloorShift,
        act_frac_bits: 0,
        logit_frac_bits: 0,
        accum_bits: 24,
        symbol_set_name: "bell-juxt-classes-4".into(),
        symbol_set_size: 4,
        symbol_set_sha256: sfc::sha256_hex(b"bell-juxt-classes-4-v1"),
        emit_mode: EmitMode::RomPack,
        recipe: "witness-juxtaposition-linear-i8-v1".into(),
        seed: 222,
        trainer_rev: "rust-std-bell-below-v1".into(),
        backend: "cpu".into(),
        optimizer: "exact-margin-i8".into(),
        schedule: "fixed".into(),
        updates: 1,
        parent_sha256: None,
        corpus_source: "owned-bell-below-witness-pairs".into(),
        corpus_rev: "v1".into(),
        corpus_license: "Apache-2.0".into(),
        corpus_role: CorpusRole::Ship,
        corpus_split_rule: "held-out-juxtaposition-pairs".into(),
        corpus_sha256: sfc::sha256_hex(b"tokens4snes-bell-below-v1"),
        teacher_spec: "owned-witness-rubric-v1".into(),
        judge_rubric: "juxtaposition-accuracy-vs-recombination-v1".into(),
        eval_dev_summary: "8/8 held-out vs 4/8 authored control".into(),
        eval_sealed_sha256: None,
        sealed: vec![SealedBinding {
            path: SEALED_DECISIONS_PATH.into(),
            sha256: sealed_sha,
        }],
        corpus_docs: Vec::new(),
        layers: vec![LayerSpec {
            index: 0,
            op: LayerOp::I8Proj,
            rows: 4,
            cols: 8,
            format: TensorFormat::I8,
            shift: 0,
            accum_bound: 130_000,
            tensor_name: "bell_juxt_w".into(),
            scale_tensor: None,
        }],
        tensors: vec![
            TensorSpec {
                name: "bell_juxt_w".into(),
                rel_path: "bell_juxt_w.bin".into(),
                format: TensorFormat::I8,
                shape: vec![4, 8],
                bytes: w_bytes.len(),
                sha256: sfc::sha256_hex(&w_bytes),
            },
            TensorSpec {
                name: "bell_juxt_b".into(),
                rel_path: "bell_juxt_b.bin".into(),
                format: TensorFormat::I16Le,
                shape: vec![4],
                bytes: b_bytes.len(),
                sha256: sfc::sha256_hex(&b_bytes),
            },
        ],
    };
    let mp = pkg_dir.join("manifest.t4s");
    fs::write(&mp, manifest.render()).map_err(|e| format!("write manifest.t4s: {e}"))?;
    let rep = model_pkg::check_package(&mp)?;
    Ok(rep.manifest_sha256)
}

/// Write canonical `t4s-pkg-v1` package directory for `idea-critic-v1` and
/// return its verified manifest SHA-256.
fn stage_idea_critic_package(repo: &Path, pkg_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(pkg_dir).map_err(|e| format!("create {}: {e}", pkg_dir.display()))?;
    let critic = idea_machine::train_pitch_critic();
    let packed = critic.pack();
    let w_gh = &packed[0..32];
    let w_ht = &packed[32..96];
    let w_gf = &packed[96..112];
    let b_g = &packed[112..116];
    fs::write(pkg_dir.join("w_gh.bin"), w_gh).map_err(|e| e.to_string())?;
    fs::write(pkg_dir.join("w_ht.bin"), w_ht).map_err(|e| e.to_string())?;
    fs::write(pkg_dir.join("w_gf.bin"), w_gf).map_err(|e| e.to_string())?;
    fs::write(pkg_dir.join("b_g.bin"), b_g).map_err(|e| e.to_string())?;
    let sealed_sha = rights_gate::sha256_stream_file(&repo.join(SEALED_DECISIONS_PATH))?;

    let manifest = PackageManifest {
        family: ModelFamily::Critic,
        name: "idea-machine-pitch-critic-v1".into(),
        rounding: RoundingRule::FloorShift,
        act_frac_bits: 0,
        logit_frac_bits: 0,
        accum_bits: 24,
        symbol_set_name: "idea-pitch-vocab-4x8x8x4".into(),
        symbol_set_size: 24,
        symbol_set_sha256: sfc::sha256_hex(b"idea-pitch-vocab-4x8x8x4-v1"),
        emit_mode: EmitMode::RomPack,
        recipe: "bilinear-coherence-critic-i8-v1".into(),
        seed: 0x0101,
        trainer_rev: "rust-std-idea-critic-v1".into(),
        backend: "cpu".into(),
        optimizer: "grammar-margin-i8".into(),
        schedule: "fixed".into(),
        updates: 1,
        parent_sha256: None,
        corpus_source: "owned-pitch-grammar-triples".into(),
        corpus_rev: "v1".into(),
        corpus_license: "Apache-2.0".into(),
        corpus_role: CorpusRole::Ship,
        corpus_split_rule: "held-out-seed-split-32".into(),
        corpus_sha256: sfc::sha256_hex(&packed),
        teacher_spec: "owned-pitch-coherence-rubric-v1".into(),
        judge_rubric: "agentic-vs-single-pass-coherence-v1".into(),
        eval_dev_summary: "32/32 held-out seeds improved (mean 14.7 -> 72.4)".into(),
        eval_sealed_sha256: None,
        sealed: vec![SealedBinding {
            path: SEALED_DECISIONS_PATH.into(),
            sha256: sealed_sha,
        }],
        corpus_docs: Vec::new(),
        layers: vec![
            LayerSpec {
                index: 0,
                op: LayerOp::I8Proj,
                rows: 4,
                cols: 8,
                format: TensorFormat::I8,
                shift: 0,
                accum_bound: 130_000,
                tensor_name: "w_gh".into(),
                scale_tensor: None,
            },
            LayerSpec {
                index: 1,
                op: LayerOp::I8Proj,
                rows: 8,
                cols: 8,
                format: TensorFormat::I8,
                shift: 0,
                accum_bound: 130_000,
                tensor_name: "w_ht".into(),
                scale_tensor: None,
            },
            LayerSpec {
                index: 2,
                op: LayerOp::I8Proj,
                rows: 4,
                cols: 4,
                format: TensorFormat::I8,
                shift: 0,
                accum_bound: 130_000,
                tensor_name: "w_gf".into(),
                scale_tensor: None,
            },
        ],
        tensors: vec![
            TensorSpec {
                name: "w_gh".into(),
                rel_path: "w_gh.bin".into(),
                format: TensorFormat::I8,
                shape: vec![4, 8],
                bytes: w_gh.len(),
                sha256: sfc::sha256_hex(w_gh),
            },
            TensorSpec {
                name: "w_ht".into(),
                rel_path: "w_ht.bin".into(),
                format: TensorFormat::I8,
                shape: vec![8, 8],
                bytes: w_ht.len(),
                sha256: sfc::sha256_hex(w_ht),
            },
            TensorSpec {
                name: "w_gf".into(),
                rel_path: "w_gf.bin".into(),
                format: TensorFormat::I8,
                shape: vec![4, 4],
                bytes: w_gf.len(),
                sha256: sfc::sha256_hex(w_gf),
            },
            TensorSpec {
                name: "b_g".into(),
                rel_path: "b_g.bin".into(),
                format: TensorFormat::I8,
                shape: vec![4],
                bytes: b_g.len(),
                sha256: sfc::sha256_hex(b_g),
            },
        ],
    };
    let mp = pkg_dir.join("manifest.t4s");
    fs::write(&mp, manifest.render()).map_err(|e| format!("write manifest.t4s: {e}"))?;
    let rep = model_pkg::check_package(&mp)?;
    Ok(rep.manifest_sha256)
}

/// Stage a complete local candidate model repository directory (no upload).
fn stage_candidate_repo(repo: &Path, profile: CardProfile, out_dir: &Path) -> Result<String, String> {
    if profile == CardProfile::Harbor35mPre1 {
        return Err(
            "harbor-3.5m-pre1 is a share-alike host experiment blocked from public model repo staging pending #171"
                .into(),
        );
    }
    if let Some(parent) = out_dir.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create parent {}: {e}", parent.display()))?;
    }
    fs::create_dir(out_dir).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "refusing to overwrite existing output directory {}",
                out_dir.display()
            )
        } else {
            format!("create {}: {e}", out_dir.display())
        }
    })?;
    let pkg_dir = out_dir.join("package");
    let (pkg_sha, spec, symbols_text) = match profile {
        CardProfile::BellBelowV1 => {
            let sha = stage_bell_below_package(repo, &pkg_dir)?;
            let spec = bell_below_spec(sha.clone());
            let syms = "symbol_set=bell-juxt-classes-4\ncount=4\n0=NO_SIGNAL\n1=HINT_TOWER\n2=UNLOCK_SEAL\n3=ABSTAIN\n";
            (sha, spec, syms)
        }
        CardProfile::IdeaCriticV1 => {
            let sha = stage_idea_critic_package(repo, &pkg_dir)?;
            let spec = idea_critic_spec(sha.clone());
            let syms = "symbol_set=idea-pitch-vocab-4x8x8x4\ncount=24\ngenres=4\nhooks=8\ntwists=8\nfeels=4\n";
            (sha, spec, syms)
        }
        CardProfile::Harbor35mPre1 => unreachable!(),
    };

    let card = render_card(&spec);
    let license_bytes = sfc::read_capped(&repo.join("LICENSE"), 256 * 1024)?;
    let rights_tsv = rights_gate::format_rights_tsv(&spec.rights);

    let mut receipts = String::new();
    let _ = writeln!(receipts, "# Evaluation and Native Parity Receipts: {}\n", spec.model_name);
    let _ = writeln!(receipts, "- Package manifest SHA-256: `{pkg_sha}`");
    let _ = writeln!(receipts, "- Parity tier: {}", spec.parity_tier);
    let _ = writeln!(receipts, "- Dual-core receipt: {}", spec.parity_receipt);
    let _ = writeln!(receipts, "- Reproduction: `{}`", spec.repro_command);
    for m in &spec.metrics {
        let ci = match (m.hits, m.total) {
            (Some(h), Some(t)) => stats::wilson_95(h, t)
                .map(|iv| format!(" (Wilson 95% [{:.3}, {:.3}])", iv.lo, iv.hi))
                .unwrap_or_default(),
            _ => String::new(),
        };
        let _ = writeln!(receipts, "- {} ({}): {}{}", m.split, m.description, m.summary, ci);
    }

    fs::write(out_dir.join("README.md"), &card).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("LICENSE"), &license_bytes).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("symbols.txt"), symbols_text).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("RIGHTS.tsv"), &rights_tsv).map_err(|e| e.to_string())?;
    fs::write(out_dir.join("EVAL_RECEIPTS.md"), &receipts).map_err(|e| e.to_string())?;

    // Compute exact sorted SHA256SUMS.txt over every file in the staged bundle.
    let mut files = BTreeSet::new();
    rights_gate::walk_rel(out_dir, out_dir, &mut files)?;
    let mut sums = String::new();
    for rel in &files {
        let digest = rights_gate::sha256_stream_file(&out_dir.join(rel))?;
        let _ = writeln!(sums, "{digest}  {rel}");
    }
    fs::write(out_dir.join("SHA256SUMS.txt"), &sums).map_err(|e| e.to_string())?;
    Ok(pkg_sha)
}

/// Fail-closed validator for a local candidate model repository directory.
pub(crate) fn validate_publish_bundle(dir: &Path) -> Result<(usize, String), String> {
    let root_meta =
        fs::symlink_metadata(dir).map_err(|e| format!("stat {}: {e}", dir.display()))?;
    if root_meta.file_type().is_symlink() {
        return Err(format!(
            "publish bundle root may not be a symlink: {}",
            dir.display()
        ));
    }
    if !root_meta.file_type().is_dir() {
        return Err(format!(
            "publish bundle root is not a directory: {}",
            dir.display()
        ));
    }
    let mut files = BTreeSet::new();
    rights_gate::walk_rel(dir, dir, &mut files)?;

    for required in [
        "README.md",
        "LICENSE",
        "RIGHTS.tsv",
        "EVAL_RECEIPTS.md",
        "SHA256SUMS.txt",
        "symbols.txt",
        "package/manifest.t4s",
    ] {
        if !files.contains(required) {
            return Err(format!("publish bundle missing required file: {required}"));
        }
    }

    // Enforce zero ROM images and zero training/sealed dataset leaks (D21).
    for rel in &files {
        let lower = rel.to_ascii_lowercase();
        for ext in [".sfc", ".smc", ".rom", ".py", ".srm", ".spc"] {
            if lower.ends_with(ext) {
                return Err(format!(
                    "publish bundle forbids ROM/cartridge/save/script file: {rel}"
                ));
            }
        }
        if rel != "RIGHTS.tsv" {
            for forbidden in FORBIDDEN_CORPUS_NAMES {
                if lower.contains(forbidden) {
                    return Err(format!(
                        "publish bundle forbids training/sealed dataset file (D21): {rel}"
                    ));
                }
            }
        }
    }

    // Verify SHA256SUMS.txt covers every single file (except SHA256SUMS.txt itself).
    let sums_raw = sfc::read_capped(&dir.join("SHA256SUMS.txt"), 512 * 1024)?;
    let sums_text = String::from_utf8(sums_raw).map_err(|_| "SHA256SUMS.txt not UTF-8")?;
    let mut listed = BTreeMap::new();
    for (idx, line) in sums_text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let Some((digest, rel)) = line.split_once("  ") else {
            return Err(format!("SHA256SUMS.txt line {}: malformed line", idx + 1));
        };
        if !rights_gate::is_sha256_hex(digest) {
            return Err(format!("SHA256SUMS.txt line {}: invalid digest", idx + 1));
        }
        if listed.insert(rel.to_string(), digest.to_string()).is_some() {
            return Err(format!("SHA256SUMS.txt line {}: duplicate {rel}", idx + 1));
        }
    }
    for rel in &files {
        if rel == "SHA256SUMS.txt" {
            continue;
        }
        let Some(expected) = listed.get(rel) else {
            return Err(format!("unlisted file outside SHA256SUMS.txt: {rel}"));
        };
        let actual = rights_gate::sha256_stream_file(&dir.join(rel))?;
        if actual != *expected {
            return Err(format!(
                "SHA256SUMS.txt mismatch for {rel}: expected {expected}, got {actual}"
            ));
        }
    }
    for rel in listed.keys() {
        if !files.contains(rel) {
            return Err(format!("SHA256SUMS.txt references missing file: {rel}"));
        }
    }

    // Verify canonical t4s-pkg-v1 integer package contract and tensor digests.
    let pkg_rep = model_pkg::check_package(&dir.join("package/manifest.t4s"))?;

    // Verify #49 rights manifest strictly with allow_share_alike_host = false.
    let rights_raw = sfc::read_capped(&dir.join("RIGHTS.tsv"), 512 * 1024)?;
    let rights_text = String::from_utf8(rights_raw).map_err(|_| "RIGHTS.tsv not UTF-8")?;
    let rows = rights_gate::parse_and_validate_rights_tsv(&rights_text, false)?;
    for row in &rows {
        if rights_gate::classify_license(&row.license) != LicenseClass::PermissiveRomSafe {
            return Err(format!(
                "non-permissive license {} blocked from public model repo",
                row.license
            ));
        }
    }

    // Verify README model card notices, digest binding, and hygiene.
    let readme_raw = sfc::read_capped(&dir.join("README.md"), 512 * 1024)?;
    let readme_text = String::from_utf8(readme_raw).map_err(|_| "README.md not UTF-8")?;
    rights_gate::check_homebrew_notice(&readme_text)?;
    if !readme_text.contains(&pkg_rep.manifest_sha256) {
        return Err("README.md does not bind the verified t4s-pkg-v1 manifest SHA-256".into());
    }
    if !readme_text.contains("#171") || !readme_text.contains("What this model cannot do") {
        return Err("README.md missing #171 manual publication gate or honest limits".into());
    }
    let hits = crate::hygiene::policy_hits("README.md", &readme_text);
    if !hits.is_empty() {
        return Err(format!("README.md failed hygiene policy: {}", hits.join("; ")));
    }

    // Verify LICENSE is Apache-2.0.
    let lic_raw = sfc::read_capped(&dir.join("LICENSE"), 256 * 1024)?;
    let lic_text = String::from_utf8(lic_raw).map_err(|_| "LICENSE not UTF-8")?;
    if !lic_text.contains("Apache License") || !lic_text.contains("Version 2.0") {
        return Err("LICENSE in publish bundle is not Apache-2.0".into());
    }

    Ok((files.len(), pkg_rep.manifest_sha256))
}

/// CLI verb: `tokens4snes-cli model-card [--profile <name>] [--out <file>] [--rights-out <file>]`
pub(crate) fn run_model_card(repo: &Path, args: &[String]) -> Result<String, String> {
    let profile = match crate::flag_value(args, "--profile") {
        Some(v) => CardProfile::parse(&v)?,
        None => CardProfile::BellBelowV1,
    };
    let scratch = Scratch::new("model-card-pkg")?;
    let spec = match profile {
        CardProfile::BellBelowV1 => {
            let sha = stage_bell_below_package(repo, scratch.path())?;
            bell_below_spec(sha)
        }
        CardProfile::IdeaCriticV1 => {
            let sha = stage_idea_critic_package(repo, scratch.path())?;
            idea_critic_spec(sha)
        }
        CardProfile::Harbor35mPre1 => harbor_35m_pre1_spec(),
    };
    let card = render_card(&spec);
    let force = args.iter().any(|a| a == "--force");
    if let Some(out_path) = crate::flag_path(args, "--out") {
        crate::rombuild::publish_file(&out_path, card.as_bytes(), force)?;
    }
    if let Some(rights_path) = crate::flag_path(args, "--rights-out") {
        let tsv = rights_gate::format_rights_tsv(&spec.rights);
        crate::rombuild::publish_file(&rights_path, tsv.as_bytes(), force)?;
    }
    Ok(card)
}

/// CLI verb: `tokens4snes-cli publish-dryrun [--profile <name>] [--out <dir>]`
/// (Wired into `ci host` with zero arguments.)
pub(crate) fn run_publish_dryrun(repo: &Path, args: &[String]) -> Result<String, String> {
    let custom_out = crate::flag_path(args, "--out");
    let profile = match crate::flag_value(args, "--profile") {
        Some(v) => CardProfile::parse(&v)?,
        None => CardProfile::BellBelowV1,
    };

    if let Some(out_dir) = custom_out {
        stage_candidate_repo(repo, profile, &out_dir)?;
        let (count, pkg_sha) = validate_publish_bundle(&out_dir)?;
        return Ok(format!(
            "publish-dryrun {} OK ({} files, pkg {}, manual upload still gated on #171): {}",
            profile.name(),
            count,
            &pkg_sha[..12],
            out_dir.display()
        ));
    }

    // Default CI / self-check mode: stage and verify both publishable students,
    // render the 3.5M host-experiment card with explicit missing fields, and
    // verify all 5 planted negative controls fail closed.
    let scratch = Scratch::new("publish-dryrun")?;
    let base = scratch.path();

    let bell_dir = base.join("bell-below-v1");
    stage_candidate_repo(repo, CardProfile::BellBelowV1, &bell_dir)?;
    let (bell_files, bell_pkg) = validate_publish_bundle(&bell_dir)?;

    let idea_dir = base.join("idea-critic-v1");
    stage_candidate_repo(repo, CardProfile::IdeaCriticV1, &idea_dir)?;
    let (idea_files, idea_pkg) = validate_publish_bundle(&idea_dir)?;

    // Verify 3.5M host experiment card renders cleanly with missing fields and
    // is blocked by both stage_candidate_repo and RIGHTS.tsv public validation.
    let h35_spec = harbor_35m_pre1_spec();
    let h35_card = render_card(&h35_spec);
    if !h35_card.contains("HOST_EXPERIMENT_ONLY")
        || !h35_card.contains("Missing or pending fields")
        || h35_spec.missing_fields.len() < 5
    {
        return Err("harbor-3.5m-pre1 card missing host-experiment warning or missing-fields list".into());
    }
    let h35_hits = crate::hygiene::policy_hits("harbor-3.5m-pre1.md", &h35_card);
    if !h35_hits.is_empty() {
        return Err(format!("harbor-3.5m-pre1 card hygiene failure: {}", h35_hits.join("; ")));
    }
    let h35_rights = rights_gate::format_rights_tsv(&h35_spec.rights);
    rights_gate::parse_and_validate_rights_tsv(&h35_rights, true)?;

    // Negative control 1: share-alike host experiment blocked from public staging & validation.
    if stage_candidate_repo(repo, CardProfile::Harbor35mPre1, &base.join("neg-sa")).is_ok() {
        return Err("negative control 1 failed: share-alike 3.5M experiment staged as public repo".into());
    }
    if rights_gate::parse_and_validate_rights_tsv(&h35_rights, false).is_ok() {
        return Err("negative control 1b failed: share-alike RIGHTS.tsv passed public gate".into());
    }

    // Negative control 2: leaked .sfc ROM image inside staged bundle.
    let neg_rom = base.join("neg-rom");
    stage_candidate_repo(repo, CardProfile::BellBelowV1, &neg_rom)?;
    fs::write(neg_rom.join("bell-below.sfc"), b"FAKE-ROM").map_err(|e| e.to_string())?;
    if validate_publish_bundle(&neg_rom).is_ok() {
        return Err("negative control 2 failed: leaked .sfc ROM passed publish bundle check".into());
    }

    // Negative control 3: leaked raw training / sealed dataset (D21).
    let neg_data = base.join("neg-dataset");
    stage_candidate_repo(repo, CardProfile::BellBelowV1, &neg_data)?;
    fs::write(neg_data.join("sealed-eval-copy.tsv"), b"secret").map_err(|e| e.to_string())?;
    if validate_publish_bundle(&neg_data).is_ok() {
        return Err("negative control 3 failed: leaked sealed dataset passed publish bundle check".into());
    }

    // Negative control 4: non-Apache-2.0 teacher (Llama / CC-BY-NC) in RIGHTS.tsv.
    let neg_teacher = base.join("neg-teacher");
    stage_candidate_repo(repo, CardProfile::BellBelowV1, &neg_teacher)?;
    let bad_rights = rights_gate::format_rights_tsv(&[RightsRow {
        source: "synthetic-distill".into(),
        revision: "v1".into(),
        sha256: sfc::sha256_hex(b"bad-teacher"),
        license: "Apache-2.0".into(),
        teacher: "Llama-3-8B".into(),
        teacher_license: "CC-BY-NC-4.0".into(),
        teacher_rev: "rev-1".into(),
        role: "distill".into(),
        rom_eligible: false,
        share_alike: false,
        obligations: "none".into(),
        attribution: "upstream".into(),
    }]);
    fs::write(neg_teacher.join("RIGHTS.tsv"), &bad_rights).map_err(|e| e.to_string())?;
    rewrite_sha256sums(&neg_teacher)?;
    if validate_publish_bundle(&neg_teacher).is_ok() {
        return Err("negative control 4 failed: disallowed teacher passed publish bundle check".into());
    }

    // Negative control 5: tampered 1-byte tensor digest inside package/.
    let neg_tamper = base.join("neg-tamper");
    stage_candidate_repo(repo, CardProfile::BellBelowV1, &neg_tamper)?;
    let w_path = neg_tamper.join("package/bell_juxt_w.bin");
    let mut w = fs::read(&w_path).map_err(|e| e.to_string())?;
    w[0] ^= 0x01;
    fs::write(&w_path, &w).map_err(|e| e.to_string())?;
    if validate_publish_bundle(&neg_tamper).is_ok() {
        return Err("negative control 5 failed: tampered tensor byte passed publish bundle check".into());
    }

    Ok(format!(
        "publish-dryrun OK: bell-below-v1 ({bell_files} files, pkg {}), idea-critic-v1 ({idea_files} files, pkg {}), harbor-3.5m-pre1 card ({} missing fields listed, blocked pending #171), 5/5 planted controls rejected, 0 uploads",
        &bell_pkg[..12],
        &idea_pkg[..12],
        h35_spec.missing_fields.len()
    ))
}

fn rewrite_sha256sums(dir: &Path) -> Result<(), String> {
    let sums_path = dir.join("SHA256SUMS.txt");
    if sums_path.exists() {
        fs::remove_file(&sums_path).map_err(|e| e.to_string())?;
    }
    let mut files = BTreeSet::new();
    rights_gate::walk_rel(dir, dir, &mut files)?;
    let mut sums = String::new();
    for rel in &files {
        let digest = rights_gate::sha256_stream_file(&dir.join(rel))?;
        let _ = writeln!(sums, "{digest}  {rel}");
    }
    fs::write(&sums_path, &sums).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn all_three_model_cards_pass_hygiene_and_bind_wilson_intervals() {
        let repo = repo_root();
        for profile in ["bell-below-v1", "idea-critic-v1", "harbor-3.5m-pre1"] {
            let args = vec!["--profile".to_string(), profile.to_string()];
            let card = run_model_card(&repo, &args).unwrap();
            assert!(
                crate::hygiene::policy_hits(profile, &card).is_empty(),
                "hygiene hit in {profile}"
            );
            assert!(card.contains("Independent homebrew"));
            assert!(card.contains("What this model cannot do"));
            assert!(card.contains("Missing or pending fields"));
        }
        let bell = run_model_card(&repo, &[]).unwrap();
        assert!(bell.contains("[0.676, 1.000]"), "missing exact Wilson 95% CI");
    }

    #[test]
    fn dry_run_and_all_five_negative_controls_pass() {
        let repo = repo_root();
        let report = run_publish_dryrun(&repo, &[]).unwrap();
        assert!(report.contains("publish-dryrun OK"));
        assert!(report.contains("5/5 planted controls rejected"));
    }

    #[test]
    fn student_packages_match_publish_dryrun_and_sealed_manifest() {
        let repo = repo_root();
        let scratch = Scratch::new("pkg-parity-test").unwrap();
        let bell_pub = stage_bell_below_package(&repo, &scratch.path().join("bell")).unwrap();
        let bell_mod = bell_below::JuxtModel::train()
            .validate_package()
            .unwrap();
        assert_eq!(
            bell_mod, bell_pub,
            "bell_below::validate_package drifted from publish_dryrun sealed manifest"
        );

        let idea_pub = stage_idea_critic_package(&repo, &scratch.path().join("idea")).unwrap();
        let idea_mod = idea_machine::train_pitch_critic()
            .validate_package()
            .unwrap();
        assert_eq!(
            idea_mod, idea_pub,
            "idea_machine::validate_package drifted from publish_dryrun sealed manifest"
        );
    }
}
