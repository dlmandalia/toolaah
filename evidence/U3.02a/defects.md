# U3.02a defects and open items

The harness (`tests/e2e/latency/lib/**`) and the code and file suites (`tests/e2e/latency/code_file/**`) run
on the deterministic sample-timings driver. Per the Lakshmana ruling of 11-12 (job 170 feedback-1),
`U3_02a_evidence_summary_json_complete` is `#[ignore]`d and no run evidence (`linux.log`, `windows.log`,
`summary.json`) is committed here yet.

| # | What | Owner |
|---|---|---|
| (a) | U3.02a real-clock run deferred: needs WA inbound wiring (#460), full-profile images and PC stack; owner: operator. When done, add the real-clock `PathDriver` under `tests/e2e/latency/code_file/`, commit `linux.log`, `windows.log` and `summary.json` here, and drop the `#[ignore]` on `U3_02a_evidence_summary_json_complete`. | operator |
| (b) | Latency stamp unit undecided: `contracts/sql/0013` says t0..t7 are µs, the ports `LatencyRow` doc says ms. The harness assumes µs (`Sample::e2e_us`, ms rounded up for the gate). Must be settled before the real run in (a); it does not block this slice. | M00 contracts (Lakshmana) |
