# CR-189 (D-669) evidence: live U3.22 `notes::sc15::at_fr_124_b`

All runs are on this PC, WSL2 (`Linux 6.6.87.2-microsoft-standard-WSL2`, Ubuntu 24.04.4, Docker
29.1.3), scratch project `toolaah-cr189` only, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`. Each script edits `compose.test.yml` only for
the run (`name:`, the two `127.0.0.1:55432` lines), and its trap runs `down -v` for
`toolaah-cr189` and `git checkout -- compose.test.yml` (see the end of every `run.log`).

| Folder | Checkout | Script | What | Result |
|---|---|---|---|---|
| `base-single/` | a923e0a6 (unfixed base, a clean clone) | `run.sh`, `CR189_FILTER=notes::sc15::at_fr_124_b` | the test alone, with the row poller | 1/1 pass |
| `base-full/` | a923e0a6 | `run.sh`, `CR189_POLL=0` | full notes suite | 11/12, `at_fr_124_b` 422 "no plan fills the run" (reproduced) |
| `r1-fixed/` | 93d9c4b1 (round 1: R2 + R4 only) | `run.sh`, `CR189_POLL=0` | full notes suite | 11/12, `at_fr_124_b` now 409 `VERSION_STALE` |
| `r1-fixed-2/` | 93d9c4b1 | `run.sh`, `CR189_POLL=0` | full notes suite again | 11/12, the same 409 |
| `r1-u302c/` | 93d9c4b1 | `u302c.sh` (a copy of `evidence/CR-186/run.sh`) | U3.02c, n 200, 440-bar seed | PASS, save p95 9231 us, re-allot p95 14818 us |
| `.` (`run.log`, `toolaah-*.log`) | 21a310d9 (round 2: plus the derived `reallot_state`, D-669-a) | `run.sh`, `CR189_POLL=0` | full notes suite | **12/12** |
| `u302c/` | 21a310d9 | `u302c.sh` | U3.02c, n 200, 440-bar seed | PASS, save p95 7007 us, re-allot p95 14162 us |

`run.sh` is `evidence/CR-169/run.sh` with the project, env names and output dir changed, and the
FR-72 dump replaced by dumps of the `trade`, `allocation`, `bar` (with its receipt's trade) and
`reallot` outbox rows (SQL printed in each log under "## rows after the run"), the outbox totals by
state and attempts, and the core log lines of the re-allot worker. `outbox` has no error column;
the error of each attempt is the core log line `reallot: trade N: <error>`. The two base runs used
the first version of `run.sh`; the fixed runs added the trade `created` column and
`logs --timestamps` (the only differences).

## R1: the failure on the unfixed base (`base-full/`)

The suite runs one test at a time on one database, so earlier tests' trades and bars stay. Trades
4/5 are `at_fr_124_a` (buy, future sale), 6/7 are `at_fr_124_b`, 8/9 are `at_fr_124_c`; each buy
receives one 30 kg bar (bars 1, 2, 3; `receipt_trade` 4, 6, 8). Rows after the run
(`base-full/run.log`, "## rows after the run"):

```
 id | bar_id | trade_id |   state   | pinned | version |  delivery  |   created    |   updated
----+--------+----------+-----------+--------+---------+------------+--------------+--------------
  1 |      1 |        5 | COMMITTED | f      |       1 | 2026-11-27 | 23:12:24.639 | 23:12:24.639
  2 |      2 |        6 | COMMITTED | f      |       1 | 2026-11-27 | 23:12:26.706 | 23:12:26.706
  3 |      3 |        7 | COMMITTED | f      |       1 | 2026-11-27 | 23:12:28.768 | 23:12:28.768

 reallot outbox (trade: state, attempts):  4: NEW 5 | 5: DONE 0 | 6: DONE 0 | 7: DONE 1 | 8: NEW 5
 totals: 20 reallot rows, 16 with attempts > 0
```

- Allocation 1: the **future sale 5** of `at_fr_124_a` (promised 30-11) got bar 1 from its own
  post-COMMIT re-allot on 27-11 (`delivery_date` 27-11 is `Clock::today_ist` at the re-allot's
  `apply`; row 9 `DONE` at attempt 0). The re-allot had no FR-124 check (spec R4).
- Allocation 2: **buy 6** of `at_fr_124_b` got bar 2, the bar received against it, from its own
  create re-allot (row 10 `DONE` attempt 0, 23:12:26.706).
- So when `at_fr_124_b` ran `POST /v1/allotments/run` for sale 7 on 30-11, both 30 kg bars were
  held (bar 3 did not exist yet: it is the receipt of buy 8 in the next test, `at_fr_124_c`). The
  run's snapshot had no free bar, hence 422 "no plan fills the run". The run writes nothing on
  failure, so these rows are also the rows before it.
- Allocation 3: sale 7's re-allot, first infeasible (core log `reallot: trade 7: VALIDATION
  (1001): re-allot infeasible`, then its retry after the 1 s backoff), took bar 3 at 23:12:28.768,
  after `at_fr_124_b` had failed: a retried infeasible re-allot takes a bar another test received.
- Retry storm: `grep -c "re-allot infeasible" base-full/toolaah-core.log` = 56 for 20 rows; trade 2
  alone logged it 9 times, trades 4, 8 to 12 and 14 five times each.

Alone (`base-single/`) the test passes: only its own buy and sale exist, the buy's re-allot ran
before the receipt (infeasible, row 1 `NEW` attempts 1), and sale 2 ended with bar 1.

**Root cause.** Suspect 1 in part, plus a bar taken by another test's re-allot: the bar the run
needed was held by re-allots that should not have taken it. The future sale of the previous test
held bar 1 (re-allot ignored FR-124), and the buy held bar 2. Suspect 2 (the retry storm) is a
defect too: sale 7's retry took the next test's bar. Suspect 3 (the CR-161 future-only rule in the
explicit run) is not the cause: the run's candidate was sale 7, due on 30-11, and it failed only
for lack of a free bar.

## Round 1: the fix and the fixed runs (`r1-fixed/`, `r1-fixed-2/`)

- R4: `Reallot::reallot` skips a sale not due (`future_gate::is_due` on the snapshot's
  `sale_promised_date`): sale 5 now keeps 0 bars (row 9 `DONE`, no allocation, no core line).
- R2: a `VALIDATION` re-allot completes its rows once. Fixed run: 20 `reallot` rows, all `DONE`
  with attempts 0; `select count(*) filter (where attempts > 0) as retried_rows from outbox where
  kind = 'reallot'` = 0, so no row was retried after a `VALIDATION` error (or any other).
  `grep -c "re-allot infeasible" toolaah-core.log` = 1 (trade 4, "final for this trigger"), one
  line for 20 rows. `run-2/` gives the same counts.

`at_fr_124_b` still fails, now with 409 `VERSION_STALE` "trade version changed since the snapshot"
(`pg/commit.rs`), the same in both fixed runs. Rows after the fixed run (`r1-fixed/run.log`):

```
 trade  7 | sell | promised 2026-11-30 | version 2 | created 23:52:36.004
 alloc  1 | bar 1 | trade 6 | COMMITTED | delivery 2026-11-27 | created 23:52:35.998
 alloc  2 | bar 2 | trade 7 | COMMITTED | delivery 2026-11-30 | created 23:52:36.017
