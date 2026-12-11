# ops/bench/c1: G7 C1 upload bench, two configs (U3.11, M35/M36)

`run.sh` runs the G7 C1 bench against a live stack and writes
`summary.json` (`04-lld/03-w3.md` §3 row U3.11, §1.3;
`04-lld/00-bench-hooks.md` §2; `04-lld/02-w2-standby.md` §6). U3.11 owns
`ops/bench/c1/**`; `ops/bench/common/**` (U2.18) is not used.

```
bash ops/bench/c1/run.sh [--config <file>] [--config-only 1|2] [--out <dir>]
bash ops/bench/c1/run.sh --help
```

| Flag | Default | Meaning |
|---|---|---|
| `--config <file>` | `$TOOLAAH_C1_CONF`, then `ops/bench/c1/bench.conf` | Config file. None found: one line on stderr, exit 2, no `summary.json`. |
| `--config-only 1\|2` | both | Run one config only; `pass` is then `false`. |
| `--out <dir>` | `evidence/g7-c1` | Where `summary.json` is written. |

Exit codes: 0 pass, 1 a check failed or the run used fakes, 2 usage or
config error.

## Config 1: normal (`sync_mode = vps`, standby streaming)

- Pre-check: `/readyz` 200 and `pg_stat_replication` shows the
  `standby_app_name` standby `streaming`.
- A 10 MB `POST <upload_path>` runs in the background; when one ends the next
  starts, so every save is sent while an upload is in flight. At least
  `saves_min` field saves (`<save_method> <save_path>`, `If-Match` from the
  last `ETag`, a fresh `Idempotency-Key` each) are timed with curl's
  `time_total`.
- Save p50 / p95 / p99, nearest-rank (rank = ceil(q * n)), over the n saves
  that got 2xx. n < 1,000 marks p99 `indicative`.
- Gate: p99 <= 300 ms. On a miss the log and `summary.json` name the LLD
  fallback, "chunks 32 KB or wider gap". The bench changes no setting.
- `AT-NFR-18-a`: every upload ends with HTTP 2xx, curl exit 0 and a whole JSON
  body. A failed or cut upload fails config 1.
- Commit-wait (VPS RTT + fsync): `flush_lag` of the standby, sampled every
  0.5 s during config 1; its p99 in ms. Over 50 ms the log has
  `FLAG Lakshmana: commit-wait p99 <n> ms > 50 ms` and `commit_wait_flag` is
  `true`. The flag alone does not fail config 1.
- Every save must get 2xx; any other answer fails config 1.

## Config 2: VPS outage

Every row of `04-lld/02-w2-standby.md` §6:

