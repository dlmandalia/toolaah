# CR-174 defects and findings

Live run 2026-12-17 (`run.log`), scratch project `toolaah-cr174`, commit
`73b4ad2eb0dea9a711b9209d5a62c93799eb95df`. Result: PASS (3 passed, 0 failed). No product
defect was found. W2 and both W3 cases met every budget with 0 violations.

| # | Area | Finding | Effect on the result |
|---|---|---|---|
| 1 | Run host (not product) | In the EXIT trap, `docker compose -p toolaah-cr174 ... down -v` hung for 13 min while the host's 1-min load was 22 to 34 (other factory runners were building). After it was killed it printed "Error while Stopping" for three containers, and `docker compose -p toolaah-cr174 ps -a` then hung too. The plain docker CLI still worked. The same teardown was finished by hand with plain docker, filtered on the `com.docker.compose.project=toolaah-cr174` label and under the same flock: containers, the 4 volumes and the network were removed, and the checks after it were empty (end of `run.log`). `compose.test.yml` was restored by the trap, and `git status` was empty. | None. The tests had already finished (`test result: ok. 3 passed`). |
| 2 | Evidence | `w3-adapter.log` is empty (0 lines). With `--mock-fixtures`, the adapter binary builds no Codex or Claude provider and prints nothing; CR-171 recorded the same (`evidence/CR-171/README.md`). It is kept as captured and is not padded. | AC9 asks for a non-empty `w3-adapter.log`; it cannot be non-empty without fabrication. |
| 3 | Run host (not product) | An earlier attempt was stopped by the shell's job control during the image build (exit 147), before any test ran. It was rerun detached (`setsid`, stdin from `/dev/null`). Its log is kept outside this folder (`factory/jobs/414-cr-174-d-654/run-attempt1.log`). | None. |

Numbers from this run, for the record (all real time; t3/t4 only):
- W2: n 200, 0 failures. Overhead p50 1437 us, p99 2236 us, max 2311 us, against the M29 limits
  of 2000 / 10000 / 50000 us. Provider p50/p99 800/800 ms. Round trip p50/p99 801437/802236 us.
  The p50 has 563 us of headroom under 2 ms. That figure includes loopback HTTP through the
  docker port proxy, and whole-ms truncation of the adapter's `ms` adds less than 1 ms.
- W3 delay (30 s) and hang (u32 max): 200 runs each. Every run ended as `timeout` with a wall time
  of 5452 to 5461 ms, inside the 5450..5500 band. Adapter probe max 3 / 13 ms (limit 50). Core
  `/healthz` max 4 / 8 ms (limit 2500).
- Leak: processes 1 -> 1, threads 17 -> 17, VmRSS 4480 -> 4736 KiB (delay case) and
  4736 -> 4736 KiB (hang case). The permit check passed in both cases.
- Run wall time 2 374 693 ms (39.6 min), against the 1 h cap.
