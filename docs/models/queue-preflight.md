# Trainer queue preflight

Use one local queue directory for the training machine and put dataset, checkpoint and output paths under `E:/ML`. Add jobs with the trainer's existing command-line arguments after the first `--`. Use the same queue directory for `add`, `list`, `cancel` and `run`.

```powershell
$Queue = 'E:/ML/queue'
$Trainer = 'E:/ML/target/release/tokens4snes-train.exe'
& $Trainer queue --dir $Queue add --min-ram-mib 16384 --min-commit-mib 24576 --min-vram-mib 18000 --gpu 0 --require-idle-server 127.0.0.1:1234 -- stats --input E:/ML/data
& $Trainer queue --dir $Queue add --require-server 127.0.0.1:1234 -- stats --input E:/ML/data
& $Trainer queue --dir $Queue list
& $Trainer queue --dir $Queue list --requirements
& $Trainer queue --dir $Queue run
& $Trainer queue --dir $Queue retry 1
& $Trainer queue --dir $Queue cancel 2
```

The examples use `stats` to exercise the gates without training. Choose thresholds for the workload. `--min-ram-mib`, `--min-commit-mib` and `--min-vram-mib` take positive integer MiB. Specify `--gpu` with the physical NVIDIA GPU index reported by `nvidia-smi` whenever you set a VRAM floor. Match that GPU to the job's compute device, since CUDA visibility can change logical device numbering.

Windows uses available physical memory and the current worker's available commit, which is bounded by system commit. Linux uses host `MemAvailable` and the nonnegative difference of `CommitLimit` and `Committed_AS`. Linux measurements are for the training host and do not account for container memory limits. Free GPU memory comes from `nvidia-smi` in its system install location. The RAM and commit probes require Windows or Linux.

On Linux the VRAM probe looks for `/usr/bin/nvidia-smi` and falls back to `/usr/lib/wsl/lib/nvidia-smi` on WSL.

Use `--require-server` to require a TCP listener and `--require-idle-server` to require connection refusal. Both take a numeric loopback address with a port, such as `127.0.0.1:1234` or `[::1]:1234`. The check measures listener state at that endpoint. It does not verify model readiness or check other addresses.

Requirements are recorded when a job is added. The worker checks them while holding the queue's execution lock, before changing the job from pending to running. Unavailable measurements, connection timeouts and thresholds below the requested floor stop the drain. The job stays at the head of the queue and the reason is written to `jobs/<id>.log`. Run again after freeing resources or changing server state. Cancel a pending job if it should leave the queue. Resource checks are point-in-time measurements, so keep other work off the training machine during a run. Interrupted jobs are never restarted automatically by `queue run`. After verifying that no surviving worker holds `worker.lock` (or `train.lock` inside `--run`) and checking `jobs/<id>.log`, use `queue --dir PATH retry ID` to reconcile any abandoned `running` row to `interrupted` and transition that `interrupted` or `failed` job back to `pending` for the next `queue run` (where `train` reconciles any `eval.pending` journal under `train.lock`).

`list --requirements` prints a separate TSV keyed by job ID with the stored limits, GPU index and required loopback state. A hyphen marks an unset requirement. The view makes no resource or connection probes.
