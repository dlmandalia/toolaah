# CR-199 evidence (#945, D-679)

- `run.sh`: the evidence run. `bash evidence/CR-199/run.sh linux 2>&1 | tee evidence/CR-199/linux.log`.
- `linux.log`, `explain.txt`, `summary.json`: output of one run of `run.sh` with
  `contracts/sql/0227_due_scan_perf.sql` (design step 3, ruling on #945) and the requirement 8 query text in
  `crates/toolaah-alloc/src/pg/future_gate.rs` and `commit.rs`. The bench phase is labelled `before`, but the
  bench applies `0227_due_scan_perf.sql` with the other migrations; it only holds back the old filename
  `0227_trade_promised_date_due_ix.sql`.
- `equiv.sh`: the grant, column, row-by-row equivalence, summary-recompute, open-set and opposite-order
  concurrency checks, run by `run.sh` after the bench.
- `queries.py`: used by `equiv.sh`. It prints SQL that runs the three due-scan constants of this branch and of
  the base commit on `trade_delivery_v_0216` and compares their rows and order.
- `step1-summary.json`, `step1-explain.txt`: the bench on design step 1, measured before step 2 and not
  shipped. Step 1 was 0216 with the `GROUP BY al.trade_id` subquery turned into a
  `LEFT JOIN LATERAL (... WHERE al.trade_id = t.id) a ON true` (the same aggregate per trade), the
  `delivery_net_trade` term as a per-trade `LATERAL max(resid_e4)`, and an
  `allocation (trade_id) INCLUDE (state, bar_id)` index; no stored state. Step 2 (the allocation x bar
  summary alone) gave `DUE_SELL_TRADES` p99 111.9 ms; its run is in this folder's git history (83d477cc).
- Baseline: `evidence/CR-193/summary.json`.
