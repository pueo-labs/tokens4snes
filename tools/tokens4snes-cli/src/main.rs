//! Offline host CLI for Tokens4SNES. Verbs: doctor, audit, hygiene, build,
//! rom-check, mac-check, layout, tokenize, index-read, attention-replay, sequence, first-token, projection, convert, t3, t0, fixup, prefill, context, tools,
//! prefix, stress, agent, emu, and all.

mod ablation;
mod agent;
mod boards;
mod lowrank_screen;
#[path = "../../model_pkg.rs"]
mod model_pkg;
mod composer_critic;
mod paired_kv_bench;
mod pkg_cart;
mod planner_cart;
mod recurrent_bench;
mod recurrent_runtime;
mod shape_dsl;
mod stats;
mod ci;
mod agentbench;
mod padbench;
mod attnbench;
mod attention_mass;
mod qwen_fit;
mod audit;
mod audit_names;
mod context;
mod corpus_eval;
#[path = "../../corpus_reader.rs"]
mod corpus_reader;
mod int_eval;
#[cfg(test)]
#[path = "../../qat_fixture.rs"]
mod qat_fixture;
#[path = "../../assistant_cases.rs"]
mod assistant_cases;
#[path = "../../assistant_decode.rs"]
mod assistant_decode;
#[path = "../../assistant_tools.rs"]
mod assistant_tools;
mod int_replies;
mod chat_v1;
mod chat_font;
mod chat_desk;
mod decoding_eval;
mod convert;
mod cpu;
mod emu;
mod previews;
mod showcase;
mod region;
mod fixup;
mod hostpath;
mod hygiene;
mod mac;
mod macbench;
mod midnight;
mod club;
mod comet;
mod museum;
mod museum_hdma;
mod night_ja;
mod notice;
mod turtle;
mod watch;
mod maker;
mod measure;
mod afterimage;
mod night_bus;
mod pulse;
mod woodshed;
mod song_writer;
mod telegram;
mod learners;
mod jackdaw;
mod riposte;
mod decisions;
mod tool_wire;
#[path = "../../sealed_guard.rs"]
mod sealed_guard;
mod turn_machine;
mod studio;
mod fact_cards;
mod lantern_quiz;
mod copy_desk;
mod quill;
mod overlap;
mod harbor_almanac;
mod context_policy;
mod terminal512;
mod midnight_desk;
mod assistant_recipes;
mod low_water;
mod morning_ferry;
mod night_school;
mod fair_copy;
mod night_line;
mod sealed_storybook;
mod wait_companion;
mod signal_watch;
mod bell_below;
mod catalog_wave19;
mod route_finder;
mod idea_machine;
mod bindery;
mod cpu_audit;
mod rights_gate;
mod publish_dryrun;
mod rune;
mod reading_room;
mod composer;
mod parlor;
mod layout;
mod lifecycle;
mod lineage;
mod projection;
mod scratch;
mod save;
mod save_slots;
mod screens;
mod mathbench;
mod prefill;
mod prefix;
mod phrase;
mod radio;
mod receipt;
mod ref_model;
mod rescalebench;
mod rom_digests;
mod rombuild;
mod scanbench;
mod scene_tiles;
mod sfc;
mod stress;
mod student;
mod picture;
mod playtest;
mod picture_tiles;
mod stage;
mod console_bench;
mod console_receipt;
mod animated_mystery;
mod sound;
mod sdsp;
mod signal_voice;
mod spc700;
mod speech_fe;
mod speech_ja;
mod voice;
mod voice_ballot;
mod voice_duration;
mod t0;
mod ternarybench;
mod tokbench;
mod tokenizer_cart;
mod tools;
mod turn_budget;
mod tile_spans;

#[allow(unused_imports)]
use crate::sfc::PlainCanonical;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sfc::SfcReport;
use sfc::sha256_hex;

fn main() -> ExitCode {
    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}

