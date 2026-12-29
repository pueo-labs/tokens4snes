# Tokens4SNES

The stock cartridge runs the published `stories260K` transformer in int8 with original 65816 inference, verified token by token against a Rust integer reference. Host-only experiments can train and evaluate separate stock-fit student checkpoints. See [README.md](README.md) and [ROADMAP.md](ROADMAP.md). The stock 512 KiB diagnostic runs all five layers with a 256-position WRAM KV cache. Both stock mappings reproduce the full BOS replay in two independent emulators. The terminal tokenizes controller input with the pinned 512-piece vocabulary, decodes generated text, scrolls the transcript, accepts B to interrupt inference, and shows the five layer cache counts on a separate post-turn page. Super Midnight Signal has two authored endings in English and Japanese, an optional eight-token native relay, a moving lighthouse beam, an optional flash challenge and a battery log that can redisplay filed broadcasts from their token IDs. See the verification notes for exact replay scope and the roadmap for open gates.

## Layout and seams
- Product: `src/` and `examples/` (ca65 65816 assembly, with SPC700 audio under `src/audio/`) and `cfg/` (ld65 linker configs). `examples/notice_board/` is the independent story-kit consumer.
- Tooling, never linked into the ROM: `tools/tokens4snes-cli/` (Rust host CLI) and `tools/audit/auditor.s` (65816 auditor source). The libretro harness lives in `tools/tokens4snes-cli/src/emu.rs`.
- Sources of truth: `README.md`, `ROADMAP.md`, `docs/math.md`, `docs/research.md`, `docs/verification.md`. Source, tests and linker configs outrank prose.
- All maintained host utility code and tests use Rust. Use native 65816 for gameplay and inference, native SPC700 for audio, and Rust for host tools and tests.
- Start every component from its `Tokens4NES` counterpart, then use the SNES hardware as fully as possible ([docs/feature-parity.md](docs/feature-parity.md)).

<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->
## Working agreements

### Start tidy, stop tidy
Work here may come from several agent tools, and sessions can end partway through a task.
- **Check first.** Before new work, run `git fetch --prune`, then check `git worktree list`, local and remote branches, and open PRs. Finish, merge or park leftover work instead of starting a parallel attempt. Squash merges hide merged work from ancestry, so check PR state, not only `git branch --merged`.
- **Checkpoint and hand off.** Commit and push at meaningful checkpoints. Before stopping, leave a short handoff note in the PR or commit message saying what is done and what is next.
- **Keep the tree clean.** Fixtures, scratch scripts, logs and generated output go only in the designated test or temp locations or this repository's gitignored agent scratch directory. Remove scratch artifacts before finishing.
- **Leave no orphans.** Merge promptly, delete merged branches, and close finished PRs and issues. Remove a worktree or branch only once its work is merged or pushed, never with `--force`. Run `git worktree prune` for entries whose directories are gone.
- **Goal state.** One `main` with CI passing. Never leave `main` red or work stranded on a side branch.
- **Ask when unclear.** If it is unclear whether leftover work should be finished, kept or removed, stop and ask instead of guessing.

### Evidence over assertion
- Done means the repository's own checks pass on the exact revision and the evidence matches the claim: a test, a smoke run, a measurement. Say which commands ran and what they showed.
- The author of a change never certifies its own work. Tests you wrote or changed are judged by CI or an independent reviewer, not by your summary.
- Never weaken, skip or delete a check, test or lint rule to get green. Fix the root cause, or stop and report.

### Stay current
- Use the latest stable release of dependencies, toolchains, actions and base images. Pins and lockfiles exist for reproducibility and are bumped by automation; they are never a reason to stay on an old version.
- Never downgrade or pin back to make CI pass. A hold needs a reason, a linked upstream issue and an expiry date, and is tracked as debt.
- Fix security advisories by updating.

