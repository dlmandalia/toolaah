# U3.02a defects and open items

The harness (`tests/e2e/latency/lib/**`) and the code and file suites (`tests/e2e/latency/code_file/**`) run
on the deterministic sample-timings driver. Per the Lakshmana ruling of 11-12 (job 170 feedback-1),
`U3_02a_evidence_summary_json_complete` is `#[ignore]`d. `linux.log` and `summary.json` come from the CR-180 Linux run
(`evidence/CR-180/`); `windows.log` is not committed yet.

| # | What | Owner |
|---|---|---|
| (a) | U3.02a real-clock run. The real-clock `PathDriver` drives both paths: `tests/e2e/latency/code_file/real_clock.rs` (`RealClockDriver`, live test `code_file::live::at_nfr_1_a_real_clock`; code CR-172, file path CR-180). The file sample posts one GOWA `document` webhook for the stub-served `statics/media/packing_list.pdf` (CR-177). Linux run on scratch project `toolaah-cr180`, commit `0991cfe8`, with the code-path party seed: code n 200, p50 495 ms, p95 508 ms, max 512 ms, all 200 `👍` bookings; file n 200, p50 484 ms, p95 498 ms, max 2,272 ms, all 200 `File read: ...`; `pass: true`. See `evidence/CR-180/`. `linux.log` and `summary.json` here are copies of that run. Still missing: `windows.log` from an operator Windows run, after which the `#[ignore]` on `U3_02a_evidence_summary_json_complete` can go. t1..t6 stay unmeasured (`evidence/CR-180/defects.md` row 2). | operator (Windows run) |
| (b) | Latency stamp unit: settled, µs (#825, ruled doc-only, Option 1). `contracts/sql/0013` t0..t7 are µs; the harness (`Sample::e2e_us`, ms rounded up for the gate) and the real-clock driver work in µs. The ports `LatencyRow` doc fix is a separate doc-only change and does not block. | settled |
