# CR-173 defects and open items (U3.02c real-clock run)

Run: `evidence/CR-173/run.sh` on the scratch compose project `toolaah-cr173`, commit
`4c52252efaa2dc02991dda83e3f2349e25d6a5ec`, Linux (WSL2) only. Output in `run.log`, summary in
`summary.json` (`pass: false`), compose logs in `compose.log`. Save and dashboard ran 200 attempts
each with 0 incomplete; re-allot returned `Unsupported(Reallot)` and the run failed with
`TooFewSamples { flow: Reallot, n: 0 }`. `evidence/U3.02c/` was not written.

| # | What | Owner |
|---|---|---|
| (a) | Re-allot G7 points (`t_commit`, `t_pickup`, `t_solve0`, `t_solve1`, `t_alloc_commit`, `t_visible`) are not recorded on the stack. `contracts/sql/0013_setting_metric.sql` has the `metric_latency` columns and `crates/toolaah-metrics/src/metrics/latency.rs` can insert them, but no product code calls `Metrics::latency` (the only callers are `crates/toolaah-metrics/src/pg/store.rs` and the mock in `crates/toolaah-core-bin/src/test_mode.rs`). The re-allot paths `crates/toolaah-core-bin/src/workers/reallot.rs` and `crates/toolaah-alloc/src/reallot/mod.rs` stamp no pickup, snapshot, solve or alloc-commit point. `metric_latency` also has no trade or message key, so a row could not be matched to a sample. The driver (`tests/e2e/latency/ui/real_clock.rs`, `HttpCore::reallot_points`) therefore returns `Unsupported(Reallot)` and the run fails. | product (M12/M35) |
| (b) | Save t2 -> t6 M35 points are not recorded (same `metric_latency` table, no caller), so `RunInput.save_us` ("t2 -> t6" in `tests/e2e/latency/ui/mod.rs`) is filled with client-side request sent -> response read on `PATCH /v1/trades/{id}`, loopback connect included. Dashboard is timed the same way on `GET /v1/dashboard`. The run log states this. | product (M35) |
| (c) | U3.02c cannot be closed until (a) is fixed and a passing Linux and Windows run exists: `U3_02c_evidence_summary_json_complete` in `tests/e2e/latency/ui/tests.rs` stays `#[ignore]`d and `evidence/U3.02c/{linux.log,windows.log,summary.json}` stays empty. | product (M12/M35), then operator |
| (d) | The UI's `createTrade` fixture (`tests/e2e/ui/lib/api.mjs`) sends `trade_type: "standard"`, which core rejects with 422 `{"path":"trade_type","rule":"unknown"}`: the FR-104 list in `crates/toolaah-trade/src/create/rules.rs` is `NORMAL` and `INCOMPLETE`. The first run (`run-1-trade-type-422.log`) used the fixture value and got 200 incomplete saves (setup 422), dashboard n 200. The driver now sends `NORMAL`; the second run is the one recorded in `run.log` and `summary.json`. `tests/e2e/ui/**` is read-only for this job. | U3.03 UI suite (holdout-writer) |
| (e) | The stack seeds no `legal_entity` and core has no create route, but `PartyCreate.legal_entity_id` is required. `run.sh` inserts one master row (`U302C LKS`) through `docker compose exec ... psql` and passes its id as `U302C_LEGAL_ENTITY_ID`; the counterparty itself is created through `POST /v1/parties`. | M00 contracts / test seed (`tests/site/seed.sql`) |

Gates in the recorded run (`run.log`, `summary.json`): save n 200, p50 6,959 µs, p95 8,478 µs
(limit 240,000), p99 9,804 µs (limit 300,000), max 10,244 µs (hard cap 1,500,000): pass. Dashboard
n 200, p50 2,201 µs, p95 2,772 µs (limit 1,000,000), p99 3,104 µs, max 7,200 µs (hard cap
3,000,000): pass. Re-allot n 0: `TooFewSamples` (row (a)). No save or dashboard gate failed.
