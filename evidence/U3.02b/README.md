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
  <= baseline + 2, VmRSS <= baseline + 16 384 KiB, read from the W3 container after a 15 s
  settle; then two concurrent `mock:ok` calls must both be `ok` with `queue_ms` 0 and no
  `busy` attempt.
- **Commit:** `73b4ad2eb0dea9a711b9209d5a62c93799eb95df`
- **Image digests** (toolaah-ai-adapter:test, toolaah-core:test): `sha256:fcee548c3244b084df9f26acc08c9031b7a05bf421f578eaee5a70784aa99966 sha256:0836ce1e0b767fe265a6d60a69952aebfaecb43a6432baab65e40133d5b2aa54 `

Files: `w2w3-summary.json` (written by the test from the run), `w2w3-linux.log` (the run's
test output). Run log, stack and W3 adapter logs: `evidence/CR-174/`.
