# CR-198 coverage of the U3.30 follow-up rows

`evidence/U3.30/coverage.md` left rows 2, 3, 6 and 7 of `04-lld/09-delta-v048-table.md` §4 and the
invoice benches as follow-ups. This pull request covers them in
`crates/toolaah-docs/tests/invoice_g7_races/` (every test runs as `toolaah_app` on PostgreSQL 16)
and `ops/bench/invoice/`. `evidence/U3.30/` is not edited. Results are in `linux.log` and
`summary.json`; the red rows are `defects.md` D1.

| U3.30 row | Table §4 variant | Now covered by | Result here |
|---|---|---|---|
| 2 | two concurrent first-CURRENT on the same live key leave two CURRENT (or two roots); x100 | `invoice_g7_races::first_current_x100_party_booking` (`uq_inv_live_booking`), `invoice_g7_races::first_current_x100_party_do` (`uq_inv_live_do`) | pass: 100 rounds, 100 overlapped, 0 violations each |
| 3 | two concurrent confirms of the same old / new leave two CURRENT or two adjusts; x100 | `invoice_g7_races::confirm_x100` | red: `BIND_PROMPT_SHARE` is `42501` for `toolaah_app` (D1) |
| 6 | `dest_jid` same JID in two classes (R14) | `invoice_g7_races::r14_insert_same_jid_other_class` (0207 `dest_jid_pkey`), `invoice_g7_races::r14_move_other_class_row_onto_jid` (0208 `trg_dest_jid_pin`, `toolaah:dest_jid_version`), `invoice_g7_races::r14_one_class_after_both_attacks` | pass |
| 7 | CAS then lock the other invoice (lock order) | `invoice_g7_races::lock_order_first_current` (`FIRST_CURRENT_PLAN`), `invoice_g7_races::lock_order_confirm_supersede` (`CONFIRM_UI_PLAN`, pair locked in ascending id with `old.id > new.id`) | first-CURRENT pass; confirm red after `INVOICE_LOCK_PAIR` (D1); snapshots in `pg_locks.txt` |
| benches | `bench_supersede_txn`, `bench_first_current` and ingest (budgets §1) | `invoice_g7_bench::bench_invoice_txns` via `ops/bench/invoice/run.sh` (`ingest`, `first_current`, `confirm`, `confirm_dn_adjust`) | `ingest`, `first_current` measured, 0 errors; `confirm`, `confirm_dn_adjust` 200 errors each (D1); `bench.json` |

Still not covered (out of scope for CR-198): `query_escalate` races and benches, the burst-20 bench
(`bench_burst20_invoice_query`), the bind-race x100, R15, R16 and R29, and the G-VPS measurement.
