# U3.02b W2/W3 mock evidence (G7 deferral, 17-12)

This folder holds **W2/W3 mock evidence** under Indrajit's G7 ruling on U3.02b of 17-12. The
real-clock U3.02b run is **deferred, not waived**: it is not here.

- **W4 is still owed.** Before Codex cloud or Qwen local is turned on, a real-clock U3.02b run is
  needed: n >= 200, p50/p99, cold + warm, and Indrajit's sign-off. Its files are
  `summary.json`, `linux.log` and `windows.log`; none is written here, so the gate
  `U3_02b_evidence_summary_json_complete` stays red.
- **What ran.** W2: 200 `POST /v1/extract` calls, one at a time, to the test-stack adapter with
  the U3.01 `mock` provider; our overhead = (t4 - t3) - (attempts[0].ms - queue_ms) * 1000.
  W3: 200 runs each of a 30 s mock delay and a hang (`delay_ms` 4294967295) on a second adapter
  in the scratch project, each ending as `timeout` at the 5450 ms window, with an adapter
  `mock:ok` probe and a core `/healthz` probe during every wait, and a leak check.
- **Only t3/t4 were measured.** Core has no AI fallback on this base
  (`crates/toolaah-wa-flow/src/inbound_flow/mod.rs`: "Not implemented yet: the AI fallback"),
  so no WA message reaches the adapter. t0..t2 and t5..t7 (core render included) are not
  measurable and are not in the numbers.
- **Budget rows used.** `04-lld/01-budgets-edge.md` row M29: own overhead p50 2 ms, p99 10 ms,
  max 50 ms; cloud window 5.45 s (W3 band 5450..5500 ms). `04-lld/02-w2-wiring.md` row U2.09:
  core `/healthz` max 2.5 s. `04-lld/03-w3.md` §5 row U3.02b: run cap 1 h.
- **Leak tolerance** (fixed in code before the run): process count equal to baseline, threads
  <= baseline + 2, VmRSS <= baseline + 16 384 KiB, read from the W3 container; then two
  concurrent `mock:ok` calls must both be `ok` with `queue_ms` 0 and no `busy` attempt.
- **Leak reading rule (CR-190).** Every reading runs `docker top` before `docker exec`, so the
  reader's own exec is never counted. After the 200 runs of each W3 case the process count is
  read 13 times, 5 s apart, from 15 s to 75 s after the last run, each with its full
  `docker top` rows in the log. Processes pass only when the last 3 readings all equal the
  baseline (`leak_processes_delta` is the 75 s count minus the baseline). Threads and VmRSS are
  read at the 15 s reading with the tolerances above. No row is filtered from the count.
- **W3 healthcheck off (CR-191).** The W3 container ran with its Docker healthcheck disabled. The
  runner first starts it by `compose run` with `evidence/CR-191/compose.w3.override.yml`
  (`healthcheck.disable: true`); this run used `docker run --no-healthcheck` (same image, name, port, mounts and args), as the `compose run` container did not give exactly `{"Test":["NONE"]}`.
  (`docker inspect` `.Config.Healthcheck`: `{"Test":["NONE"]}`). Why: `docker top` listed the 5 s
  `node -e fetch(...)` healthcheck exec of the `toolaah-ai-adapter` service as a container
  process (CR-190 D1). The rule "processes equal to baseline" and all tolerances are unchanged.
- **Commit:** `08b89657510fe0e097b8ef4f772a86691b80115b`
- **Image digests** (toolaah-ai-adapter:test, toolaah-core:test): `sha256:cc46510ea8ff9e3d629ca03cfa68d380cf0b1e288759b3c047275a7033f80e4c sha256:16c91a719ac9efb3b327a7fb3d4c19ea55dd868e4a637738f8e891ed31c97288 `

Files: `w2w3-summary.json` (written by the test from the run), `w2w3-linux.log` (the run's
test output). Run log, stack and W3 adapter logs: `evidence/CR-191/` (`run.log`, `stack.log`,
`w3-adapter.log`; runner `evidence/CR-191/run.sh`).
