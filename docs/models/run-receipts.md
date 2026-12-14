# Trainer run receipts

A completed run can publish `run.json` beside its `config.txt`, `log.tsv` and checkpoints. The receipt binds the exact config and log bytes, all logged evaluation rows and checkpoint SHA-256 digests. Every checkpoint is checked against its logged digest, expected filename, tensor shape and file length. The JSON schema identifier is `t4s-run-v1`. Use the trainer binary for these commands.

```text
tokens4snes-train runs --dir E:/ML/runs
tokens4snes-train runs --dir E:/ML/runs --json
tokens4snes-train runs --backfill E:/ML/runs/pre1-s1 --corpus-manifest E:/ML/corpora/pre-mix1/manifest.tsv
tokens4snes-train runs --verify E:/ML/runs/pre1-s1
tokens4snes-train model-card --run E:/ML/runs/pre1-s1
```

`runs --dir` scans immediate child directories. It reports unavailable or locked artifacts per run and lists the last logged update, token count and float development metrics. JSON includes the full recovered evidence from each readable run. Scans check checkpoint bytes, so prefer a small directory of runs when doing frequent checks during training.

`--backfill` publishes a receipt only when all scheduled log rows and checkpoints are present and verified. A missing log or checkpoint, unterminated final log row, or unlogged checkpoint makes the run partial. A malformed complete row, wrong shape or digest mismatch makes it unavailable. The summary remains useful for partial runs. Receipt generation and verification acquire the trainer lock where available. Use backfill only on stopped legacy runs, because an older binary may lack the lock. Publication links a complete, synced temporary file to the final name without replacing an existing receipt. `--verify` detects changes to the training artifacts. Backfill checks an existing receipt instead of editing it.

`--corpus-manifest` optionally embeds the original UTF-8 manifest only if its SHA-256 matches the config. Retain source manifests and their license evidence separately for publication review. The legacy trainer config does not record the binary, backend, GPU, driver, parent digest or trainer revision. Those fields remain unknown unless there is directly captured evidence. The tokenizer field records the trainer's pinned tokenization contract. A live receipt can record the final invocation's backend and executable digest. That evidence does not characterize earlier resumed segments.

Tokens and interval seconds are carried as logged. Older runs can reset token counts on resume, and logged interval time can omit setup and downtime. Card tables report float development scores. This receipt does not establish integer quality, sealed-set performance, native parity, rights clearance, resume state integrity, or redistribution permission.

On a completed-state retry the trainer verifies the existing receipt. If publication was interrupted after the last complete log row, review the files and run `runs --backfill` with the matching primary manifest. The retry cannot testify to the earlier process. A backfill leaves that attribution unknown. Backend and executable fields on live receipts are observations. Verification checks their format and cannot authenticate them independently.

For replay runs, `config_fields` also binds the secondary manifest, quota and initialization template. The card uses the template digest as the parent only for parent initialization. Keep both original corpora for independent reconstruction.

## Recovering an interrupted evaluation

Keep all files together. Stop any earlier process, inspect the queue log and rerun the identical training command. Under the run lock, the trainer stages the evaluated optimizer state, then publishes `eval.pending` with the measured row and the identities of the states and previous log prefix. It publishes or validates the immutable checkpoint, installs the new optimizer state and appends the missing suffix of the exact row. The marker stays until the log is synced. Before the marker exists, uncommitted work may have to run again from the last saved state.

On restart, the trainer checks the pending record against the configuration, optimizer state, checkpoint and previous log. A torn append must be an exact prefix of the recorded row. Conflicting evidence stops recovery. Preserve the directory for diagnosis. The inventory refuses a pending evaluation until recovery completes. A legacy run with missing measurements cannot be repaired by inventing a row.

This covers process interruptions at publication boundaries. Directory sync is available on Unix. Windows power loss, failing storage and arbitrary file damage remain outside the tested recovery guarantee.
