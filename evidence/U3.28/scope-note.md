# U3.28 scope note (slice 1 of issue #376)

This pull request covers, of the final G7 conditions in `04-lld/08-delta-v042-table.md` §5:

- **Condition 1:** the booking_post model `ops/model-check-booking/` (P1-P14 plus `EDGES` and `F8`,
  the broken variants of table §3 each failing a named property; actions include re-ack after
  POSTED/DROPPED, stale `/fail` and `/unknown`, classify-fail, and the late ack on an UNKNOWN row
  (R2-1)).
- **Condition 4, raw-SQL and `tgenabled` part only:** `crates/toolaah-outbox/tests/raw_sql_constraints/`
  runs R1-R25 as `toolaah_app` (R23 as two tests per C-R3-T2, R24 TRUNCATE, R25 DISABLE TRIGGER; R18
  also as `toolaah_ops`) and checks `pg_trigger.tgenabled = 'O'` for the nine 0205 guard triggers.
  The rest of condition 4 (generic sweeper and bridge re-fetch never requeue a booking row) is U2.49.

It does **not** cover, and leaves to follow-up issues in the same owned paths:

- **Condition 3:** `booking_races` ×100 (`crates/toolaah-outbox/tests/booking_races/**`).
- **Condition 6:** pg_locks per transaction, the path-aware lock lint and the runtime no-socket test.
- **Condition 7:** the benches `bench_ack_post_txn`, `bench_intent_txn`, `bench_confirm_to_held`,
  `bench_burst20_booking` (`ops/bench/booking_post/**`).

Gaps and notes:

- Table §3 also lists the "v042b :34" broken variants. `03-hld-delta-v042b.md` is not in the
  repository, so that list cannot be read; the model builds the explicit list of table §3 (R3-3,
  L1-L5, L8, L9, R2-1). See `ops/model-check-booking/README.md`.
- Every R-test rejected as data §3 and the 0205 rule tokens specify; no guard defect was found, so
  there is no `defects.md`.
- The raw-SQL target needs a PostgreSQL 16 superuser URL in `TOOLAAH_TEST_PG_URL` and is not part of
  `cargo test --workspace` or `factory/checks.sh` (the `postgres` feature is off there).
