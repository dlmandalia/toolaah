# ops/bench/c5: G7 C5 hooks H-CLI, H-QWEN, H-TS, H-FSYNC, H-WSL (U3.15, M35/M36)

`run.sh` runs the five C5 hooks of `04-lld/00-bench-hooks.md` §3, gives each
one `PASS`, `FAIL` or `NOT-RUN` with a reason, and writes `summary.json`
(`04-lld/03-w3.md` §3 row U3.15, §1.3). U3.15 owns `ops/bench/c5/**`,
`evidence/g7-c5/**` and `defects/D-570..D-579`; `ops/bench/common/**` (U2.18)
is not used (its `bench_rss` has none of these hooks).

```
bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] [--hook <name>]... [--allow-paid]
bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] fsync-arm
bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] fsync-verify
bash ops/bench/c5/run.sh --help
```

| Flag | Default | Meaning |
|---|---|---|
| `--config <file>` | `$TOOLAAH_C5_CONF`, then `ops/bench/c5/bench.conf` | Config file. None found: one line on stderr, exit 2, no `summary.json`. |
| `--out <dir>` | `evidence/g7-c5` | Where `summary.json` is written. |
| `--hook <name>` | all five | Run only `cli`, `qwen`, `ts`, `fsync` or `wsl` (repeatable). The other hooks keep their last result from `<out>/summary.json`, else `NOT-RUN` "not selected". |
| `--allow-paid` | off | Allow paid provider calls. Without it H-CLI is `NOT-RUN` "paid provider calls not enabled (--allow-paid)" and makes no call. |

`run.sh` prints one line per hook, `H-CLI PASS|FAIL|NOT-RUN <reason>`, after
the detail log. Exit codes: 0 the selected hooks ran (whatever their gates),
1 `fsync-arm` / `fsync-verify` refused or failed, 2 usage or config error (no
`summary.json`).

## Hooks and gates

Percentiles are nearest-rank (rank = ceil(p * n / 100)); a p99 with
n < 1,000 is marked `indicative` (`04-lld/00-bench-hooks.md` §2).

| Hook | AT | What `run.sh` does | Gate |
|---|---|---|---|
| H-CLI | `AT-NFR-1-a` | For each provider in `cli_providers`, `cli_n` calls to `POST <adapter_url>/extract` with `chain: [{provider, cap_ms: null}]` and a fresh `claim_key` / `attempt_id` each (the adapter fences lower attempt ids). Records n (answers with `latency_ms`), calls, `ok`, outcome counts and p50/p95 of `latency_ms`. Only with `--allow-paid`. | Every provider n >= 100 with a p95. No latency limit (the LLD sets none). Adapter unreachable or n < 100 fails and names the provider. |
| H-QWEN | `AT-NFR-1-a` | `qwen_n` sequential `POST <qwen_url>/completion` with `qwen_request_file`, timed by curl `time_total`. Reads `docker inspect <qwen_container>` Args: `--threads`, `--mlock`, `--no-warmup`. | n >= 100 and p95 <= 10 s; `--threads` = `physical_cores` - 2; `--mlock` present; `--no-warmup` absent. A p95 miss names the fallback "GPU (>= 8 GB VRAM) or Qwen 1.7B for wa_intent (Dipen decides)". |
| H-TS | `AT-NFR-22-a` | Two phases, `load` (`ts_load_cmd`) and `upload` (`ts_upload_cmd`), each run in the background and stopped at the end (and by the exit trap). Per phase and peer in `ts_peers`: `tailscale ping --until-direct=false --c <ts_ping_n> <peer>`, then `tailscale netcheck`; `pg_stat_replication` of `standby_app_name` sampled once a second, standby fsync = `flush_lag - write_lag`. | No pong via `DERP(...)` (each writes `ALERT DERP: <peer> via <relay>`); RTT p99 <= 40 ms; netcheck `UDP: true` and direct pongs on port 41641, else "UDP 41641 not open"; WAL fsync p99 <= 10 ms; a missing standby row fails. |
| H-FSYNC | `AT-NFR-8-a` | Reads `<fsync_state_dir>/rounds.jsonl`, written by `fsync-verify` (below). | >= `fsync_rounds_min` (10) verified rounds, every one with `missing = 0`. Any `missing > 0` fails; fewer rounds is `NOT-RUN` "power-pull rounds k/10". |
| H-WSL | `AT-NFR-22-a` | On WSL only (`microsoft` in `proc_version_file`, or `WSL_DISTRO_NAME`): `[wsl2] memory=` from `wslconfig_path` (GB, MB or TB), and `powercfg.exe /query SCHEME_CURRENT SUB_SLEEP STANDBYIDLE`. Not WSL: `NOT-RUN` "not a WSL host". | memory >= `wsl_memory_min_gb` (20); AC setting index `0x00000000`, else "sleep not off". |

H-TS records `host`: `windows` when run under WSL, else `linux`.
`summary.json` keeps one H-TS result per host, so a Windows run does not
overwrite the Linux one; H-TS passes only when both hosts passed.

