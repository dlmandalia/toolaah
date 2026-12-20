# CR-190 (D-670): U3.02b W3 leak reading, settle-stable process count, rerun

**Result: FAIL** (`run.log` ends `result: FAIL`, 1 violation: `w3 delay: leak: processes 2 -> 1`).
`evidence/U3.02b/` is left unchanged (it still holds the passing 17-12 run). The run was made once
and was not repeated. The findings are in `defects.md`.

**What the extra process was.** The extra row was the Docker healthcheck of the
`toolaah-ai-adapter` service, `node -e fetch('http://127.0.0.1:8080/healthz')...` (PID 621098,
PPID 601135), which Docker runs inside the W3 container every 5 s (`compose.test.yml`
`healthcheck.interval: 5s`). Its PPID 601135 is the adapter's own parent, not the adapter
(PID 601161), so it is not a child of the adapter and it is not the reader's `cat`. In this run it
was in the **delay baseline** reading, not in an after-run reading.

## Run

- Commit: `b1079e2dc624d074b465ebab07c272e867f1a740` (branch `factory/430-cr-190-d-670`, origin/main
  a923e0a6 plus the CR-190 test-only change). Images built from that checkout: toolaah-ai-adapter:test
  `sha256:cc46510ea8ff9e3d629ca03cfa68d380cf0b1e288759b3c047275a7033f80e4c`, toolaah-core:test
  `sha256:1f7133c557affb5112b5cf8097cc759ae3daa5ad4288cd938bfb771e3f99e646`.
- Runner: `bash evidence/CR-190/run.sh 2>&1 | tee evidence/CR-190/run.log`, under
  `flock /home/dipen/.toolaah-factory/live-u322.lock`, scratch project `toolaah-cr190`.
- Host before the run: Linux 6.6.87.2-microsoft-standard-WSL2, Ubuntu 24.04.4, 16 CPUs, WSL memory
  31 GiB total with 27 GiB available, 1-min load 6.42. The load went up to about 10 during the run
  because other jobs were running. It stayed under the CLAUDE.md limit of 14, and free RAM stayed over
  8 GiB, so the host was not overloaded.
- Wall time: 2 492 741 ms (cap 3 600 000).
- Teardown: the trap removed the W3 container, ran `down -v` on `toolaah-cr190` only and restored
  `compose.test.yml`. `git status --porcelain -- compose.test.yml` and
  `docker compose -p toolaah-cr190 ps -a` were both empty.
- Files: `run.log` (whole run), `stack.log` (scratch stack logs), `w3-adapter.log` (`docker logs`
  of the W3 container, 0 lines: the adapter wrote nothing to stdout or stderr), `red-run.log` (the
  new self-tests on a stub before the code was written: 7 of 12 fail).

## W2 (n = 200, `mock`, test-stack adapter)

failures 0; overhead p50 1776 us, p99 2389 us, max 2539 us; provider p50 800 ms, p99 806 ms. W2 passed.

## W3

| case | runs | wall max ms | adapter probe max ms | core probe max ms | threads | VmRSS KiB | processes base | 15 s | 30 s | 60 s | 75 s | permit |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| delay | 200 | 5456 | 9 | 5 | 17 -> 17 | 4608 -> 4864 | **2** | 1 | 1 | 1 | 1 | ok |
| hang | 200 | 5458 | 10 | 5 | 17 -> 17 | 4864 -> 4864 | 1 | 1 | 1 | 1 | 1 | ok |

All 13 readings (15, 20, ..., 75 s) were 1 for both cases. Every run of both cases ended `timeout`
inside the 5450..5500 ms band, with both probes fast.

Baseline `docker top` rows:

- delay (processes=2):
  - `dipen 601161 601135 ... /usr/local/bin/toolaah-ai-adapter --config /etc/toolaah/site.toml --prompts /etc/toolaah/prompts --mock-fixtures /etc/toolaah/cr174-fixtures`
  - `dipen 621098 601135 50 21:49 ... node -e fetch('http://127.0.0.1:8080/healthz').then(r=>process.exit(r.status===200?0:1),()=>process.exit(1))`
- hang (processes=1): `dipen 601161 601135 ... /usr/local/bin/toolaah-ai-adapter ...` only.

Each reading from 15 s to 75 s, in both cases, listed only PID 601161, the adapter.

## Reading

- The swapped reading order (`docker top` before `docker exec`) worked. No reading listed a `cat`.
- The settle rule held in both cases: the last 3 readings, and in fact all 13, were equal to 1. The
  only violation comes from the **baseline**. The healthcheck exec was listed at that moment, so the
  baseline was 2, and the unchanged rule "after.processes == base.processes" reports `2 -> 1`.
- The healthcheck runs every 5 s, and the leak reading counts every row that `docker top` lists.
  This is very likely the cause of the CR-174 failure as well, where the hang case read `1 -> 2` at
  the 15 s reading and showed 1 again later. That run printed no rows, so this is not proven.
- No process stayed or grew over the runs. The adapter did not leak in this run.
- The rule, the tolerances and the baseline reading were not changed after the run. Fixing this
  needs a new CR, see `defects.md`.
