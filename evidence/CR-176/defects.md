# CR-176 defects

These come from the live U3.01 replay in `run.log` at `70d072cb`. A case counts as failed when `at_nfr_4_a` names it. Each row gives what was seen, the cause, and who owns the follow-up. No golden case, fixture, `expect` or replay assertion was changed.

All six cases of this job (GC-01h, 02b, 02c, 02d, 02e, 04b) and the two CR-175 rows it covers (GC-01e, row 3; GC-03b, row 5) meet their `expect` (README). What still fails is below.

| # | Item | Observed | Cause | Owner |
|---|---|---|---|---|
| 1 | GC-01a | writes 0 (expected 1); one text reply, the 422 VALIDATION note; claim DONE 422 in all 6 full runs | Unchanged from CR-175 row 1: the code parser reads `2 peti -1100 Chintamani next week` as `trade` with `party_raw` "Chintamani next week", and `PetiDeal` finds no alias for it. | M23 `WaParser` follow-up (trailing delivery hint) |
| 2 | GC-03a | writes 0 (expected 1); asks 0 (expected 1); one 422 note | Unchanged from CR-175 row 2: the parser reads `7 peti price 169536 Chintamani` as `trade` with `party_raw` "price Chintamani", and `PetiDeal` refuses the unknown party before any ask could be opened. The FR-5 party ask is out of scope here (spec "Out of scope"), so the ask half of this case is not reached. | M23 `WaParser` follow-up (party after "price N"); the trade's ask follows once the parse is right |
| 3 | GC-01i | writes 0 (expected 1); one 422 note; eyes met | Unchanged from CR-175 row 4: the AI answers a gram booking (no peti) and `PetiDeal` v1 books peti only. | `PetiDeal` follow-up: non-peti bookings |
| 4 | `replay_records_t0_to_t7_per_message` | `metric_latency gained 0 row(s) for 24 replied message(s)` | In CR-175 this test stopped earlier, on "GC-01e: reply expected but no t7". GC-01e now replies, so the test reaches its `metric_latency` check. No product code writes `metric_latency` (CR-173 defect (a): the only callers of `Metrics::latency` are the M35 store and a test mock). | product (M35) |
| 5 | `golden_wa_set_wired_replay_harness_p_smoke`, `replay_duplicate_webhook_is_idempotent` | Both stop on GC-01a | Row 1. | as row 1 |
| 6 | `at_nfr_1_a` | NFR-1 reply p95 9676 ms > 8000 ms | Unchanged from CR-175 row 9: the mock ai-adapter waits on real time while the harness adds advanced fake time to the reply latency. | Test stack / replay harness (holdout writer) |
| 7 | Ask answers | A reply to a CR-176 question (`net`, `MCX`, a trade pick) writes nothing and the ask stays OPEN until M20 expires it | Out of scope by the intake ruling: the answer path is a follow-up CR. With `with_qty_cut` such a reply is on the answer path and closes as chat; it never reaches the AI (unit test `cr176_answers_stay_harmless`). | Follow-up CR: M20 ask answers from WA |
| 8 | `trade.more` action | An `N more` trade's event is `trade.create` (from `create_in_tx`), not the `trade.more` that `PgTotalMoreStore` writes | Allowed by the spec (Requirement 7) and recorded in the `wire/apply_deal.rs` module doc. `create_in_tx` builds the event and `toolaah-trade` is not owned. | none (by design); a `toolaah-trade` CR could add an action parameter |
