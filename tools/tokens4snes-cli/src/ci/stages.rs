//! CI stage definitions shared by GitHub Actions workflows and `ci local`.
use super::runner::{CheckTask, parse_jobs, run_cli, run_tasks};
use super::{SNES9X, check_comet_guide, compare};
use crate::read_capped;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

pub(super) const POWER_MODES: [&str; 3] = ["zero", "random:1", "random:2"];
pub(super) const SNES9X_EXTRA_SCREENS: [&str; 2] = ["kana-timing.png", "voice-workshop.png"];
pub(super) const SNES9X_EXTRA_AUDIO: [&str; 1] = ["workshop-moo-pap.wav"];
pub(super) const MESEN_EXTRA_SCREENS: [&str; 3] =
    ["fragment-card.png", "voice-portrait.png", "notice-pin.png"];
const PLAYTEST_SHA_LINES: usize = 25;

pub(super) fn run_host(repo: &Path, args: &[String]) -> Result<String, String> {
    let exe = current_exe()?;
    let with_cargo = args.iter().any(|a| a == "--with-cargo");
    let manifest = repo.join("tools/tokens4snes-cli/Cargo.toml");
    let mut lines = Vec::new();
    let stage_start = Instant::now();

    if with_cargo {
        for (label, cargo_args) in [
            (
                "cargo-test",
                vec![
                    "test".to_string(),
                    "--locked".into(),
                    "--manifest-path".into(),
                    manifest.display().to_string(),
                ],
            ),
            (
                "cargo-clippy",
                vec![
                    "clippy".into(),
                    "--locked".into(),
                    "--manifest-path".into(),
                    manifest.display().to_string(),
                    "--all-targets".into(),
                    "--".into(),
                    "-D".into(),
                    "warnings".into(),
                ],
            ),
        ] {
            let start = Instant::now();
            run_program("cargo", repo, &cargo_args)?;
            lines.push(format!("  [{:6.2}s] {label}", start.elapsed().as_secs_f64()));
        }
    }

    let start = Instant::now();
    run_cli(&exe, repo, None, &["all".into()])?;
    lines.push(format!("  [{:6.2}s] all", start.elapsed().as_secs_f64()));

    let blank = repo.join("build/blank.sfc");
    let start = Instant::now();
    run_cli(
        &exe,
        repo,
        None,
        &["rom-check".into(), blank.display().to_string()],
    )?;
    let digest = super::fetch::sha256_file(&blank)?;
    lines.push(format!(
        "  [{:6.2}s] rom-check build/blank.sfc (sha256={digest})",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    let receipts = super::receipts::run(repo, &[])?;
    lines.push(format!(
        "  [{:6.2}s] {receipts}",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["spc-budget".into()])?;
    lines.push(format!(
        "  [{:6.2}s] spc-budget (64 KiB APURAM pack report)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["decisions-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] decisions-check (abstract MDP exploit, Station BoT router, counterfactual audit)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["turn-machine-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] turn-machine-check (Wire v2, closed tool catalog, traces, X4 hybrid, #27 selector)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["cards".into()])?;
    lines.push(format!(
        "  [{:6.2}s] cards (128 CC0 fact cards, E4 BM25 expansion, X7 abstention & 0 stamped falsehoods)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["typing-sim".into()])?;
    lines.push(format!(
        "  [{:6.2}s] typing-sim (4-design Quill benchmark, >=30% savings, returning-owner + forget-me)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["overlap-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] overlap-check (#147 X8 4-trace pacing parity, Peek, IdleQueue, ref-generated 27B memo, CRC16 collision guard, 65816 bench)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["context-policy-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] context-policy-check (256-pos ledger, RKV1 5-guard, 3-path parity, #24 dual-mode eval ledger)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["recipes-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] recipes-check (promotion gate fixtures and card guard pairs; no trained result)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["recurrent-runtime-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] recurrent-runtime-check (#145 ROM anchors, 4-slot WRAM ring, two-copy SRAM journal, X5/X6, 10-rule replay, 65816 bench)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["preflight-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] preflight-check (LoROM SRAM alias, far-bank bounds, D3 HDMA $211B, bank straddle, header overlap)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["rights-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] rights-check (#49 digests, sealed-manifest, homebrew notice, 6 planted controls)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["publish-dryrun".into()])?;
    lines.push(format!(
        "  [{:6.2}s] publish-dryrun (#153 model cards, t4s-pkg-v1 repo dry run, 5 planted controls, 0 uploads)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["console-receipt-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] console-receipt-check (#283 T4SR v1 battery SRAM receipt, K0..K4 65816 round-trip, 8 planted controls)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["animated-mystery-check".into()])?;
    lines.push(format!(
        "  [{:6.2}s] animated-mystery-check (#286 rain/rope/transition 240-field 65816 loop, static==anim JuxtModel parity, #147 cancel, 6 controls)",
        start.elapsed().as_secs_f64()
    ));

    let start = Instant::now();
    run_cli(&exe, repo, None, &["rom-digests".into(), "--check-docs".into()])?;
    lines.push(format!(
        "  [{:6.2}s] rom-digests --check-docs (#267 ROM digests quoted beside check verbs in docs/verification.md)",
        start.elapsed().as_secs_f64()
    ));

    let header = format!(
        "ci host: {} checks passed in {:.2}s",
        lines.len(),
        stage_start.elapsed().as_secs_f64()
    );
    let mut out = vec![header];
    out.extend(lines);
    Ok(out.join("\n"))
}

pub(super) fn run_snes9x(
    repo: &Path,
    args: &[String],
    policy_override: Option<&str>,
) -> Result<String, String> {
    let core = crate::flag_path(args, "--core").ok_or("ci snes9x requires --core <path>")?;
    let jobs = parse_jobs(args)?;
    let exe = current_exe()?;
    let policy = match policy_override {
        Some(value) => value.to_string(),
        None => resolve_playable_policy(repo, args)?,
    };
    let verification = String::from_utf8(read_capped(
        &repo.join("docs/verification.md"),
        1024 * 1024,
    )?)
    .map_err(|e| e.to_string())?;
    let comet_guide = String::from_utf8(read_capped(
        &repo.join("docs/comet-dispatch.md"),
        1024 * 1024,
    )?)
    .map_err(|e| e.to_string())?;
    check_comet_guide(&verification, &comet_guide)?;

    let tasks = build_snes9x_tasks(&exe, repo, &core, &policy);
    run_tasks("snes9x", tasks, jobs)
}

pub(super) fn run_mesen_s(
    repo: &Path,
    args: &[String],
    policy_override: Option<&str>,
) -> Result<String, String> {
    let core = crate::flag_path(args, "--core").ok_or("ci mesen-s requires --core <path>")?;
    let jobs = parse_jobs(args)?;
    let exe = current_exe()?;
    let policy = match policy_override {
        Some(value) => value.to_string(),
        None => resolve_playable_policy(repo, args)?,
    };
    let tasks = build_mesen_tasks(&exe, repo, &core, &policy);
    run_tasks("mesen-s", tasks, jobs)
}

pub(super) fn run_local(repo: &Path, args: &[String]) -> Result<String, String> {
    let host_only = args.iter().any(|a| a == "--host-only");
    let skip_cargo = args.iter().any(|a| a == "--skip-cargo");
    let snes9x = crate::flag_path(args, "--snes9x");
    let mesen_s = crate::flag_path(args, "--mesen-s");
    if !host_only && snes9x.is_none() && mesen_s.is_none() {
        return Err(
            "ci local requires --snes9x <path> and/or --mesen-s <path> (or --host-only)".into(),
        );
    }
    let jobs = parse_jobs(args)?;
    let start = Instant::now();
    let mut reports = Vec::new();

    let mut host_args = vec!["ci".into(), "host".into()];
    if !skip_cargo {
        host_args.push("--with-cargo".into());
    }
    reports.push(run_host(repo, &host_args)?);

    let policy = if !host_only && (snes9x.is_some() || mesen_s.is_some()) {
        Some(resolve_playable_policy(repo, args)?)
    } else {
        None
    };

    if let Some(core) = snes9x {
        let stage_args = vec![
            "ci".into(),
            "snes9x".into(),
            "--core".into(),
            core.display().to_string(),
            "--jobs".into(),
            jobs.to_string(),
        ];
        reports.push(run_snes9x(repo, &stage_args, policy.as_deref())?);
    }

    if let Some(core) = mesen_s {
        let stage_args = vec![
            "ci".into(),
            "mesen-s".into(),
            "--core".into(),
            core.display().to_string(),
            "--jobs".into(),
            jobs.to_string(),
        ];
        reports.push(run_mesen_s(repo, &stage_args, policy.as_deref())?);
    }

    reports.push(format!(
        "ci local complete in {:.2}s",
        start.elapsed().as_secs_f64()
    ));
    Ok(reports.join("\n\n"))
}

fn build_snes9x_tasks(exe: &Path, repo: &Path, core: &Path, policy: &str) -> Vec<CheckTask> {
    let mut tasks = Vec::new();
    let core_s = core.display().to_string();

    tasks.push(cli_task(
        "snes9x-check",
        95,
        exe,
        repo,
        vec!["snes9x-check".into(), "--core".into(), core_s.clone()],
    ));
    tasks.push(cli_task(
        "pilot-authored",
        35,
        exe,
        repo,
        vec!["pilot-panel".into(), "--arm".into(), "authored".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(edited_village_task(
        "maker-edited-village",
        70,
        exe,
        repo,
        core,
        false,
    ));

    tasks.push(playtest_and_club_task(
        "playtest-kit-and-intermission",
        90,
        exe,
        repo,
        core,
        true,
    ));

    for prompt in ["a little sailboat", "a bell at dawn", "a bell at dusk"] {
        tasks.push(cli_task(
            &format!("picture:{prompt}"),
            50,
            exe,
            repo,
            vec![
                "console-bench".into(),
                "--suite".into(),
                "picture".into(),
                "--prompt".into(),
                prompt.into(),
                "--core".into(),
                core_s.clone(),
            ],
        ));
    }

    for power in POWER_MODES {
        for &(scene, _, _) in SNES9X {
            let weight = match scene {
                "measure-yard" => 92,
                "afterimage-sessions" => 78,
                "night-bus" | "measure-cadence" | "last-waltz" => 68,
                "intermission-matinee" | "pulse-jam" | "turtle-dive" => 62,
                _ => 45,
            };
            tasks.push(cli_task(
                &format!("power/{power}/gallery/{scene}"),
                weight,
                exe,
                repo,
                vec![
                    "--power-on".into(),
                    power.into(),
                    "ci".into(),
                    "gallery-snes9x".into(),
                    "--scene".into(),
                    scene.into(),
                    "--core".into(),
                    core_s.clone(),
                ],
            ));
        }

        let power_simple: &[(&str, u32, &[&str])] = &[
            (
                "watch-turtle-900",
                40,
                &["watch-check", "--target", "turtle", "--fields", "900"],
            ),
            (
                "watch-good-measure-16000",
                85,
                &[
                    "watch-check",
                    "--target",
                    "good-measure",
                    "--fields",
                    "16000",
                ],
            ),
            ("composer-check", 50, &["composer-check"]),
            (
                "intermission-fixture",
                70,
                &["console-bench", "--suite", "intermission", "--fixture-model"],
            ),
            (
                "intermission-fixture-long",
                85,
                &[
                    "console-bench",
                    "--suite",
                    "intermission",
                    "--fixture-model",
                    "--long-set",
                ],
            ),
            (
                "turtle-fixture",
                65,
                &["console-bench", "--suite", "turtle", "--fixture-model"],
            ),
            ("notice-fixture", 60, &["notice-check", "--fixture-model"]),
            (
                "layout-sliced-fixture",
                60,
                &["layout", "--sliced", "--fixture-model"],
            ),
            (
                "mac-bus-split-fixture",
                55,
                &["mac-check", "--bus-split", "--fixture-model"],
            ),
            ("lifecycle", 45, &["lifecycle"]),
            (
                "mac-row-costs-fixture",
                55,
                &["mac-check", "--row-costs", "--fixture-model"],
            ),
            ("audit-native-names", 40, &["audit", "--native-names"]),
            (
                "comet-fixture",
                65,
                &["console-bench", "--suite", "comet", "--fixture-model"],
            ),
            ("museum-fixture", 65, &["museum-check", "--fixture-model"]),
        ];

        for &(label, weight, base) in power_simple {
            let mut argv = vec!["--power-on".into(), power.into()];
            argv.extend(base.iter().map(|s| s.to_string()));
            argv.extend(["--core".into(), core_s.clone()]);
            tasks.push(cli_task(&format!("power/{power}/{label}"), weight, exe, repo, argv));
        }

        // voice-duration --listen --fixture + compare docs/screens/kana-timing.png
        {
            let exe = exe.to_path_buf();
            let repo = repo.to_path_buf();
            let core_s = core_s.clone();
            let power_s = power.to_string();
            tasks.push(CheckTask {
                name: format!("power/{power}/voice-duration-kana"),
                weight: 55,
                run: Box::new(move |scratch| {
                    let shot = scratch.join("kana-timing.png");
                    let out = run_cli(
                        &exe,
                        &repo,
                        None,
                        &[
                            "--power-on".into(),
                            power_s.clone(),
                            "voice-duration".into(),
                            "--listen".into(),
                            "--fixture".into(),
                            "--core".into(),
                            core_s.clone(),
                            "--screenshot".into(),
                            shot.display().to_string(),
                        ],
                    )?;
                    compare_against_repo(
                        &repo,
                        &format!("docs/screens/{}", SNES9X_EXTRA_SCREENS[0]),
                        &shot,
                    )?;
                    Ok(out)
                }),
            });
        }

        // stage-policies + rom-check show-A/B/C.sfc
        {
            let exe = exe.to_path_buf();
            let repo = repo.to_path_buf();
            let core_s = core_s.clone();
            let power_s = power.to_string();
            tasks.push(CheckTask {
                name: format!("power/{power}/stage-policies"),
                weight: 60,
                run: Box::new(move |scratch| {
                    let playset = scratch.join("rehearsal");
                    let out = run_cli(
                        &exe,
                        &repo,
                        None,
                        &[
                            "--power-on".into(),
                            power_s.clone(),
                            "console-bench".into(),
                            "--suite".into(),
                            "stage-policies".into(),
                            "--core".into(),
                            core_s.clone(),
                            "--playset".into(),
                            playset.display().to_string(),
                        ],
                    )?;
                    for show in ["show-A.sfc", "show-B.sfc", "show-C.sfc"] {
                        let rom = playset.join(show);
                        run_cli(
                            &exe,
                            &repo,
                            None,
                            &[
                                "--power-on".into(),
                                power_s.clone(),
                                "rom-check".into(),
                                rom.display().to_string(),
                                "--vanishing-act".into(),
                            ],
                        )?;
                    }
                    Ok(out)
                }),
            });
        }

        tasks.push(cli_task(
            &format!("power/{power}/stage-trial"),
            55,
            exe,
            repo,
            vec![
                "--power-on".into(),
                power.into(),
                "stage-trial".into(),
                "--core".into(),
                core_s.clone(),
                "--policy".into(),
                policy.into(),
            ],
        ));
    }

    tasks.push(cli_task(
        "voice-envelope",
        45,
        exe,
        repo,
        vec![
            "console-bench".into(),
            "--suite".into(),
            "voice".into(),
            "--core".into(),
            core_s.clone(),
        ],
    ));

    // voice-pronounce + workshop-moo-pap.wav + voice-workshop.png
    {
        let exe = exe.to_path_buf();
        let repo = repo.to_path_buf();
        let core_s = core_s.clone();
        tasks.push(CheckTask {
            name: "voice-pronounce-audition".into(),
            weight: 60,
            run: Box::new(move |scratch| {
                let shot = scratch.join("voice-workshop.png");
                let auditions = scratch.join("voice-listening");
                let out = run_cli(
                    &exe,
                    &repo,
                    None,
                    &[
                        "voice-pronounce".into(),
                        "--core".into(),
                        core_s.clone(),
                        "--screenshot".into(),
                        shot.display().to_string(),
                        "--auditions".into(),
                        auditions.display().to_string(),
                    ],
                )?;
                compare_against_repo(
                    &repo,
                    &format!("docs/audio/{}", SNES9X_EXTRA_AUDIO[0]),
                    &auditions.join("clip-2.wav"),
                )?;
                compare_against_repo(
                    &repo,
                    &format!("docs/screens/{}", SNES9X_EXTRA_SCREENS[1]),
                    &shot,
                )?;
                Ok(out)
            }),
        });
    }

    tasks.push(cli_task(
        "voice-compose",
        50,
        exe,
        repo,
        vec!["voice-compose".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "controls-check",
        80,
        exe,
        repo,
        vec!["controls-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "boot-check",
        70,
        exe,
        repo,
        vec!["boot-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "region-check",
        70,
        exe,
        repo,
        vec!["region-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "scene-budget-check",
        76,
        exe,
        repo,
        vec!["scene-budget-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "playtest-routes",
        78,
        exe,
        repo,
        vec!["playtest-routes".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "board-check",
        65,
        exe,
        repo,
        vec!["board-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "recurrent-bench",
        68,
        exe,
        repo,
        vec!["recurrent-bench".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "pkg-check",
        70,
        exe,
        repo,
        vec!["pkg-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "paired-kv-bench",
        68,
        exe,
        repo,
        vec!["paired-kv-bench".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "color-math-check",
        68,
        exe,
        repo,
        vec!["color-math-check".into(), "--core".into(), core_s.clone()],
    ));
    tasks.push(cli_task(
        "planner-check",
        68,
        exe,
        repo,
        vec!["planner-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "critic-check",
        66,
        exe,
        repo,
        vec!["critic-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "shape-check",
        66,
        exe,
        repo,
        vec!["shape-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "save-slots-check",
        64,
        exe,
        repo,
        vec!["save-slots-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "picture-pad-check",
        64,
        exe,
        repo,
        vec!["picture-pad-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "parlor-check",
        64,
        exe,
        repo,
        vec!["parlor-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "sdsp-check",
        64,
        exe,
        repo,
        vec!["sdsp-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "speech-fe-check",
        62,
        exe,
        repo,
        vec!["speech-fe-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "signal-voice-check",
        62,
        exe,
        repo,
        vec!["signal-voice-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "speech-ja-check",
        62,
        exe,
        repo,
        vec!["speech-ja-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "woodshed-check",
        66,
        exe,
        repo,
        vec!["woodshed-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "song-writer-check",
        64,
        exe,
        repo,
        vec!["song-writer-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "telegram-check",
        64,
        exe,
        repo,
        vec!["telegram-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "learners-check",
        64,
        exe,
        repo,
        vec!["learners-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "jackdaw-check",
        66,
        exe,
        repo,
        vec!["jackdaw-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "riposte-check",
        66,
        exe,
        repo,
        vec!["riposte-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "studio-check",
        64,
        exe,
        repo,
        vec!["studio-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "fact-cards-check",
        64,
        exe,
        repo,
        vec!["fact-cards-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "quiz-check",
        66,
        exe,
        repo,
        vec!["quiz-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "copydesk-check",
        66,
        exe,
        repo,
        vec!["copydesk-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "quill-check",
        64,
        exe,
        repo,
        vec!["quill-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "almanac-check",
        66,
        exe,
        repo,
        vec!["almanac-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "terminal512-check",
        64,
        exe,
        repo,
        vec!["terminal512-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "desk-check",
        64,
        exe,
        repo,
        vec!["desk-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "morning-ferry-check",
        66,
        exe,
        repo,
        vec!["morning-ferry-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "school-check",
        64,
        exe,
        repo,
        vec!["school-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "faircopy-check",
        64,
        exe,
        repo,
        vec!["faircopy-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "nightline-check",
        66,
        exe,
        repo,
        vec!["nightline-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "storybook-check",
        64,
        exe,
        repo,
        vec!["storybook-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "kit-companion-check",
        64,
        exe,
        repo,
        vec!["kit-companion-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "maker-wave19-check",
        66,
        exe,
        repo,
        vec!["maker-wave19-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "bell-below-check",
        66,
        exe,
        repo,
        vec!["bell-below-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "catalog-wave19-check",
        68,
        exe,
        repo,
        vec!["catalog-wave19-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "route-finder-check",
        68,
        exe,
        repo,
        vec!["route-finder-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "idea-machine-check",
        66,
        exe,
        repo,
        vec!["idea-machine-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "bindery-check",
        68,
        exe,
        repo,
        vec!["bindery-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "console-receipt-check",
        64,
        exe,
        repo,
        vec!["console-receipt-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "animated-mystery-check",
        66,
        exe,
        repo,
        vec!["animated-mystery-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "cpu-audit-check",
        62,
        exe,
        repo,
        vec!["cpu-audit-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "picture-codebook-shape-palettes",
        50,
        exe,
        repo,
        vec![
            "picture-codebook".into(),
            "--shape-palettes".into(),
            "--core".into(),
            core_s,
        ],
    ));

    tasks
}

fn build_mesen_tasks(exe: &Path, repo: &Path, core: &Path, policy: &str) -> Vec<CheckTask> {
    let mut tasks = Vec::new();
    let core_s = core.display().to_string();

    tasks.push(cli_task(
        "mesen-s-check",
        96,
        exe,
        repo,
        vec!["mesen-s-check".into(), "--core".into(), core_s.clone()],
    ));

    tasks.push(cli_task(
        "stage-trial",
        55,
        exe,
        repo,
        vec![
            "stage-trial".into(),
            "--core".into(),
            core_s.clone(),
            "--policy".into(),
            policy.into(),
        ],
    ));

    // lifecycle + fragment-card.png
    {
        let exe = exe.to_path_buf();
        let repo = repo.to_path_buf();
        let core_s = core_s.clone();
        tasks.push(CheckTask {
            name: "lifecycle-fragment-card".into(),
            weight: 50,
            run: Box::new(move |scratch| {
                let shot = scratch.join("fragment-card.png");
                let out = run_cli(
                    &exe,
                    &repo,
                    None,
                    &[
                        "lifecycle".into(),
                        "--core".into(),
                        core_s.clone(),
                        "--capture".into(),
                        shot.display().to_string(),
                    ],
                )?;
                compare_against_repo(
                    &repo,
                    &format!("docs/screens/{}", MESEN_EXTRA_SCREENS[0]),
                    &shot,
                )?;
                Ok(out)
            }),
        });
    }

    let mesen_simple: &[(&str, u32, &[&str])] = &[
        ("pilot-authored", 35, &["pilot-panel", "--arm", "authored"]),
        ("board-check", 65, &["board-check"]),
        ("recurrent-bench", 68, &["recurrent-bench"]),
        ("museum-check", 65, &["museum-check"]),
        (
            "picture:pine-tree-sailboat",
            55,
            &[
                "console-bench",
                "--suite",
                "picture",
                "--prompt",
                "A PINE TREE AND A SAILBOAT at dusk",
            ],
        ),
        (
            "picture:wharf",
            55,
            &[
                "console-bench",
                "--suite",
                "picture",
                "--prints",
                "test/painter/wharf.txt",
                "--prompt",
                "lamp at the wharf",
            ],
        ),
        (
            "picture:gatehouses",
            55,
            &[
                "console-bench",
                "--suite",
                "picture",
                "--prints",
                "test/painter/gatehouses.txt",
                "--prompt",
                "domed roof over barred door",
            ],
        ),
        (
            "picture:turntable",
            55,
            &["console-bench", "--suite", "picture", "--turntable"],
        ),
        (
            "picture:signal-flags",
            55,
            &[
                "console-bench",
                "--suite",
                "picture",
                "--ordered-features",
                "--prints",
                "test/painter/signal-flags.txt",
                "--prompt",
                "the diamond flag over the bars flag",
            ],
        ),
        ("pulse-check", 65, &["pulse-check"]),
        ("pulse-check-echo", 65, &["pulse-check", "--echo"]),
        ("pulse-check-jam", 65, &["pulse-check", "--jam"]),
        ("composer-check", 60, &["composer-check"]),
        ("color-math-check", 70, &["color-math-check"]),
        ("night-bus-check", 85, &["night-bus-check"]),
        ("afterimage-check", 85, &["afterimage-check"]),
        (
            "ferry-check-night-crossing",
            80,
            &["ferry-check", "--night-crossing"],
        ),
        (
            "intermission",
            75,
            &["console-bench", "--suite", "intermission"],
        ),
        (
            "intermission-fixture",
            94,
            &["console-bench", "--suite", "intermission", "--fixture-model"],
        ),
        (
            "intermission-fixture-long",
            98,
            &[
                "console-bench",
                "--suite",
                "intermission",
                "--fixture-model",
                "--long-set",
            ],
        ),
        (
            "turtle-fixture",
            86,
            &["console-bench", "--suite", "turtle", "--fixture-model"],
        ),
        ("turtle", 70, &["console-bench", "--suite", "turtle"]),
        ("stage", 65, &["console-bench", "--suite", "stage"]),
        ("comet", 65, &["console-bench", "--suite", "comet"]),
        (
            "comet-fixture",
            75,
            &["console-bench", "--suite", "comet", "--fixture-model"],
        ),
        ("museum-fixture", 75, &["museum-check", "--fixture-model"]),
        ("gallery-mesen", 92, &["ci", "gallery-mesen"]),
        (
            "watch-turtle-900",
            45,
            &["watch-check", "--target", "turtle", "--fields", "900"],
        ),
        (
            "watch-good-measure-16000",
            80,
            &[
                "watch-check",
                "--target",
                "good-measure",
                "--fields",
                "16000",
            ],
        ),
        ("voice-pronounce", 50, &["voice-pronounce"]),
        (
            "voice-duration-kana",
            45,
            &["voice-duration", "--listen", "--fixture"],
        ),
        ("measure", 100, &["console-bench", "--suite", "measure"]),
        (
            "measure-composition",
            80,
            &["console-bench", "--suite", "measure", "--composition"],
        ),
        ("notice-fixture", 70, &["notice-check", "--fixture-model"]),
        (
            "layout-sliced-fixture",
            65,
            &["layout", "--sliced", "--fixture-model"],
        ),
        (
            "mac-bus-split-fixture",
            65,
            &["mac-check", "--bus-split", "--fixture-model"],
        ),
        (
            "mac-row-costs-fixture",
            65,
            &["mac-check", "--row-costs", "--fixture-model"],
        ),
        ("audit-native-names", 45, &["audit", "--native-names"]),
        ("controls-check", 82, &["controls-check"]),
        ("boot-check", 72, &["boot-check"]),
        ("scene-budget-check", 76, &["scene-budget-check"]),
        ("region-check", 70, &["region-check"]),
        ("playtest-routes", 78, &["playtest-routes"]),
        ("pkg-check", 70, &["pkg-check"]),
        ("paired-kv-bench", 68, &["paired-kv-bench"]),
        ("planner-check", 68, &["planner-check"]),
        ("critic-check", 66, &["critic-check"]),
        ("shape-check", 66, &["shape-check"]),
        ("save-slots-check", 64, &["save-slots-check"]),
        ("picture-pad-check", 64, &["picture-pad-check"]),
        ("parlor-check", 64, &["parlor-check"]),
        ("sdsp-check", 64, &["sdsp-check"]),
        ("speech-fe-check", 62, &["speech-fe-check"]),
        ("signal-voice-check", 62, &["signal-voice-check"]),
        ("speech-ja-check", 62, &["speech-ja-check"]),
        ("woodshed-check", 66, &["woodshed-check"]),
        ("song-writer-check", 64, &["song-writer-check"]),
        ("telegram-check", 64, &["telegram-check"]),
        ("learners-check", 64, &["learners-check"]),
        ("console-receipt-check", 64, &["console-receipt-check"]),
        ("jackdaw-check", 66, &["jackdaw-check"]),
        ("riposte-check", 66, &["riposte-check"]),
        ("studio-check", 64, &["studio-check"]),
        ("fact-cards-check", 64, &["fact-cards-check"]),
        ("quiz-check", 66, &["quiz-check"]),
        ("copydesk-check", 66, &["copydesk-check"]),
        ("quill-check", 64, &["quill-check"]),
        ("almanac-check", 66, &["almanac-check"]),
        ("terminal512-check", 64, &["terminal512-check"]),
        ("desk-check", 64, &["desk-check"]),
        ("morning-ferry-check", 66, &["morning-ferry-check"]),
        ("school-check", 64, &["school-check"]),
        ("faircopy-check", 64, &["faircopy-check"]),
        ("nightline-check", 66, &["nightline-check"]),
        ("storybook-check", 64, &["storybook-check"]),
        ("kit-companion-check", 64, &["kit-companion-check"]),
        ("maker-wave19-check", 66, &["maker-wave19-check"]),
        ("bell-below-check", 66, &["bell-below-check"]),
        ("animated-mystery-check", 66, &["animated-mystery-check"]),
        ("catalog-wave19-check", 68, &["catalog-wave19-check"]),
        ("route-finder-check", 68, &["route-finder-check"]),
        ("idea-machine-check", 66, &["idea-machine-check"]),
        ("bindery-check", 68, &["bindery-check"]),
        ("cpu-audit-check", 62, &["cpu-audit-check"]),
    ];

    for &(label, weight, base) in mesen_simple {
        let mut argv: Vec<String> = base.iter().map(|s| s.to_string()).collect();
        if let Some(i) = argv.iter().position(|flag| flag == "--prints") {
            let rel = argv[i + 1].clone();
            argv[i + 1] = repo.join(rel).display().to_string();
        }
        argv.extend(["--core".into(), core_s.clone()]);
        tasks.push(cli_task(label, weight, exe, repo, argv));
    }

    tasks.push(playtest_and_club_task(
        "playtest-kit-and-check",
        74,
        exe,
        repo,
        core,
        false,
    ));

    // voice-compose + voice-portrait.png
    {
        let exe = exe.to_path_buf();
        let repo = repo.to_path_buf();
        let core_s = core_s.clone();
        tasks.push(CheckTask {
            name: "voice-compose-portrait".into(),
            weight: 60,
            run: Box::new(move |scratch| {
                let shot = scratch.join("voice-portrait.png");
                let out = run_cli(
                    &exe,
                    &repo,
                    None,
                    &[
                        "voice-compose".into(),
                        "--core".into(),
                        core_s.clone(),
                        "--screenshot".into(),
                        shot.display().to_string(),
                    ],
                )?;
                compare_against_repo(
                    &repo,
                    &format!("docs/screens/{}", MESEN_EXTRA_SCREENS[1]),
                    &shot,
                )?;
                Ok(out)
            }),
        });
    }

    tasks.push(cli_task(
        "game-maker-self-test",
        70,
        exe,
        repo,
        vec![
            "game-maker".into(),
            "self-test".into(),
            "--core".into(),
            core_s,
        ],
    ));

    tasks.push(edited_village_task(
        "maker-edited-village",
        90,
        exe,
        repo,
        core,
        true,
    ));

    tasks
}

fn cli_task(
    name: &str,
    weight: u32,
    exe: &Path,
    repo: &Path,
    argv: Vec<String>,
) -> CheckTask {
    let exe = exe.to_path_buf();
    let repo = repo.to_path_buf();
    CheckTask {
        name: name.to_string(),
        weight,
        run: Box::new(move |_| run_cli(&exe, &repo, None, &argv)),
    }
}

fn playtest_and_club_task(
    name: &str,
    weight: u32,
    exe: &Path,
    repo: &Path,
    core: &Path,
    check_intermission_fixtures: bool,
) -> CheckTask {
    let exe = exe.to_path_buf();
    let repo = repo.to_path_buf();
    let core_s = core.display().to_string();
    CheckTask {
        name: name.to_string(),
        weight,
        run: Box::new(move |scratch| {
            let playtest_dir = scratch.join("playtest");
            let dir_s = playtest_dir.display().to_string();
            run_cli(
                &exe,
                &repo,
                None,
                &[
                    "playtest-kit".into(),
                    "--authored-only".into(),
                    "--out-dir".into(),
                    dir_s.clone(),
                ],
            )?;
            let sums_path = playtest_dir.join("SHA256SUMS");
            let sums = String::from_utf8(read_capped(&sums_path, 1024 * 1024)?)
                .map_err(|e| format!("decode {}: {e}", sums_path.display()))?;
            let count = sums.lines().count();
            if count != PLAYTEST_SHA_LINES {
                return Err(format!(
                    "{}: expected {PLAYTEST_SHA_LINES} lines, got {count}",
                    sums_path.display()
                ));
            }
            let out = run_cli(
                &exe,
                &repo,
                None,
                &[
                    "playtest-check".into(),
                    "--authored-only".into(),
                    "--out-dir".into(),
                    dir_s,
                    "--core".into(),
                    core_s.clone(),
                ],
            )?;
            if check_intermission_fixtures {
                for (suffix, long_set) in [("short", false), ("long", true)] {
                    let rom = scratch.join(format!("club-fixture-{suffix}.sfc"));
                    let mut build_args = vec![
                        "build".into(),
                        "--target".into(),
                        "intermission-club".into(),
                        "--fixture-model".into(),
                    ];
                    if long_set {
                        build_args.push("--long-set".into());
                    }
                    build_args.extend([
                        "--out".into(),
                        rom.display().to_string(),
                        "--force".into(),
                    ]);
                    run_cli(&exe, &repo, None, &build_args)?;
                    run_cli(
                        &exe,
                        &repo,
                        None,
                        &[
                            "rom-check".into(),
                            rom.display().to_string(),
                            "--intermission".into(),
                        ],
                    )?;
                }
            }
            Ok(out)
        }),
    }
}

fn edited_village_task(
    name: &str,
    weight: u32,
    exe: &Path,
    repo: &Path,
    core: &Path,
    check_pin_png: bool,
) -> CheckTask {
    let exe = exe.to_path_buf();
    let repo = repo.to_path_buf();
    let core_s = core.display().to_string();
    CheckTask {
        name: name.to_string(),
        weight,
        run: Box::new(move |scratch| {
            run_cli(
                &exe,
                &repo,
                Some(scratch),
                &[
                    "game-maker".into(),
                    "scaffold".into(),
                    "--project".into(),
                    "edited-village".into(),
                    "--with-pin".into(),
                ],
            )?;
            let village = scratch.join("edited-village");
            fs::write(
                village.join("test/notice/pin-action.txt"),
                "SPOTTED\nBORROWED\n",
            )
            .map_err(|e| format!("write pin-action.txt: {e}"))?;
            replace_exact(
                &village.join("examples/notice_board/notice.s"),
                "MIRA LOST A COPPER KETTLE",
                "MIRA NEEDS HER COPPER KETTLE",
            )?;
            replace_exact(
                &village.join("test/notice/captions.txt"),
                "MIRA LOST A COPPER KETTLE",
                "MIRA NEEDS HER COPPER KETTLE",
            )?;
            replace_exact(
                &village.join("test/notice/rumor-context.txt"),
                "Mira and the lamp",
                "Mira at dusk",
            )?;
            let out = run_cli(
                &exe,
                &repo,
                Some(scratch),
                &[
                    "game-maker".into(),
                    "verify".into(),
                    "--project".into(),
                    "edited-village".into(),
                    "--repo-root".into(),
                    repo.display().to_string(),
                    "--core".into(),
                    core_s.clone(),
                    "--fixture-model".into(),
                    "--out".into(),
                    "village-receipt".into(),
                ],
            )?;
            let receipt_dir = scratch.join("village-receipt");
            let receipt = String::from_utf8(read_capped(
                &receipt_dir.join("receipt.txt"),
                1024 * 1024,
            )?)
            .map_err(|e| format!("decode receipt.txt: {e}"))?;
            for needle in ["Mira at dusk [", "visible pin \"PINNED  SPOTTED\""] {
                if !receipt.contains(needle) {
                    return Err(format!("village receipt missing {needle:?}:\n{receipt}"));
                }
            }
            if check_pin_png {
                compare_against_repo(
                    &repo,
                    &format!("docs/screens/{}", MESEN_EXTRA_SCREENS[2]),
                    &receipt_dir.join("pin-kept.png"),
                )?;
            }
            run_cli(
                &exe,
                &repo,
                Some(scratch),
                &[
                    "rom-check".into(),
                    receipt_dir.join("notice-live.sfc").display().to_string(),
                ],
            )?;
            Ok(out)
        }),
    }
}

fn replace_exact(path: &Path, from: &str, to: &str) -> Result<(), String> {
    let text = String::from_utf8(read_capped(path, 2 * 1024 * 1024)?)
        .map_err(|e| format!("decode {}: {e}", path.display()))?;
    if !text.contains(from) {
        return Err(format!("{}: expected substring {from:?}", path.display()));
    }
    fs::write(path, text.replace(from, to))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

fn compare_against_repo(repo: &Path, rel_expected: &str, actual_path: &Path) -> Result<(), String> {
    let expected = read_capped(&repo.join(rel_expected), 8 * 1024 * 1024)?;
    let actual = read_capped(actual_path, 8 * 1024 * 1024)?;
    compare(rel_expected, &expected, &actual)
}

pub(super) fn resolve_playable_policy(repo: &Path, args: &[String]) -> Result<String, String> {
    if let Some(policy) = crate::flag_value(args, "--policy") {
        if policy.is_empty() {
            return Err("--policy must not be empty".into());
        }
        return Ok(policy);
    }
    let manifest = repo.join("tools/tokens4snes-train/Cargo.toml");
    let stdout = run_program(
        "cargo",
        repo,
        &[
            "run".into(),
            "--locked".into(),
            "--release".into(),
            "--manifest-path".into(),
            manifest.display().to_string(),
            "--".into(),
            "decide".into(),
            "stage".into(),
        ],
    )?;
    parse_playable_policy(&stdout)
}

fn parse_playable_policy(report: &str) -> Result<String, String> {
    for line in report.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() == Some("playable_policy")
            && let Some(value) = parts.next()
        {
            return Ok(value.to_string());
        }
    }
    Err(format!(
        "tokens4snes-train decide stage did not print playable_policy:\n{report}"
    ))
}

fn run_program(program: &str, cwd: &Path, args: &[String]) -> Result<String, String> {
    let output = Command::new(program)
        .current_dir(cwd)
        .args(args)
        .output()
        .map_err(|e| format!("run {program} {:?}: {e}", args))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        return Err(format!(
            "{program} {} failed ({})\nstdout:\n{stdout}\nstderr:\n{stderr}",
            args.join(" "),
            output.status
        ));
    }
    Ok(stdout)
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("current executable: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_playable_policy_line() {
        let sample = "volunteer_table 0011\nplayable_policy LRLRLRLR\n";
        assert_eq!(parse_playable_policy(sample).unwrap(), "LRLRLRLR");
        assert!(parse_playable_policy("no policy here\n").is_err());
    }

    #[test]
    fn replace_exact_fails_when_pattern_is_missing() {
        let dir = crate::scratch::Scratch::new("ci-replace").unwrap();
        let file = dir.path().join("sample.txt");
        fs::write(&file, "hello world\n").unwrap();
        replace_exact(&file, "world", "snes").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello snes\n");
        assert!(replace_exact(&file, "missing", "x").is_err());
    }

    #[test]
    fn stage_builders_construct_complete_check_lists() {
        let exe = Path::new("tokens4snes-cli");
        let repo = Path::new(".");
        let core = Path::new("core.so");
        let snes9x = build_snes9x_tasks(exe, repo, core, "0123");
        // snes9x-check + pilot + maker + playtest + 3 pictures + 3 * (22 gallery + 17 power) + 53 tail checks
        assert_eq!(snes9x.len(), 7 + 3 * (SNES9X.len() + 17) + 53);
        let mesen = build_mesen_tasks(exe, repo, core, "0123");
        // mesen-s-check + stage-trial + lifecycle + 84 simple + playtest + voice-compose + self-test + maker
        assert_eq!(mesen.len(), 91);
        for tasks in [snes9x, mesen] {
            assert_eq!(tasks.iter().filter(|t| t.name == "pilot-authored").count(), 1);
        }
    }
}