fn dispatch() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Global: every emulator run in this process uses this power-on memory.
    if let Some(at) = args.iter().position(|a| a == "--power-on") {
        let value = args.get(at + 1).ok_or("--power-on requires zero, ones or random:SEED")?;
        emu::set_power_on(emu::parse_power_on(value)?);
        args.drain(at..at + 2);
    }
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        return print_help();
    }
    if args.iter().any(|a| a == "--cast")
        && !(args[0] == "build" && flag_value(&args, "--target").as_deref() == Some("chat"))
    {
        return Err("--cast is only available for build --target chat".into());
    }
    let json = args.iter().any(|a| a == "--json");
    if args[0] == "game-maker" {
        return finish("game-maker", json, maker::run(&args));
    }
    let repo = repo_flag(&args)?;
    match args[0].as_str() {
        "ci" => finish("ci", json, ci::run(&repo, &args)),
        "doctor" => cmd_doctor(&repo, &args, json),
        "audit" if args.iter().any(|arg| arg == "--native-names") => {
            let core = if args.iter().any(|arg| arg == "--core") {
                Some(flag_path(&args, "--core").ok_or("--core requires a library path")?)
            } else {
                None
            };
            finish("audit", json, audit_names::check(&repo, core.as_deref()))
        }
        "audit" => finish("audit", json, audit::audit_repo(&repo)),
        "hygiene" => finish("hygiene", json, hygiene::run_hygiene(&repo)),
        "previews" => finish("previews", json, previews::run(&repo, &args[1..])),
        "showcase" => finish("showcase", json, showcase::run(&repo, &args[1..])),
        "region-check" => finish("region-check", json, region::run(&repo, &args)),
        "build" => cmd_build(&repo, &args, json),
        "rom-check" => cmd_rom_check(&args, json),
        "mac-check" if args.iter().any(|a| a == "--row-costs") => finish("mac-check", json, macbench::row_costs(&repo, &args)),
        "mac-check" if args.iter().any(|a| a == "--bus-split") => finish("mac-check", json, macbench::bus_split(&repo, &args)),
        "mac-check" => finish("mac-check", json, macbench::check(&repo)),
        "tile-spans" => finish("tile-spans", json, tile_spans::run(&args)),
        "layout" => finish("layout", json, layout::check(&repo, &args)),
        "pad-live" => finish("pad-live", json, emu::pad_live(&repo)),
        "tokenize" => finish("tokenize", json, tokenizer_cart::check(&repo, &args)),
        "snes9x-check" => finish("snes9x-check", json, emu::snes9x_check(&repo, &flag_path(&args, "--core").ok_or("missing --core path")?)),
        "mesen-s-check" => finish("mesen-s-check", json, emu::mesen_s_check(&repo, &flag_path(&args, "--core").ok_or("missing --core path")?)),
        "notice-check" => {
            let core = flag_path(&args, "--core").ok_or("notice-check needs --core")?;
            let result = if args.iter().any(|arg| arg == "--model-on" || arg == "--fixture-model") {
                projection::notice_live::check(&repo, &args, &core)
            } else {
                notice::verify(&repo, &core, flag_path(&args,"--capture").as_deref())
            };
            finish("notice-check", json, result)
        }
        "picture-codebook" => finish("picture-codebook",json,picture_tiles::run(&repo,&args)),
        "picture-pad-check" => finish("picture-pad-check", json, picture::pad::check(&repo, &args)),
        "picture-study" => finish("picture-study",json,picture::evaluate(&args)),
        "console-bench" => finish("console-bench", json, console_bench::run(&repo, &args)),
        "watch-check" => finish("watch-check", json, watch::run(&repo, &args[1..])),
        "stage-trial" => finish("stage-trial",json,stage::trial::run(&repo,&args)),
        "student-refine" => finish("student-refine", json, student::refine(&repo, &args)),
        "student-train" => finish("student-train", json, ref_model::student_gradient::train::run(&repo, &args)),
        "student-gradient" => finish("student-gradient", json, ref_model::student_gradient::check(&repo)),
        "student-warmup" => finish("student-warmup", json, student::prepare(&repo, &args)),
        "radio-study" => finish("radio-study", json, radio::study(&repo, &args)),
        "museum-check" => finish("museum-check", json, museum::check(&repo, &args)),
        "midnight-receipt" => finish("midnight-receipt", json, midnight::receipt::run(&repo, &args[1..])),
        "midnight-check" => {
            let core = flag_path(&args, "--core")
                .or_else(|| hostpath::find_libretro_core("snes9x"))
                .ok_or("midnight-check needs --core <libretro library>, or snes9x_libretro on TOKENS4SNES_LIBRETRO, PATH, or /usr/lib/libretro")?;
            if args.iter().any(|s| s == "--model-on") { return finish("midnight-check", json, projection::night_check(&repo, &args, &core)); }
            if args.iter().any(|s| s == "--cutoffs" || s == "--fastrom") { return Err("receiver options --fastrom and --cutoffs require --model-on".into()); }
            finish("midnight-check", json, midnight::verify(&repo, &core, midnight::Language::parse(&args)?, flag_path(&args, "--capture").as_deref()))
        }
        "lifecycle" => finish("lifecycle", json, lifecycle::check_with_capture(&repo,flag_path(&args,"--core").as_deref(),flag_path(&args,"--capture").as_deref())),
        "eval" => finish("eval", json, corpus_eval::run(&repo, &args)),
        "eval-ablation" => finish("eval-ablation", json, ablation::run(&repo, &args)),
        "eval-int" => finish("eval-int", json, int_eval::run(&repo, &args)),
        "probe-cart" => finish("probe-cart", json, int_replies::cart::run(&repo, &args)),
        "quick-study" => finish("quick-study", json, int_replies::quick_study::run(&repo, &args)),
        "probe-int" | "heldout-int" => finish(&args[0], json, int_replies::run(&repo, &args)),
        "tool-rules" => finish("tool-rules", json, int_replies::rules::run(&args)),
        "tool-slots" => finish("tool-slots", json, int_replies::slots::run(&args)),
        "tool-intent" => finish("tool-intent", json, int_replies::intent::run(&repo, &args)),
        "voice-pronounce" => finish("voice-pronounce", json, voice::pronounce(&repo, &args)),
        "voice-score" => finish("voice-score", json, voice_ballot::run(&args)),
        "voice-compose" => finish("voice-compose",json,voice::compose(&repo, &args)),
        "afterimage-check" => finish("afterimage-check",json,afterimage::run(&repo,&args,true)),
        "night-bus-check" => finish("night-bus-check",json,night_bus::run(&repo,&args,true)),
        "pulse-check" => finish("pulse-check",json,pulse::run(&repo,&args,true)),
        "composer-check" => finish("composer-check",json,composer::run(&repo,&args,true)),
        "color-math-check" => finish("color-math-check",json,composer::color_math::run(&repo,&args)),
        "parlor-check" => finish("parlor-check", json, parlor::run(&repo, &args, true)),
        "planner-check" => finish("planner-check", json, planner_cart::run(&repo, &args)),
        "critic-check" => finish("critic-check", json, composer_critic::run(&repo, &args)),
        "shape-check" => finish("shape-check", json, shape_dsl::run(&repo, &args)),
        "voice-study" => finish("voice-study",json,voice::study(&repo, &args)),
        "voice-duration" => finish("voice-duration",json,voice_duration::study(&repo, &args)),
        "sound-check" => finish("sound-check",json,sound::check_capture(&repo,&flag_path(&args,"--core").ok_or("sound-check needs --core")?,flag_path(&args,"--capture").as_deref())),
        "sdsp-check" => finish("sdsp-check", json, sdsp::check(&repo, &args)),
        "speech-fe-check" => finish("speech-fe-check", json, speech_fe::check(&repo, &args)),
        "signal-voice-check" => finish("signal-voice-check", json, signal_voice::check(&repo, &args)),
        "speech-ja-check" => finish("speech-ja-check", json, speech_ja::check(&repo, &args)),
        "spc-budget" => finish("spc-budget", json, woodshed::run_spc_budget(&repo)),
        "woodshed-check" => finish("woodshed-check", json, woodshed::check(&repo, &args)),
        "song-listen-pack" => finish("song-listen-pack", json, song_writer::run_listen_pack(&args)),
        "song-writer-check" => finish("song-writer-check", json, song_writer::check(&repo, &args)),
        "telegram-check" => finish("telegram-check", json, telegram::check(&repo, &args)),
        "decisions-check" => finish("decisions-check", json, decisions::check(&repo)),
        "lesson-order" => finish("lesson-order", json, learners::order::run(&repo, &args)),
        "learner-receipt" => finish("learner-receipt", json, learners::receipt::run(&repo, &args)),
        "console-receipt" => finish("console-receipt", json, console_receipt::run(&repo, &args[1..])),
        "console-receipt-check" => finish("console-receipt-check", json, console_receipt::check(&repo, &args)),
        "animated-mystery-check" => finish("animated-mystery-check", json, animated_mystery::check(&repo, &args)),
        "learners-check" => finish("learners-check", json, learners::check(&repo, &args)),
        "jackdaw-check" => finish("jackdaw-check", json, jackdaw::check(&repo, &args)),
        "riposte-check" => finish("riposte-check", json, riposte::check(&repo, &args)),
        "turn-machine-check" => finish("turn-machine-check", json, turn_machine::check(&repo)),
        "studio-check" => finish("studio-check", json, studio::check(&repo, &args)),
        "cards" => finish("cards", json, fact_cards::run_cards_builder()),
        "fact-cards-check" => finish("fact-cards-check", json, fact_cards::check(&repo, &args)),
        "quiz-check" => finish("quiz-check", json, lantern_quiz::check(&repo, &args)),
        "copydesk-check" => finish("copydesk-check", json, copy_desk::check(&repo, &args)),
        "typing-sim" => finish("typing-sim", json, quill::run_typing_sim_cli()),
        "quill-check" => finish("quill-check", json, quill::check(&repo, &args)),
        "overlap-sim" | "memo" | "overlap-check" => finish(&args[0], json, overlap::check(&repo)),
        "almanac-check" => finish("almanac-check", json, harbor_almanac::check(&repo, &args)),
        "context-policy-check" | "eval-ledger" => finish(&args[0], json, context_policy::check()),
        "terminal512-check" => finish("terminal512-check", json, terminal512::check(&repo, &args)),
        "desk-check" => finish("desk-check", json, midnight_desk::check(&repo, &args)),
        "recipes-check" => finish("recipes-check", json, assistant_recipes::check()),
        "recurrent-runtime-check" => finish("recurrent-runtime-check", json, recurrent_runtime::check(&repo)),
        "low-water-check" => finish("low-water-check", json, low_water::check(&repo, &args)),
        "morning-ferry-check" => finish("morning-ferry-check", json, morning_ferry::check(&repo, &args)),
        "school-check" => finish("school-check", json, night_school::check(&repo, &args)),
        "faircopy-check" => finish("faircopy-check", json, fair_copy::check(&repo, &args)),
        "nightline-check" => finish("nightline-check", json, night_line::check(&repo, &args)),
        "storybook-check" => finish("storybook-check", json, sealed_storybook::check(&repo, &args)),
        "kit-companion-check" => finish("kit-companion-check", json, wait_companion::check(&repo, &args)),
        "maker-wave19-check" => finish("maker-wave19-check", json, signal_watch::check(&repo, &args)),
        "bell-below-check" => finish("bell-below-check", json, bell_below::check(&repo, &args)),
        "catalog-wave19-check" => finish("catalog-wave19-check", json, catalog_wave19::check(&repo, &args)),
        "route-finder" => finish("route-finder", json, route_finder::run(&args)),
        "route-finder-check" => finish("route-finder-check", json, route_finder::check(&repo, &flag_path(&args, "--core").ok_or("route-finder-check needs --core")?)),
        "idea-machine-check" => finish("idea-machine-check", json, idea_machine::run_check(&args)),
        "bindery-check" => finish("bindery-check", json, bindery::run_check(&args)),
        "preflight-check" => finish("preflight-check", json, sfc::preflight_self_test(&repo)),
        "cpu-audit-check" => finish("cpu-audit-check", json, cpu_audit::check(&repo, &args)),
        "rights-check" => finish("rights-check", json, rights_gate::check_repo(&repo)),
        "rom-digests" => finish("rom-digests", json, rom_digests::run(&repo, &args)),
        "model-card" => finish("model-card", json, publish_dryrun::run_model_card(&repo, &args)),
        "publish-dryrun" => finish("publish-dryrun", json, publish_dryrun::run_publish_dryrun(&repo, &args)),
        cmd @ ("ferry-post" | "ferry-check") => finish(cmd, json, projection::ferry_post::run(&repo, &args, cmd == "ferry-check")),
        "screens" => finish("screens",json,screens::run(&repo,&args)),
        "save" | "saves" => finish(&args[0], json, save::run(&args)),
        "save-slots-check" => finish("save-slots-check", json, save_slots::check(&repo, &args)),
        "playtest-check" => finish("playtest-check",json,playtest::verify(&repo,&args)),
        "playtest-kit" => finish("playtest-kit",json,playtest::run(&repo,&args)),
        "terminal-decode-check" => finish("terminal-decode-check",json,projection::terminal_decode::run(&repo,&args)),
        "chat-check" => finish("chat-check",json,projection::chat_check::run(&repo,&args)),
        "chat-eval" => finish("chat-eval",json,projection::chat_check::panel::run(&repo,&args)),
        "pilot-panel" => finish("pilot-panel",json,projection::chat_check::pilot::run(&repo,&args)),
        "quick-check" => finish("quick-check",json,projection::chat_check::quick::run(&repo,&args)),
        "cast-check" => finish("cast-check",json,projection::chat_check::cast::run(&repo,&args)),
        "context-ring-check" => finish("context-ring-check",json,projection::context_ring::run(&repo,&args)),
        "saved-replay-check" => finish("saved-replay-check", json, projection::saved_replay::run(&repo, &args)),
        "station-head-check" => finish("station-head-check", json, projection::station_head::run(&repo, &args)),
        "action-desk-check" => finish("action-desk-check",json,projection::action_desk(&repo,&args,true)),
        "controls-check" => finish("controls-check", json, projection::cancel_controls::run(&repo, &args)),
        "board-check" => finish("board-check", json, boards::check(&repo, &args)),
        "lowrank-screen" => finish("lowrank-screen", json, lowrank_screen::run(&args)),
        "model" => finish("model", json, pkg_cart::run_model(&args)),
        "pack" => finish("pack", json, pkg_cart::run_pack(&repo, &args)),
        "paired-kv-bench" => finish("paired-kv-bench", json, paired_kv_bench::check(&repo, &args)),
        "pkg-check" => finish("pkg-check", json, pkg_cart::check(&repo, &args)),
        "recurrent-bench" => finish("recurrent-bench", json, recurrent_bench::check(&repo, &args)),
        "boot-check" => finish("boot-check", json, projection::boot_check::run(&repo, &args)),
        "scene-budget-check" => finish("scene-budget-check", json, projection::scene_budget::run(&repo, &args)),
        "playtest-routes" => finish("playtest-routes", json, projection::playtest_routes::run(&repo, &args)),
        "phrase-replay" => finish("phrase-replay", json, projection::phrase_replay(&repo,&args)),
        "phrase-check" => finish("phrase-check", json, phrase::check(&repo, flag_path(&args, "--core").as_deref())),
        "phrase-study" => finish("phrase-study", json, phrase::run(&repo, &args)),
        "mass-study" => finish("mass-study", json, attention_mass::run(&repo, &args)),
        "qwen-tokenizer" => finish("qwen-tokenizer", json, flag_path(&args, "--input").ok_or_else(|| "missing --input directory".to_string()).and_then(|dir| qwen_fit::token_study(&dir, &args))),
        "qwen-forward" => finish("qwen-forward", json, flag_path(&args, "--input").ok_or_else(|| "missing --input directory".to_string()).and_then(|dir| qwen_fit::validate(&dir))),
        "qwen-fit" => finish("qwen-fit", json, flag_path(&args, "--input").ok_or_else(|| "missing --input directory".to_string()).and_then(|dir| qwen_fit::study(&dir))),
        "rope-study" => finish("rope-study", json, mathbench::rope_study()),
        "index-read" => finish("index-read", json, emu::index_read(&repo)),
        "paired-heads" => finish("paired-heads", json, ref_model::paired_heads::run(&repo, &args)),
        "attention-replay" => finish("attention-replay", json, attnbench::checkpoint(&repo, &args)),
        "sequence" => finish("sequence", json, projection::sequence(&repo, &args)),
        "first-token" => finish("first-token", json, projection::first_token(&repo, &args)),
        "projection" => finish("projection", json, projection::check(&repo, &args)),
        "t0" => finish("t0", json, t0::check(&repo)),
        "ternary-bench" => finish("ternary-bench", json, ternarybench::native::both(&repo)),
        "convert" => cmd_convert(&repo, &args, json),
        "t3" => cmd_t3(&repo, &args, json),
        "fixup" => cmd_fixup(&repo, &args, json),
        "prefill" => cmd_prefill(&repo, &args, json),
        "turn-budget" => finish("turn-budget", json, turn_budget::run(&repo, &args)),
        "context" => finish("context", json, context::check()),
        "tools" => cmd_tools(&repo, &args, json),
        "prefix" => cmd_prefix(&repo, &args, json),
        "stress" => cmd_stress(&repo, &args, json),
        "agent" => cmd_agent(&repo, &args, json),
        "emu" => finish("emu", json, emu::check(&repo)),
        "all" => cmd_all(&repo, json),
        other => Err(format!(
            "unknown verb '{other}'. Run `tokens4snes-cli --help` for the full verb list (core verbs: doctor, audit, hygiene, build, rom-check, preflight-check, cpu-audit-check, rights-check, model-card, publish-dryrun, model, pack, pkg-check, save-slots, game-maker, playtest-kit, ci, all)"
        )),
    }
}

