# CR-199 evidence (#945, D-679)

- `run.sh`: the evidence run. `bash evidence/CR-199/run.sh linux 2>&1 | tee evidence/CR-199/linux.log`.
- `linux.log`, `explain.txt`, `summary.json`: output of one run of `run.sh` with
  `contracts/sql/0227_due_scan_perf.sql` (design step 2). The bench phase is labelled `before`, but the
  bench applies `0227_due_scan_perf.sql` with the other migrations; it only holds back the old filename
  `0227_trade_promised_date_due_ix.sql`.
- `equiv.sh`: the grant, column, row-by-row equivalence and opposite-order concurrency checks, run by
  `run.sh` after the bench.
- `step1-summary.json`, `step1-explain.txt`: the bench on design step 1, measured before step 2 and not
  shipped. Step 1 was 0216 with the `GROUP BY al.trade_id` subquery turned into a
  `LEFT JOIN LATERAL (... WHERE al.trade_id = t.id) a ON true` (the same aggregate per trade), the
  `delivery_net_trade` term as a per-trade `LATERAL max(resid_e4)`, and an
  `allocation (trade_id) INCLUDE (state, bar_id)` index; no stored state.
- Baseline: `evidence/CR-193/summary.json`.