Qwen is off for go-live (ruling t528u, ADR-025). Leave `qwen_url` empty and
H-QWEN is `NOT-RUN` "missing config: qwen_url": no call to `toolaah-qwen` or
`127.0.0.1:18091`, never a silent skip. H-CLI's default providers are the two
cloud steps; `local` is not timed.

`run.sh` changes no setting: it never edits `.wslconfig`, power plans, model
flags, `sync_mode`, Postgres or Tailscale settings, and never cuts power or
restarts a host. Postgres access is `SELECT` / `SHOW` on `pg_dsn` and
`fsync_dsn`, plus the H-FSYNC bench table in `fsync_dsn` only.

## H-FSYNC operator procedure (primary PC, 10 times)

A person pulls the power; `run.sh` only arms and verifies. Round state lives
in `fsync_state_dir` (default `<out>/fsync`), so it survives the restart.

1. Start the stack with the scratch database of `fsync_dsn` on the primary.
2. Arm: `bash ops/bench/c5/run.sh fsync-arm`. It records `SHOW fsync`,
   `synchronous_commit`, `full_page_writes` and `synchronous_standby_names`
   and refuses to arm when `fsync` or `full_page_writes` is `off`. It creates
   `c5_fsync_ack(id bigserial primary key, round int not null, worker int not null, payload text not null)`
   if absent, writes `round-<k>.armed`, and starts `fsync_workers` loops of one
   `INSERT ... RETURNING id` per transaction at the database's default
   `synchronous_commit`. After each COMMIT returns, the id is appended to
   `round-<k>.acked` and fsynced per line.
3. When it prints
   `>>> H-FSYNC round <k>: PULL THE POWER NOW (workload running). After restart run: bash ops/bench/c5/run.sh fsync-verify`,
   pull the power cord of the PC (not a clean shutdown).
4. Power on, start the stack, wait for Postgres to finish recovery.
5. Verify: `bash ops/bench/c5/run.sh fsync-verify`. It reads the acked ids of
   the armed round (a torn last line is ignored and counted in `torn_tail`),
   checks which are in `c5_fsync_ack`, appends
   `{round, acked, missing, torn_tail, verified_at, source}` to `rounds.jsonl`
   and removes the `.armed` marker. It refuses when no round is armed, and
   never verifies a round twice. A second `fsync-arm` is refused while a round
   is armed.
6. Repeat steps 2-5 until 10 rounds are verified, then run
   `bash ops/bench/c5/run.sh --hook fsync` and commit `rounds.jsonl`.

The ack log is on the primary and written after COMMIT, so a lost tail can
only under-count acked ids; a missing id is always a real lost transaction.

## Config keys

`bench.conf.example` lists them all. key=value lines, `#` comments, parsed and
never sourced; an unknown or duplicate key is a config error (exit 2).

| Key | Default | Used by |
|---|---|---|
| `curl_bin` | `curl` | H-CLI, H-QWEN |
| `docker_bin` | `docker` | H-QWEN, image digests |
| `psql_bin` | `psql` | H-TS, H-FSYNC |
| `tailscale_bin` | `tailscale` | H-TS (Windows host: `tailscale.exe` via WSL interop) |
| `powercfg_bin` | `powercfg.exe` | H-WSL |
| `images` | none | image names, space separated, for `image_digests` |
| `adapter_url` | required | H-CLI: ai-adapter base, e.g. `http://127.0.0.1:8090/v1` |
| `cli_providers` | `openai:gpt-6-luna,claude:haiku` | H-CLI |
| `cli_request_file` | required | H-CLI: `/extract` body without `chain`, `claim_key`, `attempt_id` |
| `cli_n` | `100` | H-CLI calls per provider |
| `qwen_url` | required | H-QWEN: llama-server base, e.g. `http://127.0.0.1:18091` |
| `qwen_request_file` | required | H-QWEN: `/completion` body (`n_predict` 128) |
| `qwen_n` | `100` | H-QWEN completions |
| `qwen_container` | `toolaah-qwen` | H-QWEN `docker inspect` |
| `physical_cores` | `lscpu`: cores per socket x sockets | H-QWEN threads check |
| `ts_peers` | `vps,wa-vm` | H-TS |
| `ts_ping_n` | `1000` | H-TS pongs per peer per phase |
| `ts_load_cmd` | required | H-TS load command |
| `ts_upload_cmd` | required | H-TS command that uploads 10 MB |
| `pg_dsn` | required | H-TS: primary DSN, read-only |
| `standby_app_name` | `vps` | H-TS `pg_stat_replication` row |
| `fsync_dsn` | required | H-FSYNC scratch database on the primary |
| `fsync_state_dir` | `<out>/fsync` | H-FSYNC round files |
| `fsync_workers` | `4` | H-FSYNC insert loops |
| `fsync_rounds_min` | `10` | H-FSYNC rounds for PASS; below 10 is refused |
| `wslconfig_path` | `%USERPROFILE%\.wslconfig` via `cmd.exe` and `wslpath` | H-WSL |
| `wsl_memory_min_gb` | `20` | H-WSL (`04-lld/01-budgets-edge.md` M33) |
| `proc_version_file` | `/proc/version` | WSL detection (H-WSL, H-TS host); a test seam |