fn cmd_doctor(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let ca65 = rombuild::tool_version("ca65")?;
    let ld65 = rombuild::tool_version("ld65")?;
    let mut detail = format!("ca65: {ca65}\nld65: {ld65}");
    detail.push_str(&hostpath::core_report());
    let model = flag_path(args, "--model");
    let tok = flag_path(args, "--tokenizer");
    let allow = args.iter().any(|a| a == "--allow-custom-hashes");
    if let Some(path) = model {
        detail.push_str(&check_hash(
            repo,
            &path,
            "model",
            sfc::EXPECTED_MODEL_SHA256,
            allow,
        )?);
    }
    if let Some(path) = tok {
        detail.push_str(&check_hash(
            repo,
            &path,
            "tokenizer",
            sfc::EXPECTED_TOK_SHA256,
            allow,
        )?);
    }
    finish("doctor", json, Ok(detail))
}

fn check_hash(
    repo: &Path,
    path: &Path,
    label: &str,
    expected: &str,
    allow: bool,
) -> Result<String, String> {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        repo.join(path)
    };
    let bytes = read_capped(&full, 16 * 1024 * 1024)?;
    let got = sfc::sha256_hex(&bytes);
    if !allow && got != expected {
        return Err(format!(
            "{label} SHA-256 mismatch for {}\n  expected: {expected}\n  actual:   {got}",
            full.display()
        ));
    }
    Ok(format!("\n{label}: {got}"))
}

fn cmd_build(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    finish("build", json, build_target(repo, args))
}

/// Build one cartridge and return its report. The playtest kit calls this too.
pub(crate) fn build_target(repo: &Path, args: &[String]) -> Result<String, String> {
    let target = flag_value(args, "--target").unwrap_or_else(|| "blank".to_string());
    if target == "fragment-card" { return lifecycle::build_card(repo, args); }
    if target == "afterimage-sessions" { return afterimage::run(repo, args, false); }
    if target == "night-bus" { return night_bus::run(repo, args, false); }
    if target == "pulse-deck" { return pulse::run(repo, args, false); }
    if target == "scene-composer" { return composer::run(repo, args, false); }
    if target == "parlor-sketch" { return parlor::run(repo, args, false); }
    if target == "woodshed" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/woodshed.sfc"));
        return woodshed::build_target(repo, args, &out);
    }
    if target == "singing-telegram" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/singing-telegram.sfc"));
        return telegram::build_target(repo, args, &out);
    }
    if target == "jackdaw" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/jackdaw.sfc"));
        return jackdaw::build_target(repo, args, &out);
    }
    if target == "riposte" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/riposte.sfc"));
        return riposte::build_target(repo, args, &out);
    }
    if target == "agent-studio" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/agent-studio.sfc"));
        return studio::build_target(repo, args, &out);
    }
    if target == "lantern-quiz" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/lantern-quiz.sfc"));
        return lantern_quiz::build_target(repo, args, &out);
    }
    if target == "copy-desk" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/copy-desk.sfc"));
        return copy_desk::build_target(repo, args, &out);
    }
    if target == "harbor-almanac" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/harbor-almanac.sfc"));
        return harbor_almanac::build_target(repo, args, &out);
    }
    if target == "midnight-desk" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/midnight-desk.sfc"));
        return midnight_desk::build_target(repo, args, &out);
    }
    if target == "low-water" {
        return low_water::build(repo, args);
    }
    if target == "morning-ferry" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/morning-ferry.sfc"));
        return morning_ferry::build_target(repo, args, &out);
    }
    if target == "night-school" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/night-school.sfc"));
        return night_school::build_target(repo, args, &out);
    }
    if target == "fair-copy" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/fair-copy.sfc"));
        return fair_copy::build_target(repo, args, &out);
    }
    if target == "night-line" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/night-line.sfc"));
        return night_line::build_target(repo, args, &out);
    }
    if target == "sealed-storybook" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/sealed-storybook.sfc"));
        return sealed_storybook::build_target(repo, args, &out);
    }
    if target == "signal-watch" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/signal-watch.sfc"));
        return signal_watch::build_target(repo, args, &out);
    }
    if target == "bell-below" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/bell-below.sfc"));
        return bell_below::build_target(repo, args, &out);
    }
    if target == "idea-machine" {
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/idea-machine.sfc"));
        return idea_machine::build_target(repo, args, &out);
    }
    if target == "bindery" {
        let exhirom = args.iter().any(|a| a == "--exhirom");
        let default_name = if exhirom { "build/bindery-6m.sfc" } else { "build/bindery-4m.sfc" };
        let out = flag_path(args, "--out").unwrap_or_else(|| repo.join(default_name));
        return bindery::build_target(repo, args, &out, exhirom);
    }
    if target == "intermission-club" { return club::run(repo, args, false); }
    if target == "good-measure" { return measure::run(repo, args, false); }
    if target == "voice-workshop" { return voice::build_text(repo, args); }
    if target == "signal-voice" { return voice::build(repo, args); }
    if target == "comet-dispatch" { return comet::run(repo, args, false); }
    if target == "museum" { return museum::build(repo, args); }
    if target == "vanishing-act" { return stage::run(repo,args,false); }
    if target == "picture" { return picture::run(repo,args,false); }
    if target == "station-sound" { return sound::build(repo,args); }
    if target == "action-desk" { return projection::action_desk(repo,args,false); }
    if target == "turtle" { return turtle::run(repo,args,false); }
    if target == "notice-board" { return notice::build(repo,args); }
    if target == "midnight" { return midnight::build(repo, args); }
    if target == "terminal" { return projection::build_terminal(repo, args); }
    if target == "chat" { return chat_v1::build(repo, args); }
    if target != "blank" {
        return Err(format!(
            "unknown build target '{target}', expected blank, fragment-card, chat, terminal, midnight, action-desk, comet-dispatch, good-measure, intermission-club, afterimage-sessions, night-bus, pulse-deck, scene-composer, parlor-sketch, woodshed, singing-telegram, jackdaw, riposte, agent-studio, lantern-quiz, copy-desk, harbor-almanac, midnight-desk, low-water, morning-ferry, night-school, fair-copy, night-line, sealed-storybook, signal-watch, bell-below, idea-machine, bindery, museum, notice-board, turtle, picture, signal-voice, station-sound, voice-workshop or vanishing-act"
        ));
    }
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("build/blank.sfc"));
    let force = args.iter().any(|a| a == "--force");
    let dry = args.iter().any(|a| a == "--dry-run");
    let report = rombuild::build_blank(repo, &out, force, dry)?;
    Ok(if dry {
        format!("dry-run blank -> {}", out.display())
    } else {
        format_report(&report, &out)
    })
}

