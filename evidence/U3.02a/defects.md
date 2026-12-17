# U3.02a defects and open items

The harness (`tests/e2e/latency/lib/**`) and the code and file suites (`tests/e2e/latency/code_file/**`) run
on the deterministic sample-timings driver. Per the Lakshmana ruling of 11-12 (job 170 feedback-1),
`U3_02a_evidence_summary_json_complete` is `#[ignore]`d and no run evidence (`linux.log`, `windows.log`,
`summary.json`) is committed here yet.

| # | What | Owner |
|---|---|---|
| (a) | U3.02a real-clock run. The real-clock `PathDriver` now exists: `tests/e2e/latency/code_file/real_clock.rs` (`RealClockDriver`, live test `code_file::live::at_nfr_1_a_real_clock`, CR-172). A Linux run on a scratch project gave the code path n 200, p95 510 ms (pass) and the file path `Unsupported(File)`: see `evidence/CR-172/`. Still missing: the file-path wiring (the bridge forwards no `media_ref` and the WA flow reads none; `evidence/CR-172/defects.md` row 1), then the operator's run on Linux and Windows with n >= 200 per path, committing `linux.log`, `windows.log` and `summary.json` here and dropping the `#[ignore]` on `U3_02a_evidence_summary_json_complete`. | operator; file path: M24/M31 product issue |
| (b) | Latency stamp unit: settled, µs (#825, ruled doc-only, Option 1). `contracts/sql/0013` t0..t7 are µs; the harness (`Sample::e2e_us`, ms rounded up for the gate) and the real-clock driver work in µs. The ports `LatencyRow` doc fix is a separate doc-only change and does not block. | settled |