| Row | What the bench does | Check |
|---|---|---|
| in-flight COMMIT | Starts a save, then runs `outage_cmd` | HTTP 503, `code_num` 3006 (`inflight_3006`) |
| client deadline | Same, with `X-Budget-Ms: 1000` | HTTP 503, 3006 (`deadline_3006`) |
| VPS down, from streaming | One save and one `/readyz` | 503 / 3001 and `/readyz` 503; zero writes 2xx (`block_3001`, `readyz_503_during_outage`) |
| VPS down, stay down | 5 more probes, 0.25 s apart | every one 3001 and 503 (`stay_down`) |
| no degrade | `SHOW synchronous_standby_names` before, during, after | unchanged and non-empty (`no_degrade`) |
| recovery | Runs `restore_cmd`, polls every 0.25 s | while no sample shows `streaming` with flush lag <= 50 ms, saves get 3001 and `/readyz` 503; the first `/readyz` 200 and first 2xx save come after such a sample, within `recovery_timeout_s` (`recovery_gated`, `recovery_ms` = restore to first `/readyz` 200) |
| late COMMIT | After recovery, counts `DONE` rows in `msg_claim` (key = the two requests' `Idempotency-Key`, or `updated_at` between the markers) and `outbox` (`id` between the markers). Markers are `max(outbox.id), now()` before the in-flight saves and at the first `/readyz` 200 | 0 (`late_commit_not_done`) |
| link flap | `outage_cmd`, one probe, `restore_cmd` back to back, then the recovery poll | 3001 / 503, gated recovery (`flap`) |

Safety: a trap on EXIT/INT/TERM runs `restore_cmd` once if an outage is in
progress. The bench only reads the primary (`SELECT`, `SHOW`); it never fails
over a node and never edits the site file or any sync setting. It writes only
`<out>/summary.json` and a temp dir.

## Config keys

`bench.conf.example` has every key. Lines are `key=value`, `#` comments and
blank lines; the file is parsed, never sourced. Commands (`outage_cmd`,
`restore_cmd`) run as words split on spaces, without a shell: put anything
more in a script. Required keys have no default.

| Key | Default | Meaning |
|---|---|---|
| `base_url` | required | Core base URL, e.g. `http://127.0.0.1:8080/v1`. |
| `readyz_url` | required | e.g. `http://127.0.0.1:8080/v1/readyz`. |
| `save_method` | `PATCH` | Field save method. |
| `save_path` | required | Field save path under `base_url`, e.g. `/trades/1` (`patchTrade`). |
| `save_body_file` | required | JSON body of each save. |
| `upload_path` | `/allotments/manual` | 10 MB upload (`uploadManualAllotment`). |
| `upload_file` | none | A 10 MB file. Unset: 10 MB of random bytes are generated in a temp dir; use a real sheet for a live run. |
| `saves_min` | `1000` | Saves sent in config 1. |
| `chunk_kb` | `64` | Recorded only; the server paces chunks (ADR-016). |
| `psql_bin` | `psql` | psql binary. |
| `pg_dsn` | required | Primary DSN; read-only queries only. |
| `standby_app_name` | `vps` | `application_name` of the standby in `pg_stat_replication`. |
| `outage_cmd` | required for config 2 | Cuts the primary off from the VPS standby. |
| `restore_cmd` | required for config 2 | Undoes `outage_cmd`. |
| `recovery_timeout_s` | `300` | Longest wait from `restore_cmd` to ready. |
| `curl_bin` | `curl` | curl binary. |
| `docker_bin` | `docker` | docker binary, for `docker image inspect`. |
| `images` | required | Image names, space separated, for `image_digests`. |

## Running

Linux (WSL):

```
cd /mnt/c/toolaah-wt/<id>
bash ops/bench/c1/run.sh --config ops/bench/c1/bench.conf | tee evidence/g7-c1/linux.log
```

Windows (pwsh):

```
Set-Location C:\toolaah-wt\<id>
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash ops/bench/c1/run.sh --config ops/bench/c1/bench.conf"
```

## Self-test

```
bash ops/bench/c1/test.sh
```

Runs `run.sh` against the fakes in `fakes/` (`curl`, `psql`, `docker`,
`outage`, `restore`) with `fixtures/bench.conf.in`: no Postgres, VPS, docker
or network. Prints one `PASS <case>` / `FAIL <case>` line per case and exits
non-zero if any case fails. Cases: `AT-NFR-2-a`, `AT-NFR-18-a`, `AT-NFR-8-a`,
`U3_11_commit_wait_flag`, `U3_11_restore_runs_once`, `U3_11_no_config_exit_2`,
`U3_11_evidence_summary_json_complete`, `U3_11_help_lists_every_key`,
`U3_11_bench_is_read_only`. `validate_summary.py` (run with `python3 -I`)
checks a `summary.json`; the test runs it on a fakes run and on
`evidence/g7-c1/summary.json`.

## summary.json

```
{"unit": "U3.11", "commit": "<git rev-parse HEAD>", "image_digests": ["<image>@sha256:..."],
 "source": "live"|"fakes", "pass": true|false,
 "numbers": {
   "config1": {"save_p50_ms", "save_p95_ms", "save_p99_ms", "n", "indicative", "upload_ok",
               "chunk_kb", "commit_wait_p99_ms", "commit_wait_flag", "fallback"},
   "config2": {"block_3001", "readyz_503_during_outage", "no_degrade", "stay_down", "flap",
               "inflight_3006", "deadline_3006", "late_commit_not_done", "recovery_gated",
               "recovery_ms"}}}
```

- `source` is `"fakes"` when `curl_bin`, `psql_bin`, `docker_bin` or the
  first word of `outage_cmd` / `restore_cmd` is a file marked
  `toolaah-bench-fake` (the fakes in `fakes/`), else `"live"`.
- `pass` is `true` only when `source` is `"live"`, both configs ran, every
  config 1 and config 2 check holds (save p99 <= 300 ms included), every image
  digest was read and the commit is known. A fakes run never passes.
- Numbers of a config that did not run are `null` / `false`.