fn cmd_rom_check(args: &[String], json: bool) -> Result<(), String> {
    let mut path = None;
    let mut board = None;
    let mut tables = None;
    let mut museum_hdma = false;
    let mut options = args.iter().skip(1);
    while let Some(arg) = options.next() {
        match arg.as_str() {
            "--repo-root" => {
                options.next().ok_or("--repo-root requires a directory")?;
            }
            "--json" => {}
            "--packed-tables" => {
                let dir = options.next().filter(|s| !s.starts_with("--")).ok_or("--packed-tables needs a canonical-v1 directory")?;
                if tables.replace(Path::new(dir)).is_some() {
                    return Err("choose one canonical table directory".into());
                }
            }
            "--midnight-live" | "--midnight-tape" | "--midnight-fast" | "--hirom-4m" | "--exhirom-6m" | "--picture-letters" | "--postcard-harbor" | "--vanishing-act" | "--stage-trial" | "--museum" | "--museum-hdma" | "--turtle" | "--low-water" | "--intermission" => {
                museum_hdma = arg == "--museum-hdma";
                let profile = match arg.as_str() {
                    "--hirom-4m" => sfc::BoardProfile::HiRom4M,
                    "--exhirom-6m" => sfc::BoardProfile::ExHiRom6M,
                    "--museum" | "--museum-hdma" => sfc::BoardProfile::Museum,
                    "--intermission" => sfc::BoardProfile::Intermission,
                    "--low-water" => sfc::BoardProfile::LowWater,
                    "--turtle" => sfc::BoardProfile::Turtle,
                    "--picture-letters" => sfc::BoardProfile::PictureLetters,
                    "--postcard-harbor" => sfc::BoardProfile::PostcardHarbor,
                    "--vanishing-act" => sfc::BoardProfile::VanishingAct,
                    "--stage-trial" => sfc::BoardProfile::StageTrial,
                    "--midnight-fast" => sfc::BoardProfile::Midnight(sfc::MidnightBoard::FastLive),
                    "--midnight-live" => sfc::BoardProfile::Midnight(sfc::MidnightBoard::Live),
                    _ => sfc::BoardProfile::Midnight(sfc::MidnightBoard::Tape),
                };
                if board.replace(profile).is_some() {
                    return Err("choose one cartridge board profile".into());
                }
            }
            flag if flag.starts_with('-') => return Err(format!("unknown rom-check option {flag}")),
            file => {
                if path.replace(Path::new(file)).is_some() {
                    return Err("rom-check accepts one image".into());
                }
            }
        }
    }
    let path = path.ok_or("rom-check needs a .sfc path")?;
    let bytes = read_capped(path, sfc::MAX_ROM)?;
    let report = sfc::inspect(&bytes)?;
    // Accept a new cartridge with the old option while retaining strict title checks.
    if matches!(board, Some(sfc::BoardProfile::PictureLetters))
        && bytes.get(sfc::LOROM_HEADER..sfc::LOROM_HEADER + 21) == Some(b"POSTCARD HARBOR      ")
    {
        board = Some(sfc::BoardProfile::PostcardHarbor);
    }
    let board_evidence = board.map(|profile| profile.verify(&bytes)).transpose()?;
    let mut notes = sfc::preflight(&bytes)?;
    if let Some(dir) = tables {
        let evidence = layout::from_tables(dir)?.verify_cartridge(&bytes, report.fastrom)?;
        notes.retain(|note| !note.starts_with("weight column bank boundaries"));
        notes.push(evidence);
    }
    if let Some(evidence) = board_evidence {
        if !matches!(
            board,
            Some(sfc::BoardProfile::Midnight(_) | sfc::BoardProfile::HiRom4M | sfc::BoardProfile::ExHiRom6M)
        ) {
            notes.retain(|note| !note.starts_with("game save allocation"));
        }
        notes.push(evidence);
    }
    if museum_hdma {
        notes.retain(|note| !note.starts_with("HDMA tables are not checked"));
        notes.push(museum_hdma::verify(&bytes)?);
        notes.push("Other HDMA channels and runtime reconfiguration remain unchecked.".into());
    }
    let mut detail = format_report(&report, path);
    for note in notes {
        detail.push('\n');
        detail.push_str(&note);
    }
    finish("rom-check", json, Ok(detail))
}

fn cmd_convert(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let out = flag_path(args, "--out").unwrap_or_else(|| repo.join("tables"));
    let allow = args.iter().any(|a| a == "--allow-custom-hashes");
    let dry = args.iter().any(|a| a == "--dry-run");
    let summary = convert::convert_stock(&model, &tok, &out, allow, dry)?;
    finish(
        "convert",
        json,
        Ok(format!(
            "canonical-v1 model {} tok {} frob mean {:.6} max {:.6} manifest {}\n{}",
            summary.model_sha256,
            summary.tok_sha256,
            summary.frob_mean,
            summary.frob_max,
            summary.manifest_sha256,
            if dry {
                "dry run, no files written".to_string()
            } else {
                format!("wrote {}", out.display())
            }
        )),
    )
}

fn cmd_t3(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let tables = flag_path(args, "--tables").unwrap_or_else(|| repo.join("tables"));
    let steps = flag_value(args, "--steps")
        .unwrap_or_else(|| "48".to_string())
        .parse::<usize>()
        .map_err(|_| "steps must be an integer".to_string())?;
    if steps == 0 || steps > ref_model::MAX_POS {
        return Err(format!("steps must be 1 to {}", ref_model::MAX_POS));
    }
    let inputs = scratch::Scratch::new("t3-inputs")?;
    let (model, tok) = convert::snapshot_pinned(&model, &tok, inputs.path())?;
    let report = ref_model::run_t3_fidelity_suite(&model, &tok, &tables, steps)?;
    let pct = (report.top1_matches as f64) * 100.0 / (report.positions as f64);
    let top1_ci = report
        .top1_ci
        .map(|r| format!(" Wilson 95% [{:.2}%, {:.2}%]", r.lo * 100.0, r.hi * 100.0))
        .unwrap_or_default();
    let kl_ci = report
        .kl_mean_ci
        .map(|r| format!(" [{:.6}, {:.6}] ({} prompts)", r.lo, r.hi, report.prompts))
        .unwrap_or_default();
    finish(
        "t3",
        json,
        Ok(format!(
            "T3 passed: top-1 {}/{} ({pct:.2}%){top1_ci} KL mean {:.6}{kl_ci} max {:.6} logit diff {:.4} residual sat {} other sat {} (all prompts); RMSNorm output clamps {} (named row, docs/math.md)",
            report.top1_matches,
            report.positions,
            report.kl_mean,
            report.kl_max,
            report.max_logit_diff,
            report.residual_sat,
            report.other_sat,
            report.norm_sat
        )),
    )
}

fn cmd_fixup(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let report = fixup::measure(&model, &tok)?;
    finish("fixup", json, Ok(fixup::format_report(&report)))
}

fn cmd_prefill(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let report = prefill::measure(&model, &tok)?;
    finish("prefill", json, Ok(prefill::format_report(&report)))
}

fn cmd_tools(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    if args.iter().any(|a| a == "--station-holdout") {
        let expected = flag_value(args, "--model-sha256").unwrap_or_else(|| sfc::EXPECTED_MODEL_SHA256.into());
        return finish("tools", json, tools::station_holdout(&model, &tok, &expected));
    }
    let receipt = tools::measure(&model, &tok)?;
    finish("tools", json, Ok(tools::format_receipt(&receipt)))
}

fn cmd_prefix(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let receipt = prefix::measure(&model, &tok)?;
    finish("prefix", json, Ok(prefix::format_receipt(&receipt)))
}

fn cmd_stress(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let receipt = stress::measure(&model, &tok)?;
    finish("stress", json, Ok(stress::format_receipt(&receipt)))
}

fn cmd_agent(repo: &Path, args: &[String], json: bool) -> Result<(), String> {
    let model = flag_path(args, "--model").unwrap_or_else(|| repo.join("models/stories260K.bin"));
    let tok = flag_path(args, "--tokenizer").unwrap_or_else(|| repo.join("models/tok512.bin"));
    let receipt = tools::measure_loop(&model, &tok)?;
    finish("agent", json, Ok(receipt))
}

