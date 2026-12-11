# U3.15 notes: which C5 hooks ran live, and the operator follow-up

Build PC, 2026-12-11: WSL2 Ubuntu 24.04 on Windows (i7-10870H, 8 physical
cores). `summary.json` is the live run of `evidence/g7-c5/bench.live.conf`
(`"pass": false`); `linux.log` and `windows.log` show `test.sh` (all PASS) and
that run from WSL and from Windows PowerShell through `wsl`. No hook FAILed
live, so no `defects/D-57x.md` was filed.

| Hook | Build-time result | Why |
|---|---|---|
| H-WSL | PASS, live | `/mnt/c/Users/dipen/.wslconfig` `[wsl2] memory=32GB`; `powercfg.exe` AC STANDBYIDLE `0x00000000`. |
| H-CLI | NOT-RUN | No ai-adapter on the build PC, and paid calls need `--allow-paid`. |
| H-QWEN | NOT-RUN "missing config: qwen_url" | Qwen is off for go-live (ruling t528u, ADR-025); no `toolaah-qwen` is running. |
| H-TS | NOT-RUN on both hosts | No VPS standby, `pg_dsn`, load or upload command reachable at build time. |
| H-FSYNC | NOT-RUN "missing config: fsync_dsn" | The power-pull is done by a person on the primary PC. |

`image_digests` is empty: no `toolaah-*` image is built on the build PC.

## Operator follow-up

On the target stack, copy `ops/bench/c5/bench.conf.example` to
`ops/bench/c5/bench.conf` and fill in the keys each hook needs
(`ops/bench/c5/README.md`). Keep each run's stdout as `linux.log` /
`windows.log`, and commit `summary.json` (and `fsync/rounds.jsonl`). Each real
FAIL becomes `defects/D-570.md`, `D-571.md`, ... (`04-lld/03-w3.md` §2,
`found_by: U3.15`, hook name in `symptom`).

1. **H-FSYNC, 10 power-pulls on the primary PC** (`fsync_dsn` = a scratch
   database on the primary). Ten times:

   ```
   bash ops/bench/c5/run.sh fsync-arm
   # at ">>> H-FSYNC round <k>: PULL THE POWER NOW ...": pull the power cord
   # power on, start the stack, wait for Postgres recovery, then:
   bash ops/bench/c5/run.sh fsync-verify
   ```

   Then `bash ops/bench/c5/run.sh --hook fsync` (PASS at 10 rounds, all
   `missing 0`) and commit `evidence/g7-c5/fsync/rounds.jsonl`.

2. **H-QWEN, real-PC Qwen run** (only once Qwen is turned back on; ADR-025
   keeps it off for go-live). Set `qwen_url` (llama-server base, e.g.
   `http://127.0.0.1:18091`), `qwen_request_file` (a `/completion` body with
   `n_predict` 128) and, if `lscpu` is wrong, `physical_cores`:

   ```
   bash ops/bench/c5/run.sh --hook qwen
   ```

   On a p95 miss, Dipen picks the fallback: GPU (>= 8 GB VRAM) or Qwen 1.7B
   for `wa_intent`.

3. **H-CLI, paid provider calls** (`adapter_url`, `cli_request_file`; 100
   calls per provider in `cli_providers`):

   ```
   bash ops/bench/c5/run.sh --allow-paid --hook cli
   ```

4. **H-TS on both hosts** (`pg_dsn` read-only on the primary, `ts_load_cmd`,
   `ts_upload_cmd` uploading 10 MB, `ts_peers` = the VPS standby and wa-vm).
   Linux host (a Linux machine, not WSL; `tailscale_bin=tailscale`):

   ```
   bash ops/bench/c5/run.sh --hook ts
   ```

   Windows PC (`tailscale_bin=tailscale.exe`), from pwsh:

   ```
   Set-Location C:\toolaah-wt\U3.15
   wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.15; bash ops/bench/c5/run.sh --hook ts"
   ```

   Commit `summary.json` after the first host's run and pull it on the second
   host before running there: `run.sh` keeps the other host's H-TS entry from
   the existing `summary.json`. H-TS passes only when both hosts pass.

5. **H-WSL on the primary PC**, if it is not the build PC:
   `bash ops/bench/c5/run.sh --hook wsl`.