```

(A summary of the rows in `r1-fixed/run.log`; `r1-fixed-2/run.log` has the same shape.) Bar 1 was left free by
`at_fr_124_a` (sale 5 skipped, buy 4's re-allot ran before its receipt), and buy 6's create
re-allot took it. Sale 7's own post-COMMIT re-allot applied 13 ms after the sale was created, with `delivery_date`
30-11: it ran after the test had set the fake clock to 30-11, so the sale was due, solved, took
bar 2 and bumped the trade to version 2. The explicit run read version 1 in its snapshot and found
version 2 at its write, hence 409. The test waits for the re-allot with `reallot_done(sale)`, but
`GET /v1/trades/{id}` always reports `reallot_state` `DONE` (defects.md D-669-a), so it moves the
clock and posts the run while the re-allot is still running. The
sale does end with a bar (bar 2) on its delivery day, but not through the explicit run. Fixing the
race needed D-669-a, outside the round-1 owned paths (defects.md D-669-c).

## Round 2: the derived `reallot_state` (`run.log`)

Ruling (Lakshmana 21-12, option (a)): the owned paths were widened by
`crates/toolaah-trade/src/pg/write.rs` and `crates/toolaah-core-bin/src/wire/trades.rs`.
`GET /v1/trades/{id}` (`PgTradeReader`, through `toolaah_alloc::pg::reallot_state`, the function the
re-allot snapshot uses) and `Writer::read` (the same SQL; `toolaah-trade` does not depend on
`toolaah-alloc`) now report `PENDING` while a `reallot` row for the trade at or above its version is
`NEW` or `CLAIMED`, else `DONE`. `cr189_reallot_state_pending_rule_in_both_readers` pins the three
to one rule.

Live U3.22 on 21a310d9 (`run.log`): `test result: ok. 12 passed; 0 failed`, with
`notes::sc15::at_fr_124_b ... ok`. Rows after the run for `at_fr_124_b` (trades 6/7):

```
 trade  6 | buy  | promised 2026-11-27 | version 2 | created 01:37:16.468
 trade  7 | sell | promised 2026-11-30 | version 1 | created 01:37:16.485
 alloc  1 | bar 1 | trade 6 | COMMITTED | delivery 2026-11-27 | created 01:37:16.479
 alloc  2 | bar 2 | trade 7 | COMMITTED | delivery 2026-11-30 | created 01:37:16.754
```

Sale 7's own re-allot (row 11) ran on 27-11 and skipped the not-due sale (version stays 1), and
`reallot_done(sale)` waited for it. The delivery-day `POST /v1/allotments/run` then gave the sale
the free bar 2 at 01:37:16.754, 269 ms after the sale was saved, with `delivery_date` 30-11. Buy 6
still took bar 1 through its create re-allot (D-669-b, the residual business call).

No retry storm: `## reallot outbox totals` in `run.log` shows 20 `reallot` rows, all `DONE` at
attempts 0 (`retried_rows` 0), and `grep -c "re-allot infeasible" toolaah-core.log` = 1.

## U3.02c (`u302c/`)

Round 2 (21a310d9), after the trade read path changed, `u302c/run.log`:
`test latency_ui::ui::live::u3_02c_real_clock ... ok`, `u302c Save: ... valid n 200 ... p95 7007
us`, `u302c Reallot: ... valid n 200 ... p95 14162 us`, 440 bars seeded, 400 COMMITTED
allocations, 800 `reallot` rows all `DONE`, latency outcomes `ok` 600 (re-allot) and 800
(`ui_save`), `noop` 73, `result: PASS`. Both p95 are under 1.5 s.

Round 1, `r1-u302c/run.log`: `test latency_ui::ui::live::u3_02c_real_clock ... ok`, `u302c Save: ... valid n
200 ... p95 9231 us`, `u302c Reallot: ... valid n 200 ... p95 14818 us`, 440 bars seeded, 400
COMMITTED allocations, 800 `reallot` rows all `DONE`, 0 duplicates, at most 2 rows per trade,
latency outcomes `ok` 600, `noop` 48. Both p95 are under 1.5 s. Its trades are buys, which re-allot
as before.