fn cmd_all(repo: &Path, json: bool) -> Result<(), String> {
    let audit = audit::audit_repo(repo)?;
    let out = repo.join("build/blank.sfc");
    let report = rombuild::build_blank(repo, &out, true, false)?;
    let built = format_report(&report, &out);
    let mac = macbench::check(repo)?;
    let kernels = t0::check(repo)?;
    let lifecycle = lifecycle::check(repo,None)?;
    let rope = mathbench::rope_study()?;
    let phrase = phrase::check(repo,None)?;
    let context = context::check()?;
    let tools_rule = tools::check()?;
    let prefix_rule = prefix::check()?;
    let stress_rule = stress::check()?;
    let agent_rule = agent::check()?;
    let agent_loop = agentbench::check(repo)?;
    let pad_screen = padbench::check(repo)?;
    let hygiene = hygiene::run_hygiene(repo)?;
    finish(
        "all",
        json,
        Ok(format!(
            "{audit}\n{built}\n{mac}\n{kernels}\n{lifecycle}\n{phrase}\n{rope}\n{context}\n{tools_rule}\n{prefix_rule}\n{stress_rule}\n{agent_rule}\n{agent_loop}\n{pad_screen}\n{hygiene}"
        )),
    )
}

fn format_report(report: &SfcReport, path: &Path) -> String {
    let map_tag = if report.map == sfc::RomMap::Lo {
        String::new()
    } else {
        format!(" {}", report.map.name())
    };
    format!(
        "{}: title \"{}\" map ${:02X}{} {} {} bytes checksum ${:04X} reset ${:04X}",
        path.display(),
        report.title.escape_debug(),
        report.map_mode,
        map_tag,
        if report.fastrom { "FastROM" } else { "SlowROM" },
        report.bytes,
        report.checksum,
        report.reset
    )
}

fn output_line(line: std::fmt::Arguments<'_>) -> Result<(), String> {
    use std::io::Write;
    match writeln!(std::io::stdout().lock(), "{line}") {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(format!("write standard output: {err}")),
    }
}

fn finish(verb: &str, json: bool, result: Result<String, String>) -> Result<(), String> {
    if json {
        let detail = match &result { Ok(s) | Err(s) => s };
        output_line(format_args!(
            "{{\"ok\":{},\"verb\":\"{}\",\"detail\":\"{}\"}}",
            result.is_ok(), verb, json_escape(detail)
        ))?;
    } else if let Ok(detail) = &result {
        output_line(format_args!("{detail}"))?;
    }
    result.map(|_| ())
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// The argument after `name`. Another flag is never taken as its value, so
/// `--out --force` is a missing output rather than a file named `--force`.
fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .filter(|v| !v.starts_with("--"))
        .cloned()
}

fn flag_path(args: &[String], name: &str) -> Option<PathBuf> {
    flag_value(args, name).map(PathBuf::from)
}

