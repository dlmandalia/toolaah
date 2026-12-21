# CR-193 defects

## D1: the M12 due-scan queries miss the 50 ms p99 budget on the 5-year dataset

**Status:** open, owned by CR-199 (#945, `depends_on: [#934]`). CR-193 records the baseline only.

`DUE_SELL_TRADES` (`crates/toolaah-alloc/src/pg/future_gate.rs`), `CANDIDATES` and `NOT_DUE_UNTIL`
(`crates/toolaah-alloc/src/pg/commit.rs`) are all over the G7 M-3 budget of p99 <= 50 ms on the seeded
5-year dataset (60,000 trades, about 140,000 allocations, 137,000 bars). The measured numbers are in
`summary.json` (`budget_p99_ms: 50`, `budget_met: false`, `final_pass: false`) and the plans in
`explain.txt`.

**Root cause.** All three queries join `trade` to `trade_delivery_v`
(`contracts/sql/0216_trade_delivery_v_net.sql`). The view is `trade` LEFT JOIN

```sql
(SELECT al.trade_id, ... FROM allocation al LEFT JOIN bar b ON ... GROUP BY al.trade_id)
```

LEFT JOIN a max over `delivery_net_trade`. PostgreSQL does not push the outer filters
(`t.counterparty_id = $1`, `t.side = 'sell'`, `NOT t.void`, `t.promised_date <= $n`) into that
`GROUP BY` subquery. Every plan in `explain.txt` therefore:

1. seq-scans all of `allocation` (140,102 rows) and hash-joins it to all of `bar` (137,333 rows),
2. aggregates every trade's delivered quantity,
3. hash-joins the result to `trade`, and only then
4. applies `pending > 0` and `status IN ('OPEN', 'PART_DELIVERED')`, which are computed from that
   aggregate and are the only selective predicates (about 270 of 60,000 trades are due and open).

The full-table aggregate is most of each query's time, so its cost grows with the whole delivery
history, not with the number of open trades.

**Why an index on `trade` does not fix it.** Round 1 tried one partial index,
`trade (promised_date, counterparty_id) where side = 'sell' and not void and promised_date is not null`
(the former `0227_trade_promised_date_due_ix.sql`). `CANDIDATES` and `NOT_DUE_UNTIL` used it, and
`CANDIDATES` lost its seq scan on `trade`, but their p99s stayed at 317.6 and 277.0 ms (round 1 run on
9f65a511; `DUE_SELL_TRADES` 743.4 ms) because the aggregate still ran in full. For `DUE_SELL_TRADES`,
`promised_date <= today` matches almost every historical sell, so no `trade` index is selective. The
index was dropped from this PR (feedback 1, 2026-12-21).

**Fix (CR-199, #945).** Change the SQL so the delivery aggregate is computed only for the filtered
trades (for example a LATERAL or correlated aggregate per candidate trade, or a maintained
delivered-quantity column), as `0227_due_scan_perf.sql`, and bring all three p99s to <= 50 ms
measured with `ops/bench/due_scan/run.sh`.