### Privacy, spend and CI
- Privacy first: no telemetry, analytics or phone-home code. Network calls only for the product's stated purpose.
- No paid service calls, cloud resources or new spend without the owner's explicit approval. Add a dependency only with a stated need.
- Private repositories run CI only on the self-hosted runners, with no hosted fallback. Public repositories never use self-hosted runners.
- Never cancel CI runs, and never set `cancel-in-progress: true`.

### Writing and attribution
- No AI or tool attribution anywhere: no `Co-authored-by` trailer naming a tool, model or bot, no "Generated with" lines, and no tool names as credit in commits, PRs, issues, release notes, comments or docs.
- No em dashes, en dashes or emoji in anything written to the repository or forge.
- Instruction files name no individuals. Say "the owner" or "the maintainer".
<!-- end agent-baseline v1 -->

## Verify
`cargo test --manifest-path tools/tokens4snes-cli/Cargo.toml` and `cargo run --release --manifest-path tools/tokens4snes-cli/Cargo.toml -- all`. `all` covers the auditor and its planted failures, the blank LoROM header and checksum, `mac-check`, `t0` (CRC-16, LFSR-16, argmax, softmax, SwiGLU, RoPE, RMSNorm, sampler, synthetic BPE, 512-logit scan, short-row rescale, one attention head), the lineage context check, the model-free tools rule, the model-free prefix rule, the model-free stress rule, the model-free agent rule, the same rule on the 65816, the scripted pad screen, and hygiene. The pad screen stores an H/V latch around the VRAM upload. The agent loop stores an H/V latch around the first round of the first scripted case. `all` does not publish either read as a time. `mac-check` is the parity half of the matrix bench. It is not an emulator wall clock. `convert` and `t3` are separate verbs. The pinned-checkpoint tests return immediately when `models/stories260K.bin` and `models/tok512.bin` are absent on a local model-free checkout, and fail closed when `TOKENS4SNES_REQUIRE_STOCK_MODEL=1` is set (as in public CI after `ci models`). CI builds pinned Snes9x and Mesen-S cores. Independent jobs exercise controller input, kernel results, game replays, stock `stories260K` T3 and Snes9x receipts, and documented screenshot captures; full dual-core Mesen-S stock replays run in the scheduled `stock-receipts.yml` workflow, while chat and custom checkpoints stay local. The author of a change does not certify it. CI does.

## Repository gates
- **Language rule:** the ROM uses original 65816 assembly for inference and gameplay, original SPC700 assembly for native sound and generated data tables. No C, no cc65 runtime library, no third-party 65816 code, no copied routines. Tooling stays in `tools/` and `test/` and is never linked into the ROM.
- **Period hardware only:** plain LoROM, HiROM or ExHiROM cartridges (ExHiROM up to the 6 MiB of commercial boards, D24) and their SRAM. No code may assume an MCU, FPGA compute engine or RAM size that no commercial board of that class had. SA-1 is an optional, separately labeled track.
- **No committed weights or images:** never commit `.bin`, `.pt`, `.gguf`, `.sfc`, `.smc` or `.rom` files, or any Nintendo or commercial firmware.
- **Parity before speed:** no speed number in docs, commits or PRs without its parity tier and status beside it. No real-hardware claim without the recorded setup.
- **Math changes:** any change to number formats, tables or kernels updates `docs/math.md` in the same PR, including bounds.
- **Look:** period SNES color. A field, an ink, and a highlight from the 15-bit palette, in the range of a 1991-1995 game. No neon, and no phosphor terminal.

## Deeper docs
- [README.md](README.md): pitch, language rule, how it runs.
- [ROADMAP.md](ROADMAP.md): waves and the parity ladder.
- [PRINCIPLES.md](PRINCIPLES.md): goals and non-goals.
- [docs/math.md](docs/math.md): formats, bounds, multiply cost, memory budgets, speed estimate, model sizing.
- [docs/research.md](docs/research.md) and [docs/prior-art.md](docs/prior-art.md): sourced platform facts and prior work.
- [docs/feature-parity.md](docs/feature-parity.md): every `Tokens4NES` feature and its SNES counterpart.