fn repo_flag(args: &[String]) -> Result<PathBuf, String> {
    if let Some(p) = flag_path(args, "--repo-root") {
        return p.plain_canonicalize().map_err(|e| format!("repo root: {e}"));
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .plain_canonicalize()
        .map_err(|e| format!("repo root: {e}"))
}

fn read_capped(path: &Path, cap: usize) -> Result<Vec<u8>, String> {
    sfc::read_capped(path, cap)
}

fn print_help() -> Result<(), String> {
    output_line(format_args!(
        "tokens4snes-cli 0.1.0 - offline Rust developer CLI for Tokens4SNES

USAGE:
  tokens4snes-cli <VERB> [OPTIONS]

VERBS:
  doctor    [--model <path>] [--tokenizer <path>] [--allow-custom-hashes] [--json]
            Check ca65 and ld65. With --model and --tokenizer, check the pinned SHA-256.
  ci        fetch [--cc65-dir <dir>] [--snes9x <path>] [--mesen-s <path>] [--jobs N]
            receipts [--check-git-freshness]
            host [--with-cargo]
            snes9x --core <snes9x.so> [--jobs N] [--policy <decisions>]
            mesen-s --core <mesen-s.so> [--jobs N] [--policy <decisions>]
            local [--snes9x <snes9x.so>] [--mesen-s <mesen-s.so>] [--jobs N] [--skip-cargo]
            gallery-snes9x --core <snes9x.so> [--scene <name>]
            gallery-mesen --core <mesen-s.so> [--diagnostic-dir <dir>]
            Run the pinned CI stages and per-check timing summaries in Rust, locally or in GitHub Actions.
  audit     --native-names [--core <libretro.so>] Compare the native ASCII filename check with Rust.
  audit     Assemble tools/audit/auditor.s and scan src/ for rules R1-R6,
            including the planted self-test. A source file past 2 MiB is rejected.
            A symlink is rejected and not followed. A fifo, socket, or device
            is rejected and not opened. An .include that contains .. or starts
            with / is rejected. An unquoted .include or .incbin is rejected,
            and so is a path that contains a backslash. .autoimport,
            .forceimport, and .macpack are rejected along with .import and
            .importzp. A coprocessor address is still rejected when it is
            written with a leading zero, an underscore, or a literal
            expression. A character constant is a literal. A same-file
            .define, equate, or .set of a literal is folded, including one
            step through a known name. A name assigned again, or .undef, is
            rejected. A .charmap applies from that line on. A same-directory
            quoted include is folded in source order. A .repeat index is tried
            when the count is a literal up to 4096. A wider count that uses
            the index is rejected. A .macro, .mac, or parenthesized .define
            argument is substituted from the call. .ident of a literal name,
            .concat, or .sprintf is folded. A sprintf field wider than 64 is
            rejected. A comparison, .and, .or, .xor, &&, ||, or .not is folded.
            .hiword and .loword fold. .defined and .def are 1 after the
            symbol's line, and a label on that line counts. .const is 1 for
            a constant. .sizeof of an earlier .byte, .byt, .word, .dbyt, or
            .res is that many bytes. A struct's size is the sum of its fields.
            A union's size is the widest field. .org changes the offset and
            not the size. .tag uses that size. A field's .sizeof is the
            field's width. .blank and .tcount fold.
            .strlen is the byte count of one string. .strat is the byte at
            an index, read through the current .charmap. .left, .right, and
            .mid fold when the slice is one constant. .definedmacro is 1
            after .endmacro or .endmac, and 0 after .delmacro. A .macro line
            in a body is text. .if, .else, .elseif, and .repeat decide
            whether the macro is defined. .match compares token types.
            .xmatch also compares values, after .concat, .ident, or .left
            splices. .max and .min fold two constants. .string is the decimal
            of a constant, or the spelling of one name. A name with a letter
            is rejected inside .xmatch and .strat.
            .ismnemonic and .ismnem are 1 when the name is a mnemonic for the
            CPU selected so far. This ca65 reports .ismnemonic(adc) as 0.
            .p816 and .setcpu \"65816\" select the 65816 set. A macro that
            changes the CPU is applied as the body is scanned.
            .referenced and .ref are 1 after a use of that symbol. A label,
            the left side of an equate, .defined, .sizeof, .ifdef, and the
            check itself are not uses. .ifconst, .ifnconst, .export,
            .constructor, .destructor, and .interruptor are uses. A macro
            body counts when it is scanned. A dead .if or .repeat does not.
            .asize and .isize are 8 or 16. .a8, .a16, .i8, and .i16 set
            them in 65816 mode. .smart makes rep and sep do the same.
            Bit 5 is the accumulator and bit 4 is the index. A 6502 line
            reads 8 and keeps the 65816 width. An uncertain arm rejects a
            width it could change. A .byte, .byt, .word, .addr, .dbyt,
            .faraddr, .dword, or .res is read as 65816 code. Leading
            one-byte opcodes are skipped, and the next instruction is the
            one that is judged. An absolute or long operand in the window
            is rejected. A relocatable byte inside that operand is rejected.
            The instruction may finish on the next data line or .res. A
            later instruction in the same bytes is not read. A long address
            uses all 24 bits. A long address whose bank byte is a concrete
            non-zero value is outside the window.
            $7E3000 is a different bank.
  previews [--write]  Check or rebuild integer-scale GitHub screenshots.
  showcase [--force]  Render fixed, left and right host views of Rune in build/showcase.
  region-check --core <path>  Replay authored Cape Orion in EN/JA on JP, US and PAL profiles.
  hygiene   Reject tracked weights, ROM images, Python, em dashes, en dashes,
            emoji, cancel-in-progress, and self-hosted runners. YAML true
            values count, including yes, on, and y, with or without a space.
            Names are raw
            git paths, so a newline in a name cannot hide a file. A trailing
            space or dot cannot hide the suffix either. A text file
            past 2 MiB is rejected. A text symlink is rejected and not followed.
            A text fifo is rejected and not opened.
  build     --target terminal [--count 6..256] [--fastrom] [--dry] [--out <file.sfc>] [--force] [--dry-run]
  build     --target chat [--model <chat-v1.bin>] [--model-sha256 <candidate>] [--count 18..256] [--quick | --cast] [--slowrom] [--out <file.sfc>]
  chat-check --core <libretro.so> [--model <chat-v1.bin>] [--model-sha256 <candidate>] [--count 18..256] [--quick [--prefix-miss]] [--request <letters and spaces>] [--slowrom] [--capture <file.png>]
  chat-eval [--probes <chat-pad.tsv>] [--core <libretro.so>] [--model <chat-v1.bin>] [--model-sha256 <candidate>] [--count 18..256] [--quick] [--slowrom] [--show]
  pilot-panel --arm authored|stock|chat|pilot|small|large [--model <pinned.bin>] [--core <libretro.so>]
  quick-check --core <libretro.so> [--model <chat-v1.bin>] [--model-sha256 <candidate>] [--count 40..256] [--slowrom] [--card-probes <tsv> | --request <letters and spaces> [--capture <file.png>]]
  cast-check --core <libretro.so> [--model <chat-v1.bin>] [--model-sha256 <candidate>] [--count 40..256] [--slowrom] [--capture <file.png>]
  build     --target picture --prompt <text> [--prints <training.txt>] [--ordered-features] [--turntable] [--out <file.sfc>] [--force]
  build     --target vanishing-act [--volunteer learned|attentive|distracted] [--out <file.sfc>] [--force]
  stage-trial --core <libretro.so> --policy <32 decisions from decide stage> [--out <file.sfc>]
  build     --target action-desk|good-measure|museum|notice-board|signal-voice|station-sound|voice-workshop [--out <file.sfc>] [--force] [--dry-run]
  build     --target fragment-card [--fastrom] [--out <file.sfc>] [--force] [--dry-run]
  build     --target afterimage-sessions [--out <file.sfc>] [--force] [--dry-run]
  build     --target night-bus [--out <file.sfc>] [--force] [--dry-run]
  night-bus-check --core <libretro.so> [--out-dir <dir>]
  afterimage-check --core <libretro.so> [--capture <room.png>] [--wav <take.wav>] [--late-wav <late.wav>]
                   [--glass-capture <glass.png>] [--glass-wav <full.wav>] [--quiz-capture <win.png>]
  build     --target pulse-deck [--echo | --jam] [--out <file.sfc>] [--force] [--dry-run]
  pulse-check --core <libretro.so> [--echo | --jam] [--capture <deck.png>] [--wav <performance.wav>]
  build     --target scene-composer [--finishes] [--out <file.sfc>] [--force] [--dry-run]
  composer-check --core <libretro.so> [--caption <0-7>] [--frames <dir>] [--sequence <dir>]
  color-math-check --core <libretro.so> [--all] [--frames <dir>]
  build     --target parlor-sketch [--out <file.sfc>] [--force] [--dry-run]
  build     --target woodshed|singing-telegram|jackdaw|riposte|lantern-quiz|copy-desk|harbor-almanac|morning-ferry|night-school|fair-copy|night-line|sealed-storybook|bindery [--exhirom] [--out <file.sfc>] [--force]
  build     --target agent-studio|midnight-desk|signal-watch|bell-below|idea-machine [--out <file.sfc>] [--force]
  build     --target intermission-club [--model-on|--fixture-model [--long-set]] [--out <file.sfc>] [--force]
  build     --target good-measure [--composition] [--out <file.sfc>] [--force]
  build     --target comet-dispatch [--model-on] [--out <file.sfc>] [--force] [--dry-run]
  build     --target midnight [--language en|ja] [--model-on [--fastrom] [--cutoffs both|probability|gap|neither]] [--out <file.sfc>] [--force] [--dry-run]
  build     --target blank [--out <file.sfc>] [--force] [--dry-run] [--json]
            Assemble the blank SlowROM LoROM and patch its checksum.
  build     --target turtle [--model-on | --fixture-model] [--out <file.sfc>]
  rom-check <file.sfc> [--packed-tables <dir>] [--hirom-4m | --exhirom-6m | --midnight-live | --midnight-fast | --midnight-tape | --postcard-harbor | --picture-letters | --vanishing-act | --stage-trial | --museum | --museum-hdma | --turtle | --low-water | --intermission] [--json]
            Check LoROM, HiROM (up to 4 MiB), or ExHiROM (up to 6 MiB, D24) geometry, header, checksum, and the SEI/CLC/XCE reset.
            The fourth byte must be CLD.
            The stock map byte is $20 or $30. A low nibble of 0 is not enough.
            The stock chipset byte is $00, $01, or $02. A coprocessor chipset is rejected.
            The stock destination byte is $00 or $01.
            Also reject a FastROM bit whose first 96 reset bytes lack a MEMSEL
            store followed by a transfer to high-bank LoROM code. Header and vector
            aliases cannot qualify. The store counts when the previous
            instruction is LDA # with bit 0 set. The last straight-line write
            to $420D is the one that counts. Those bytes count only as
            instructions. A JML ends that path. So do JMP, BRA, BRL, a
            conditional branch, RTS, RTL, BRK, COP, STP, and an indirect jump.
            The flags are not tracked, and the target is not followed. A JSL returns,
            so the walk continues. An RTI opcode ends that path too. An operand that looks
            like STA $420D or like JML does not count. Bytes later in the
            image do not count.
            Also reject a RAM chipset whose size byte is 0, and an NMI absolute store
            to the multiplier latch, including STZ absolute and STA long,X into
            I/O mirrors. Either byte of a wide write can hit a latch. Read-modify-write of that latch (INC, DEC, ASL, LSR, ROL,
            ROR, TSB, TRB), absolute or direct page, is rejected too. A direct-page
            store in that NMI is read as if D is $2100. A $40 ends that path only
            when it is the opcode. A branch in the window is followed. An
            unconditional branch skips the bytes it jumps over. A conditional
            branch is read both ways. A call or an indirect jump is rejected.
            A one-byte opcode at the last byte of the image is still classified.
            The read stops at 8 MiB. A directory or fifo is rejected and not opened.
            Use --packed-tables to compare the finished model ranges.
            Dynamic HDMA and general save allocation require separate evidence.
  mac-check --row-costs --core <libretro.so> [--fixture-model]
  mac-check --bus-split --core <libretro.so> [--fixture-model]
            Compare four code and weight bus placements on identical packed rows.
  mac-check Assemble the no-model matrix bench and run it on the Rust 65816
            core. Rows must match the integer dot product. Clock totals are
            the host bus model, not a seconds-per-token figure.
  ternary-bench  Verify native T3/T4 and ROM Q2 projections at widths 64/192
            with H/V receipts on Snes9x and Mesen-S (local libretro cores).
  t0        Assemble the no-model kernel benches and run them on the Rust 65816
            core. CRC-16, LFSR-16, signed argmax, division, multiply, shifts,
            softmax, SwiGLU, RoPE, RMSNorm, the short-row sampler, a synthetic
            BPE tokenizer, and a 512-logit sampler scan must match the integer
            reference. The scan walks every logit. The kept top-k list is at most 8.
            The packed T3 and T4 row diagnostic uses prebuilt tables.
            A short-row rescale after the textbook PPU dot must match too.
            Rows are at most 4. One attention head at positions 1, 50, and 255
            must match too. This does not choose the packed-ROM multiply form
            or a ROM bank map.
  layout    --sliced --core <libretro.so> [--fixture-model]
  layout    [--model <path>] [--tokenizer <path>] [--json]
            Dry-run a compact bank map and compare every payload with canonical-v1.
  pad-live  Verify auto-joypad transitions on the rendered screen with local emulators.
  tokenize --text <prompt> [--tokenizer <path>] [--no-bos] [--eos] [--emu] [--json]
  sequence --cache-traffic [--paired-placement [--emu]] [--cutoffs both|probability|gap|neither] [--json]
            Compare packed cache reads and full layer outputs at positions 1, 50 and 255.
  sequence [--dry] [--mapping slow|fast] [--scene-prefix cold|dma] [--prompt <text> | --live-pad | --cancel-pad | --starter-pad | --phrase-pad] [--count 2..256] [--model <path>] [--tokenizer <path>] [--emu] [--json]
            Generate greedy tokens and compare the resident cache. --live-pad verifies two
            real controller sequences with the on-cartridge tokenizer (6 to 256 positions).
  snes9x-check --core <libretro.so> [--json]
  mesen-s-check --core <libretro.so> [--json]
            Cold boot the title, reject a swapped title and verify scalar kernel outputs.
  picture-codebook [--shape-palettes] [--out <preview.sfc>] [--core <libretro.so>] [--capture <preview.png>] [--force]   Fit native 4bpp patches and measure held-out reconstruction.
  voice-pronounce --core <libretro.so> [--capture <new.wav>] [--screenshot <new.png>] [--auditions <new-directory> [--audition-order 1..4]]
  voice-score --kit <auditions-directory> --responses <completed.tsv>
            Replay the interactive pronunciation workshop.
  voice-compose   --core <libretro.so> [--out <new.sfc>] [--capture <new.wav>] [--screenshot <new.png>]
  voice-duration  --listen (--labels <JSUT BASIC5000 lab directory> | --fixture) [--out <new.sfc>] [--core <libretro.so>]
  voice-duration  --labels <JSUT BASIC5000 lab directory> [--core <libretro.so>]
  voice-study     --pcm <mono.s16le> --rate <8000|12000|16000> [--core <libretro.so> [--capture <new.wav>]]
                  Measure a speech clip in native filter-zero BRR blocks.
  picture-study   [--prints <training.txt> --held-out <evaluation.txt>] [--ordered-features] Compare held-out original prints against retrieval and paper controls.
  watch-check --target turtle|good-measure --core <libretro.so> --fields <600..20000000> [--json]
  lesson-order [--full] [--rows] [--core <libretro.so>] [--json]
  learner-receipt --build <new.sfc> | --rom <bench.sfc> --sram <copy.srm>
  console-bench --suite dialogue|inference|picture|comet|measure|turtle|stage|stage-policies|mac-nmi|radio-stack|radio-phases|radio-prefix|voice|actions|controller|saves|audio [--core <libretro.so>] [--json]
  student-refine [--per-channel | --fact-contrast | --answer-rows] [--pause-after <1..23> | --keep-trial] [--resume <state>] --out <candidate.bin> [--model <parent> --model-sha256 <hash>]
  student-train (--eight-rows | --warmup <file> | --scenes <file>) [--sha256 <digest>] --out <trial.bin|pause.t4state> [--updates <1..1000>] [--pause-after <step>] [--resume <state.t4state>]
  student-gradient [--json]  Check the stock training loss and tied vocabulary gradient.
  student-warmup --input <shard> --revision <dataset-commit> --sha256 <shard-hash> --out <path> [--json]
      Prepare complete TinyStories training records for a 64-token stock student.
  radio-study [--prompt <text>] [--tokens 1..32] [--model <path>] [--tokenizer <path>] [--json]
  console-bench --suite dialogue [--cases <pairs.tsv>] [--model <checkpoint.bin> --model-sha256 <digest>]
  console-bench --suite picture --turntable --core <libretro.so> [--turn-capture <file.png>]
  console-bench --suite stage-policies --core <libretro.so> [--playset <fresh-directory>]
  console-bench --suite turtle --model-on|--fixture-model --core <libretro.so>
  console-bench --suite turtle --core <libretro.so> [--capture <spring.png>] [--return-capture <autumn.png>] [--dive-capture <wide.png>] [--close-capture <near.png>] [--wav <walk.wav>]
  console-bench --suite intermission --core <libretro.so> [--capture <matinee.png>] [--late-capture <cabaret.png>] [--wav <set.wav>] [--late-wav <cabaret.wav>]
  console-bench --suite intermission --model-on|--fixture-model --core <libretro.so> [--long-set] [--capture <matinee.png>] [--late-capture <cabaret.png>] [--auditions <new-dir> [--audition-order <1..6>]]
            Add --wait-capture <wait.png> with --long-set to capture four completed pieces.
  console-bench --suite measure --composition --core <libretro.so> [--capture <frame.png>] [--wav <answer.wav>] [--space-wav <space.wav>]
  console-bench --suite measure --core <libretro.so> [--capture <studio.png>] [--yard-capture <yard.png>] [--rest-capture <rest.png>] [--wav <session.wav>]
  console-bench --suite comet --core <libretro.so> [--model-on|--fixture-model] [--capture <new.png>]
  museum-check --core <libretro.so> [--model-on] [--capture <new.png>] [--turn-capture <new.png>]
  midnight-receipt --rom <live.sfc> --sram <copy.srm> [--language en|ja] [--fastrom]
  midnight-check [--language en|ja] [--model-on [--fastrom] [--cutoffs both|probability|gap|neither]] [--core <libretro.so>] [--capture <file.png|file.ppm>] [--json]
  sound-check --core <libretro.so> [--capture <file.wav>]
  build --target action-desk [--station-policy indexed|full|authored]
  screens --core <libretro.so> --rom <file.sfc> --shots F1,F2 [--press F:a+b/hold,...] [--out-dir <dir>]
            Save PNG frames at chosen fields of a scripted controller replay.
  ci host | snes9x --core <libretro.so> | mesen --core <libretro.so> | receipts [--check-git-freshness]
  ci gallery-mesen --core <libretro.so> [--diagnostic-dir <new-dir>]
  ci gallery-snes9x --core <libretro.so>
  model check <manifest.t4s> | emit-asm <manifest.t4s> --out <file.inc> [--force]
  pack <manifest.t4s> --board lorom256|hirom4m|exhirom6m --out <rom.sfc> [--receipt <file>] [--allow-research] [--force]
  pkg-check --core <libretro.so>
  preflight-check | cpu-audit-check | rights-check
  rom-digests [--verb <check-verb>] [--check-docs]
            Print the SHA-256 prefix of each cartridge a check verb builds, without a core.
            --check-docs fails when a ROM digest quoted beside a verb in docs/verification.md is stale.
  model-card [--profile bell-below-v1|idea-critic-v1|harbor-3.5m-pre1] [--out <file>] [--rights-out <file>] [--force]
  publish-dryrun [--profile bell-below-v1|idea-critic-v1] [--out <new-dir>]
  save export <battery.srm> <new-directory>
  save import <backup.t4s> <new.srm>
  save-slots export <battery.srm> <new-directory> | import <backup.t4s|portable.srm> <new.srm>
  save-slots-check --core <libretro.so>
  song-listen-pack --out <new-dir> [--seed 0xace1]
  boards-check | paired-kv-check | recurrent-check | planner-cart-check | shape-dsl-check | composer-critic-check | speech-fe-check | parlor-check | woodshed-check | song-writer-check | telegram-check | jackdaw-check | riposte-check | studio-check | lantern-quiz-check | copy-desk-check | harbor-almanac-check | midnight-desk-check | morning-ferry-check | night-school-check | fair-copy-check | night-line-check | sealed-storybook-check | wait-companion-check | signal-watch-check | bell-below-check | route-finder-check | idea-machine-check | bindery-check --core <libretro.so>
  build --target low-water [--out <file.sfc>] [--force]
  low-water-check --core <libretro.so> [--capture <new.png>]
  morning-ferry-check --core <libretro.so> [--capture <new.png>]
  route-finder --core <libretro.so> [--target notice|notice-edited|midnight|morning-ferry | --rom <game.sfc> --manifest <route.txt>]
               [--movie-out <new.tas> | --replay <movie.tas>]
  playtest-check [--out-dir <dir>] [--authored-only] [--extended] [--core <libretro.so>]
  playtest-kit [--out-dir <dir>] [--authored-only] [--extended] [--force]
            Build and check playable cartridges for a hardware playtest (42 LoROM
            editions by default; add --extended for all 62 cartridges including
            Waves 14-19 LoROM and 4 MiB HiROM builds).
  terminal-decode-check --core <libretro.so> [--fastrom] [--dry] [--capture <editor.png>]
  context-ring-check --core <libretro.so>
  ferry-post [--long-reply | --night-crossing] [--out <game.sfc>] [--force] [--dry-run]
  ferry-check [--long-reply] --core <libretro.so> [--capture <dock.png>]
  ferry-check --night-crossing --core <libretro.so> [--capture <pier.png>] [--finale <dance.png>] [--moon-capture <post.png>] [--moon-wav <dance.wav>] [--wav <call.wav>]
  saved-replay-check --core <libretro.so>
  station-head-check --core <libretro.so>
            Compare closed station rows with the full classifier on stock FastROM.
  action-desk-check [--station-policy indexed|full|authored] --core <libretro.so> [--capture <file.png|file.ppm>]
  phrase-replay --core <libretro.so> [--prompt <text>]
  phrase-check [--core <libretro.so>]
  phrase-study [--core <libretro.so>] [--model <path>] [--tokenizer <path>]
  tile-spans --setup <clocks> --cell <clocks> --dirty <sorted cells in one row>
  game-maker lineage --library <sibling examples directory> --out <new plan directory>
  game-maker lineage --source <sibling game directory> --out <new plan file>
  game-maker scaffold --project <new-directory> [--genre notice-board|signal-watch] [--with-pin]
  game-maker new (--from-idea <IP1-...> | --from-save <novel.srm>) --project <new-directory>
  game-maker self-test --core <libretro.so>
  game-maker play --rom <notice.sfc> --core <libretro.so> [--goal return-kettle | read-lamp | kettle-rumor | lamp-rumor | fold-rumor | keep-pin | fold-pin]
  game-maker verify --project <directory> --core <libretro.so> --out <new-directory> [--model-on | --fixture-model] [--repo-root <runtime-checkout>]
  notice-check [--model-on|--fixture-model] --core <libretro.so> [--capture <file.png|file.ppm>] [--json]
            Check the village postings, evidence, ending and original room pixels.
  lifecycle [--core <libretro.so> [--capture <new.png>]] [--json]
            Run the shared ABI fixture at two WRAM direct pages.
  eval-int --corpus <trainer-dir> --model <path> --model-sha256 <hex> [--rounding single|legacy] [--fraction-bits 11,11,11] [--seq 256] [--offset-docs N] [--eval-docs N] [--threads 1] [--loss-on replies] [--json]
            --residual-stats reports overflow by layer. --residual-guard also rescales on overflow down to Q5.
  probe-cart --model <path> --model-sha256 <hex> [--probes <tsv>] [--index 0] [--tokens 4]
  quick-study --out <dialogs.txt> | --native-prompts <examples.tsv> | --model <path> --model-sha256 <hex> [--show]
            Stock shape, single-round int8, at most 16 prompt IDs. Requires Snes9x and Mesen-S.
  tool-rules --probes <typed.tsv> [--show]  Score closed grammar without a model.
  tool-slots --probes <typed.tsv> [--show]  Compare explicit slot binding with the rules control.
  tool-intent fit --corpus <traces> --seed N --out <router> [--ranged] [--varied]
  tool-intent check --corpus <traces> --seed N --model <router> --model-sha256 <hex> --probes <typed.tsv> [--ranged] [--varied] [--show] [--core <libretro>]
  tool-intent ask --model <router> --model-sha256 <hex> --request <text>  Inspect a proposal without dispatch.
  probe-int [--probes <tsv>] --model <path> --model-sha256 <hex> [--show]
            With --typed-tools, supply a seven-column development file via --probes.
  heldout-int --conversations <eligible-export> --model <path> --model-sha256 <hex> [--case-tsv | --show]
            Both use greedy int8 on the host. Options include --rounding single|legacy,
            --fraction-bits R,G,A, --residual-guard, --tokens 1..256, --positions 1..256, --limit N,
            --offset N and --tokenizer <tok512>. Use --case-tsv without --json.
  eval --corpus <path> [--model <path> --model-sha256 <hex>] [--stock-context] [--candidate-float <path> --candidate-sha256 <hex> | --tiny1m <pinned-model.bin> [--raw-stories] | --samplers] [--window full|60|64|108|112|140|144|202|206|252|256] [--sinks 0|4] [--json]
            Score the 300 frozen validation excerpts with float and integer arithmetic.
  eval-ablation --corpus <path> [--model <path> --model-sha256 <hex>] [--tokenizer <path>] [--stock-context] [--sealed-manifest <tsv>] [--json]
            Step float -> int8 weights -> legacy int8 acts -> single-round int8 acts -> full cartridge rule with matched denominators and 95% intervals.
  mass-study [--prompt <text> | --corpus <validation-file> | --facts] [--model <path>] [--tokenizer <path>] [--json]
            Measure attention mass and compare two host arithmetic controls on pinned inputs.
  qwen-tokenizer --input <directory> [--text <text>] [--corpus <validation-file> [--weight-only | --packed-kv | --sweep] | --long-context <validation-file>] [--json]
            Check the pinned BPE and a 300-excerpt float evaluation against upstream.
  qwen-forward --input <directory-with-pinned-hf-files> [--json]
            Compare the incremental host forward pass with independent full-prefix logits.
  qwen-fit --input <directory-with-pinned-hf-files> [--json]
            Check tied matrix, bias and bank-local context fit for the pinned Qwen2 candidate.
  rope-study [--json]
            Check the exact three-product rotation on the converter Q14 tables.
  index-read [--json]
            Compare same-page and crossing indexed WRAM reads in two emulators.
  paired-heads [--json]  Compare serial and paired stock attention on the host.
  attention-replay [--cutoffs both|probability|gap|neither] [--model <path>] [--tokenizer <path>] [--emu] [--json]
            Compare eight heads over resident checkpoint records at 1, 50 and 255.
  first-token [--model <path>] [--tokenizer <path>] [--bus-audit] [--tools-only] [--emu] [--json]
            Compare five BOS cache records and either the full classifier or five tool rows.
  projection [--model <path>] [--tokenizer <path>] [--emu] [--timing] [--display] [--banked] [--scaled] [--from-token] [--direct-page ppu|wram] [--caller-state] [--kernel textbook|word|chain] [--phase N] [--position P] [--json]
            Check layer-zero Wq and W2 raw sums at the selected position in both LoROM builds.
  convert   [--model <path>] [--tokenizer <path>] [--out <dir>] [--dry-run]
            [--allow-custom-hashes] [--json]
            Write canonical-v1 signed int8 tables. This does not choose a ROM
            bank map. Defaults read models/stories260K.bin and models/tok512.bin
            and write tables/.
  t3        [--model <path>] [--tokenizer <path>] [--tables <dir>] [--steps N]
            [--json]
            Integer-versus-float fidelity gate on the canonical tables.
            The gate is top-1 >= 92%, mean KL <= 0.05, max KL <= 0.50,
            residual saturation 0. Default steps is 48.
  fixup     [--model <path>] [--tokenizer <path>] [--json]
            Count signed-overflow fix-ups on the integer reference for the
            five receipt prompts (48 greedy steps) and one held-out paragraph.
            This does not choose the packed-ROM multiply form. It is not part
            of all. CI has no model file.
  turn-budget (--prompt <text> | --prompt-ids N) --reply-ids N [--shape stock|s1|s2]
            [--cached-ids N] [--call-ids N] [--result-ids N] [--tokenizer <path>] [--json]
            Count work through the last decision. Prompt IDs include BOS and the cached prefix.
            Zero reply IDs means a tool renders its answer. Only stock has bus estimates.
  prefill   [--model <path>] [--tokenizer <path>] [--json]
            Compare KV CRC and greedy token ids with the classifier skip on
            and off. Prompt tokens other than the last skip final RMSNorm and
            the classifier. Host wall time is the integer reference, not a
            console time. It is not part of all. CI has no model file.
  context   Check the lineage context policy: 4 sinks, a recent window at the
            original positions, and a two-slot token-id save. The save stores
            the model SHA-256 and the tokenizer SHA-256. No model file.
            This is not a console resume and not the flagship budget.
  tools     [--station-holdout] [--model <path> --model-sha256 <sha>] [--tokenizer <path>] [--json]
            --station-holdout freezes the lineage gap, then compares four
            policies on 200 labeled station decisions with the pinned checkpoint.
            Lineage receipt: 200 scripted points, first-token choice against
            full-phrase scoring. Host wall time is the integer reference, not
            a console time. It is not part of all. CI has no model file. The
            flagship mode and MODEL ON versus MODEL OFF are not in this receipt.
  prefix    [--model <path>] [--tokenizer <path>] [--json]
            Lineage KV prefix blob: three prefixes, 32 greedy tokens, KV CRC.
            Resume copies the blob and runs the last prefix token. Host wall
            time is the integer reference, not a console time. The blob is not
            a ROM bank. It is not part of all. CI has no model file. The model
            read stops at 2 MiB. A directory or fifo is rejected and not opened.
            The flagship size and the hardware match are not in this receipt.
  stress    [--model <path>] [--tokenizer <path>] [--json]
            256 teacher-forced positions, then cold fill, a resident prefix
            blob, and a token-id replay. Replay is not a warm hit. The save
            stores both SHA-256s and rejects a mismatch. Host wall time is
            the integer reference, not a console time. It is not part of all.
            CI has no model file. The model read stops at 2 MiB and the
            tokenizer read stops at 1 MiB. A directory or fifo is rejected and not opened.
            On-cart DRY is not in this receipt.
  agent     [--model <path>] [--tokenizer <path>] [--json]
            One step of the tool loop on five stations. A gap of half a nat
            keeps the first token. A smaller gap keeps the phrase. The
            observation is appended inside the 256 budget. Host integer
            reference, not a console time. It is not part of all. CI has no
            model file. Not a cartridge trace. The model-free loop on the
            65816 is inside all. That run is a cartridge trace of the script.
            It is not a model trace and not a console time.
  emu       Run the matrix bench and the blank ROM on installed libretro
            cores. Mesen-S and bsnes are the two lineages. The result table
            must match the host core. The blank ROM must show cream ink and
            a shadow on a blue field. The pad screen must show that field
            and ink, and a gold cursor. Its nametable must match the host on
            cores that publish system RAM. The pad ROM stores an H/V latch
            around the VRAM upload. A core that publishes RAM must return a counter.
            A zero read is not a latch and not a console time. That span is
            the upload, not the matrix bench, and not a seconds-per-token
            figure. The agent loop ROM stores an H/V latch around the first
            round of the first scripted case. A core that publishes RAM must
            return a counter, and its records must match the host. A zero
            read is not a latch and not a console time. That span is the
            script, not the five-station model round, and not a
            seconds-per-token figure. That picture is an emulator framebuffer,
            not a console photo. H/V clocks are the latch, not a console time.
            It is not part of all. CI builds pinned Snes9x and Mesen-S libretro
            cores and verifies them via `ci snes9x` and `ci mesen`.
  all       Run audit, build build/blank.sfc, mac-check, t0, context, the
            model-free tools rule, the model-free prefix rule, the model-free
            stress rule, the model-free agent rule, the same rule on the 65816,
            the scripted pad screen, and hygiene. convert, t3,
            fixup, prefill, the tools receipt, the prefix receipt, the stress
            receipt, the agent receipt, and emu stay separate.
            CI has no model file.

See README.md for playable cartridges and ROADMAP.md for the remaining waves.
Pass --repo-root <dir> when the checkout is not the default.
Pass --power-on zero|ones|random:SEED before or after any verb to fill
power-on memory for every emulator run. Snes9x fills WRAM, VRAM and ARAM
from SEED. Mesen-S uses its own random or all-ones option for WRAM, VRAM,
CGRAM, OAM and ARAM and does not take a seed.
--json prints one object and still uses the exit code."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escape_keeps_the_object_on_one_line() {
        assert_eq!(json_escape("a\"b\\c"), "a\\\"b\\\\c");
        assert_eq!(json_escape("x\ny\tz"), "x\\ny\\tz");
        let escaped = json_escape("\u{0001}");
        assert_eq!(escaped, "\\u0001");
        assert!(!escaped.chars().any(|c| (c as u32) < 0x20));
    }
}