A hook whose required keys are empty is `NOT-RUN` "missing config: <key>";
the other hooks still run. H-TS without `ts_load_cmd` or `ts_upload_cmd` is
`NOT-RUN` "load/upload command not configured" (the gate is "under load and a
10 MB upload").

## Commands

Linux (WSL shell or a Linux host):

```
cd /mnt/c/toolaah-wt/U3.15
bash ops/bench/c5/run.sh
bash ops/bench/c5/run.sh --allow-paid --hook cli     # paid provider calls
bash ops/bench/c5/test.sh
```

Windows (pwsh; H-TS on the Windows host, with `tailscale_bin=tailscale.exe`):

```
Set-Location C:\toolaah-wt\U3.15
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.15; bash ops/bench/c5/run.sh"
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.15; bash ops/bench/c5/test.sh"
```

Keep the stdout as `evidence/g7-c5/linux.log` / `windows.log`.

## `--allow-paid`

H-CLI sends `cli_n` x providers real `/extract` calls, which cost money. They
run only with `--allow-paid`; a default run makes no call to `adapter_url`.
No other hook makes a paid call.

## test.sh

`bash ops/bench/c5/test.sh` runs every hook against the fakes in `fakes/`
(`curl`, `docker`, `psql`, `tailscale`, `powercfg`, `lscpu`, `load`,
`upload`) and the fixtures in `fixtures/`: no network, provider, model,
Postgres, Docker, Tailscale, Windows or power-pull. Each fake reads the case's
`scenario` file and appends to `calls.log`. It prints one `PASS <case>` /
`FAIL <case>` line per case (`AT-NFR-1-a`, `AT-NFR-22-a`, `AT-NFR-8-a`,
`U3_15_no_config_exit_2`, `U3_15_hook_select_keeps_last`,
`U3_15_evidence_summary_json_complete`, `U3_15_help_lists_every_key`,
`U3_15_bench_is_read_only`) and exits non-zero if any case fails. Its work dir
is on `/dev/shm` when there is one. `validate_summary.py` checks a
`summary.json`:

```
python3 -I ops/bench/c5/validate_summary.py evidence/g7-c5/summary.json
```

## summary.json

```
{ "unit": "U3.15", "commit": "<40 hex>", "image_digests": ["<image>@sha256:..."],
  "pass": false, "defects": ["D-570"],
  "numbers": { "cli": {...}, "qwen": {...}, "ts": {..., "hosts": {"linux": {...}, "windows": {...}}},
               "fsync": {...}, "wsl": {...} } }
```

Every hook object (and each H-TS host) has:

- `result`: `PASS` (the gate held), `FAIL` (the gate failed; the reason says
  which part) or `NOT-RUN` (not measured: missing config, no `--allow-paid`,
  not a WSL host, fewer than 10 power-pull rounds, or not selected).
- `reason`: one line.
- `source`: `live`, or `fakes` when a tool or command it used is a test fake
  (a file marked `toolaah-bench-fake`).
- `defect`: the open `defects/D-57x.md` that names the hook (`H-CLI`, ...) when
  it FAILs, else `null`.

and its numbers: H-CLI `allow_paid`, `n_min`, `providers.<p>.{n, calls, ok,
outcomes, p50_ms, p95_ms}`; H-QWEN `n`, `errors`, `p50_s`, `p95_s`,
`p95_max_s`, `threads`, `physical_cores`, `threads_ok`, `mlock_ok`,
`warmup_ok`, `fallback`; H-TS per host `phases.<load|upload>.{udp,
peers.<peer>.{n, p50_ms, p95_ms, p99_ms, indicative, derp, direct_port_41641},
wal_fsync.{n, p99_ms, indicative, standby_row}}`; H-FSYNC `rounds`,
`rounds_min`, `acked_total`, `missing_total`, `torn_tail_total`, `armed`;
H-WSL `wsl`, `memory_gb`, `memory_min_gb`, `memory_ok`, `sleep_ac_index`,
`sleep_ok`.

`pass` is true only when every hook (and both H-TS hosts) is `PASS` with
`source: "live"`, or `FAIL` from a live run with an open `defects/D-57x.md`
that names it. A `NOT-RUN` hook or a `fakes` source never counts. `defects`
lists the open `D-570..D-579` ids.

## Defects

Each real FAIL from a live run becomes `defects/D-570.md`, `D-571.md`, ... in
the `04-lld/03-w3.md` §2 format, with `found_by: U3.15` and the hook name
(`H-QWEN`, ...) in `symptom`. The runner never fixes product behaviour.
