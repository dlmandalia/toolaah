# CR-185 follow-ups

CR-185 (D-665, issue #917) makes the save txn write its own `reallot` outbox row and wakes the
re-allot worker after COMMIT. Two points are left for later CRs.

1. **`fix` and `cancel` do not enqueue `reallot`.** The LLD M09 row (04-lld/01-budgets-core.md,
   "outbox `reallot` if needed") and the save txn in 04-lld/00-walkthrough.md name only
   create and edit. This CR adds the row for REST create, `more`, edit, `side_fix` and `total`
   (`crates/toolaah-trade/src/pg/write.rs` `Writer::insert` / `Writer::update` for `Change::Qty`
   and `Change::Patch`), and for WA booking, `N more` and `Total N`
   (`crates/toolaah-core-bin/src/wire/apply_deal.rs` `PetiDeal::applied`). REST `trade.fix`
   (`Change::Fix`), REST `trade.cancel` (`Change::Cancel`) and the WA `fix` write no `reallot`
   row and send no wake. An MCX price is not an allocation input. Cancel's effect on allocation
   belongs to M12. Whether either should trigger a re-allot is a separate product call.
2. **The latency driver's own trigger stays.** `tests/e2e/latency/ui/reallot_db.rs`
   `enqueue_reallot` still inserts its own `reallot` row (`tests/**` is protected and out of
   scope). With this CR a driven save now gets two rows for the same (trade, version). The
   worker coalesces them to one `reallot(trade_id, version)` call, and the M12 version gate
   makes any extra call an `Ok` no-op. The holdout follow-up removes the driver insert and
   reruns real-clock U3.02c with the CR-184 seed after this merges.
