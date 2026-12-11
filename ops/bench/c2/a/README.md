# ops/bench/c2/a: G7 C2 non-AI paths bench, n >= 1,000 (U3.12a, M35/M36)

`run.sh` measures the five non-AI paths (code, file, UI save, re-allot,
dashboard) at n >= 1,000 samples each against a live stack and writes
`summary.json` (`04-lld/03-w3.md` §3 row U3.12a, §1.3 evidence, §4 claim/lease
asserts, §5 budget). It does not reimplement the latency harness: each path is
driven by a driver command from the config (the driver contract below), owned
by U3.02a (code, file) and U3.02c (UI save, re-allot, dashboard). It does not
import or change `tests/e2e/**` or `ops/bench/common/**`.

```
bash ops/bench/c2/a/run.sh [--config <file>] [--out <dir>] [--n <int>]
bash ops/bench/c2/a/run.sh --help
```

| Flag | Default | Meaning |
|---|---|---|
| `--config <file>` | `ops/bench/c2/a/c2a.conf` | Config file. |
| `--out <dir>` | `evidence/g7-c2a` | Where `summary.json` is written. |
| `--n <int>` | `1000` | Samples per path, passed to every driver. Below 1000 never passes. |

`run.sh` reads no environment variables for behaviour. Exit codes: 0 pass,
1 any pass rule failed (config error, preflight, a driver, a cap or a target),
2 usage error (bad flag; no `summary.json`).

## Config keys (`c2a.conf`)

`key=value` lines, `#` comments and blank lines. Parsed line by line, never
sourced; a value is text (`$(...)` is never run). Commands are split into
words on spaces and run without a shell, from the repo root. An unknown,
duplicate or malformed line is a failure.

| Key | Default | Meaning |
|---|---|---|
| `core_url` | required | Core base URL; preflight is `GET <core_url>/readyz`. |
| `compose_project` | `toolaah` | Compose project whose container images go in `image_digests`. |
| `driver.code` | empty | Code path driver (owner U3.02a). |
| `driver.file` | empty | File path driver (owner U3.02a). |
| `driver.ui_save` | empty | UI save driver (owner U3.02c). |
| `driver.reallot` | empty | Re-allot driver (owner U3.02c). |
| `driver.dashboard` | empty | Dashboard driver (owner U3.02c). |
| `curl_bin` | `curl` | curl binary, for `/readyz`. |
| `docker_bin` | `docker` | docker binary, for `docker ps` / `docker image inspect`. |
| `wall_cap_s` | `7200` | Watchdog in seconds, 1..7200 (it can only be lowered). |

The shipped `c2a.conf` leaves all five drivers empty: U3.02a's harness on
main is a Rust `PathDriver` trait with no command-line entry point, and
U3.02c is not on main. Fill an entry in once its owner ships a command that
follows the contract.

## Driver contract

- `run.sh` runs each driver as `<command> --n <N>`, one path at a time, in
  the order code, file, ui_save, reallot, dashboard.
- Each stdout line is one of:
  - a sample latency in milliseconds: a non-negative number, integer or
    decimal (`0`, `412`, `87.25`);
  - `ASSERT <name> PASS|FAIL`: a claim/lease check from `04-lld/03-w3.md` §4
    that the harness exposes (`<name>` is `[A-Za-z0-9_.:-]+`).

  Any other line is a failure. stderr is not parsed.
- A non-zero exit means the driver failed.

## Run

1. Preflight, before any driver runs: `GET <core_url>/readyz` must answer 200
   (else "stack not up"), and every one of the five drivers must be set and its
   first word must resolve to an executable (else "driver missing: <path>
   (owner <unit>)", one line per missing path). `/usr/bin/time` (GNU time)
   must exist. Any preflight failure skips the measurement.
2. Image digests: when `/readyz` is 200, `docker ps` lists the images of the
   `compose_project` containers and each becomes `<image>@<sha256 id>`. None
   found is a failure.
3. Measurement: the drivers run one after another under `timeout` (the
   watchdog: what is left of `wall_cap_s`) and `/usr/bin/time` (peak RSS).
   When the watchdog fires the driver is killed, the failure is "cap exceeded:
   wall" and the remaining paths are not run. A driver that fails does not stop
   the next path.
4. Per path: n, p50, p95 and p99, nearest-rank (rank = ceil(q * n / 100)) over
   the samples sorted numerically.

## Pass rules

`pass` is `true` only when all of these hold; each one that fails adds a
one-line reason to `numbers.failures[]`:

- every path has n >= 1,000, and `--n` is >= 1000;
- every driver exits 0 and prints only samples and `ASSERT` lines;
- no `ASSERT ... FAIL` line;
- wall time <= 2 h (7200 s) and peak RSS of the runner and its children
  <= 512 MB;
- p95 per path within NFR-1 / NFR-2: code <= 6000 ms, file <= 15000 ms,
  ui_save <= 300 ms, reallot <= 1500 ms, dashboard <= 1000 ms;
- the config parsed, the preflight passed, image digests were read and the
  commit is known.

p99 is recorded with `p99_label: "non-indicative"` (n >= 1,000; `"indicative"`
below) and is not gated. The exit code is 0 if and only if `pass` is `true`.

## summary.json

Written on every run (atomically: a temp file in `--out`, then rename).

```
{"unit": "U3.12a", "commit": "<git rev-parse HEAD>", "image_digests": ["<image>@sha256:..."],
 "pass": true|false,
 "numbers": {
   "paths": {"code"|"file"|"ui_save"|"reallot"|"dashboard":
               {"n", "p50_ms", "p95_ms", "p99_ms", "p99_label", "p95_target_ms"}},
   "wall_s", "runner_max_rss_mb", "asserts": {"<name>": "PASS"|"FAIL"}, "failures": ["..."]}}
```

A path that did not run has `n`, the percentiles and `p99_label` `null`;
`p95_target_ms` is always the target. `image_digests` is `[]` when the stack
is not up.

## Evidence

`evidence/g7-c2a/`: `summary.json` (written by `run.sh` on the branch, never
edited), `linux.log` and `windows.log` (the `test.sh` run and the `run.sh`
run, each with `exit=<rc>`; Windows runs through WSL2). A product fault found
by a live run goes in `defects/D-540.md` / `D-541.md` (`04-lld/03-w3.md` §2,
`found_by: U3.12a`); the bench does not fix it.

Linux (WSL):

```
cd /mnt/c/toolaah-wt/<id>
bash ops/bench/c2/a/run.sh
```

Windows (pwsh):

```
Set-Location C:\toolaah-wt\<id>
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash ops/bench/c2/a/run.sh"
```

## Self-test

```
bash ops/bench/c2/a/test.sh
```

Runs `run.sh` against the fakes in `fakes/` (`driver`, `curl`, `docker`): no
stack, harness, docker or network. Prints one `PASS <case>` / `FAIL <case>`
line per case and exits non-zero if any case fails. Cases:
`U3_12a_evidence_summary_json_complete`, `AT-NFR-1-a`, `AT-NFR-2-a`,
`U3_12a_stack_not_up`, `U3_12a_driver_missing`, `U3_12a_999_samples`,
`U3_12a_n_below_1000_never_passes`, `U3_12a_assert_fail`,
`U3_12a_driver_exit_nonzero`, `U3_12a_wall_cap`, `U3_12a_help`,
`U3_12a_config_never_executed`.
