# CR-191 (D-671): U3.02b W3 one-off container with its healthcheck off, rerun

**Result: PASS** (`run.log` prints `result: PASS`, then the trap's cleanup output; 0 violations).
`evidence/U3.02b/` was written from this run (`w2w3-summary.json`, `w2w3-linux.log`, `README.md`).
The run was made once.

**How the healthcheck was turned off.** The runner first started the W3 container by
`docker compose -p toolaah-cr191 -f compose.test.yml -f evidence/CR-191/compose.w3.override.yml
--profile full run -d --no-deps ...`. Docker stored the override as
`{"Test":["NONE"],"Interval":5000000000,"Timeout":5000000000,"Retries":12}`: the test is `NONE`
(off), but compose keeps the interval, timeout and retries from `compose.test.yml`, so the output
was not exactly `{"Test":["NONE"]}`. As spec req 4 says, the runner then removed that container and
used the **fallback**: `docker run -d --no-healthcheck` with the image `toolaah-ai-adapter:test`,
the name `toolaah-cr174-w3-adapter`, the network `toolaah-cr191_default`,
`-p 127.0.0.1:18084:8080`, the three service mounts plus the fixtures mount, and the same args.
The healthcheck line for the container that was measured:

```
$ docker inspect --format '{{json .Config.Healthcheck}}' toolaah-cr174-w3-adapter
{"Test":["NONE"]}
w3 healthcheck off: {"Test":["NONE"]} (no-healthcheck)
```

## Run

- Commit: `08b89657510fe0e097b8ef4f772a86691b80115b` (branch `factory/431-cr-191-d-671`, origin/main
  62d9eefd plus the CR-191 runner). Images built from that checkout: toolaah-ai-adapter:test
  `sha256:cc46510ea8ff9e3d629ca03cfa68d380cf0b1e288759b3c047275a7033f80e4c`, toolaah-core:test
  `sha256:16c91a719ac9efb3b327a7fb3d4c19ea55dd868e4a637738f8e891ed31c97288`.
- Runner: `bash evidence/CR-191/run.sh 2>&1 | tee evidence/CR-191/run.log`, under
  `flock /home/dipen/.toolaah-factory/live-u322.lock`, scratch project `toolaah-cr191`.
- Host before the run: Linux 6.6.87.2-microsoft-standard-WSL2, Ubuntu 24.04.4, 16 CPUs, WSL memory
  31 GiB total with 28 GiB available, load 3.80 / 5.43 / 9.04 (1, 5, 15 min). Under the CLAUDE.md
  limits (1-min load 14, free RAM 8 GiB).
- Stack: `up -d --wait` exit 0, every service healthy; core `/healthz` probes all ok.
- Wall time: 2 492 011 ms (cap 3 600 000).
- Teardown: the trap removed the W3 container, ran `down -v` on `toolaah-cr191` only (exit 0) and
  restored `compose.test.yml`. `git status --porcelain -- compose.test.yml` and
  `docker compose -p toolaah-cr191 ps -a` were both empty, and `docker ps -a --filter
  name=toolaah-cr174-w3-adapter` printed the header only.
- Files: `run.log` (whole run), `stack.log` (scratch stack logs, 157 lines), `w3-adapter.log`
  (`docker logs` of the W3 container, 0 lines: the adapter wrote nothing to stdout or stderr).

## W2 (n = 200, `mock`, test-stack adapter)

failures 0; overhead p50 1461 us, p99 3861 us, max 5309 us; provider p50 800 ms, p99 801 ms. W2 passed.

## W3

| case | runs | wall max ms | adapter probe max ms | core probe max ms | threads | VmRSS KiB | processes base | 15 s | 30 s | 60 s | 75 s | permit |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| delay | 200 | 5453 | 2 | 2 | 17 -> 17 | 4480 -> 4608 | 1 | 1 | 1 | 1 | 1 | ok |
| hang | 200 | 5453 | 2 | 2 | 17 -> 17 | 4608 -> 4736 | 1 | 1 | 1 | 1 | 1 | ok |

All 13 readings (15, 20, ..., 75 s) were 1 for both cases (`process readings [1, 1, 1, 1, 1, 1, 1,
1, 1, 1, 1, 1, 1] (baseline 1, after.processes 1): settle rule ok`). Every run of both cases ended
`timeout` inside the 5450..5500 ms band. The probes are maxima over both cases (the test prints one
adapter and one core max per case, both 2 ms). The permit check was
`ok (2 x ok, queue_ms 0, no busy)` in both cases. Summary deltas: `leak_processes_delta` 0,
`leak_threads_delta` 0, `leak_rss_delta_kib` 128.

Baseline `docker top` rows (delay and hang, processes=1):

- `dipen 2317616 2317591 0 02:00 ? 00:00:00 /usr/local/bin/toolaah-ai-adapter --config /etc/toolaah/site.toml --prompts /etc/toolaah/prompts --mock-fixtures /etc/toolaah/cr174-fixtures`

Every reading from 15 s to 75 s, in both cases, and the runner's own after-run `docker top`, listed
only PID 2317616, the adapter. `grep -c "node -e fetch" evidence/CR-191/run.log` is 0.

## Reading

- With the healthcheck off, `docker top` listed only the adapter in every W3 reading. The CR-190
  D1 row (`node -e fetch(...)`) is gone, and the unchanged rule "processes equal to baseline"
  passed on both cases.
- The leak rule, the settle rule, the tolerances and `compose.test.yml` were not changed.
- `healthcheck.disable: true` in a compose override does not give exactly `{"Test":["NONE"]}` on a
  `compose run` container when the base service sets interval, timeout and retries. The fallback
  `--no-healthcheck` does.
