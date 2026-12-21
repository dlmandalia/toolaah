# CR-194 defects (2026-12-21)

All numbers below come from the one real run in `linux.log` (`summary.json`, `pg_locks.txt`):
`bash evidence/CR-194/run.sh` on PostgreSQL 16.16 (`postgres:16`, `track_commit_timestamp=on`),
WSL2 Ubuntu 24.04, debug test profile, `--test-threads=1`. The run exits 101: `gate_close_20`
fails on the invariant, not on its cap.

## D1: gate close invariant fails, a late handoff commits CLAIMED at the pre-close `gate_version`

`bench::gate_close_20` asserts, per sample, that no handoff whose COMMIT is after the close COMMIT
is `CLAIMED` with the pre-close `gate_version` (`04-lld/06-delta-v032-txn.md` line 23: "no party
send whose handoff COMMIT is after the close COMMIT"). It fails in 111 of 220 samples (20 warm-up +
200 timed):

| | Count |
|---|---|
| samples | 220 |
| in-flight handoffs (20 per sample) committed after the close | 0 |
| late handoffs (1 per sample) `CLAIMED` at the pre-close `ver` | 144 |
| of those, committed after the close COMMIT (violations) | 111 |
| late handoffs held `HELD_GATED` (read the CLOSED row) | 76 |
| rows committed after the close (76 held + 111 violations) | 187 |

(`CR194-NOTE` line in `linux.log`: `late_claimed` 144, `late_held` 76, `rows_committed_after_close`
187, `invariant_violations` 111.)

The 20 handoffs that hold the gate FOR SHARE when the close starts always commit first: the close's
`FOR UPDATE` waits for them. The violations are all late handoffs, started after `pg_stat_activity`
shows the close waiting on its lock. This is the case the spec's Assumptions name: under READ
COMMITTED, the late handoff's `SHARE_GATE` (`... WHERE key = 'outbound_gate' ORDER BY ver DESC
LIMIT 1 FOR SHARE`, `crates/toolaah-outbox/src/pg/handoff.rs`) takes its snapshot before the close
commits, so it finds the old `ver` row and queues behind the close's row lock. When the close
commits, PostgreSQL re-checks that row, which the close locked but did not change, grants the
share lock and returns the old `ver`. The new `ver + 1` CLOSED row is not in the statement's
snapshot. `GATE_OPEN` then reads the old row as OPEN, and the handoff stamps `CLAIMED` with the old
`gate_version` and commits after the close.

Not fixed here: `crates/toolaah-outbox/src/**` is out of scope, and so is fixing a gate-close
invariant failure (spec, Out of scope). The approver accepted CR-194 with D1 open (feedback,
2026-12-21). The fix is follow-up CR-200, #946 (`depends_on: [#935]`): after the FOR SHARE lock
returns, re-read the latest `outbound_gate` `ver` in a new statement (a new READ COMMITTED
snapshot) in `crates/toolaah-outbox/src/pg/handoff.rs` and fail closed on a mismatch, then re-run
`evidence/CR-194/run.sh` to 0 violations. The test is not relaxed: the late handoff, the assertion,
the cap and the commit-order source stay as specified, so `summary.json` records
`gate_close_20` `failures: 111`, `pass: false`.

## D2 (CR-072): `party_send_switch` FOR SHARE still fails as `toolaah_app`, so the timed rows are DO pack

`evidence/CR-072/defects.md` D2 is still open: `party_send_switch` has SELECT only for `toolaah_app`
(`contracts/sql/0219_toolaah_app_grants.sql`), and PostgreSQL needs UPDATE for a `FOR SHARE` row
lock, so `PgHandoffStore::read_gate` with any party fails `42501` as `toolaah_app`. Every timed
handoff is therefore an FR-118 DO-pack row (`do_pack = true`): the gated path locks only the
global gate FOR SHARE and no switch row. The `t6_release` and `gate_close_20` numbers do not
include the per-party `SHARE_SWITCH` reads. The grant is outside this CR (`contracts/**`); follow-up
CR-200, #946, adds it in `contracts/sql/0228_party_send_switch_for_share_grant.sql`.

## Budgets

No budget misses its cap in this run:

| Budget | n | p50 ms | p95 ms | p99 ms | max ms | failures | cap ms | pass |
|---|---|---|---|---|---|---|---|---|
| `t5_t6` | 200 | 10.46 | 24.93 | 42.18 | 123.99 | 0 | 50 | true |
| `t6_release` | 200 | 8.75 | 12.70 | 18.17 | 56.02 | 0 | 55 | true |
| `gate_close_20` | 200 | 13.66 | 20.97 | 30.79 | 46.98 | 111 | 100 | false |

`gate_close_20`'s close timings are inside the cap; its `pass` is false only because of the D1
failures. `t5_t6` p99 is 42.18 ms against 50 ms, with a 123.99 ms max. The host ran other factory
jobs during the run, so these debug-profile numbers carry that load.

## Lock order

Both lock-order results are as specified: `lock_order_forward` 240 txns on 8 workers, 0 `40P01`,
0 `55P03`; `lock_order_inverted` 20 of 20 runs end in a conflict (40 `55P03`, 0 `40P01`; the 1 s
`lock_timeout` fires before the 1 s `deadlock_timeout`), never both committed.
