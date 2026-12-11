# U3.01 defects and open items

The report generator (`tests/e2e/report/**`) is implemented and its report-rule and AT tests run green.
Per the Lakshmana ruling of 11-12 (job 168 feedback-1), `U3_01_evidence_summary_json_complete` is
`#[ignore]`d and no run evidence (`linux.log`, `windows.log`, `report.md`, `summary.json`) is committed
here yet.

| # | What | Owner |
|---|---|---|
| (a) | U3.01 real replay evidence deferred to PC-stack run; owner: operator. That run drives the U2.22 replay runner over the U2.21 corpus on the U2.00 stack, takes the GC-10 shadow-diff input, commits `linux.log`, `windows.log`, `report.md` and `summary.json` here, and drops the `#[ignore]` on `U3_01_evidence_summary_json_complete`. | operator |
