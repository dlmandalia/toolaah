# CR-189 (D-669) defects found here

Rows for Lakshmana to file. Evidence: README.md in this folder.

| Id | What | Where (files a later CR changes) | Why not here |
|---|---|---|---|
| D-669-a | Resolved by CR-189 round 2 (Lakshmana ruling 21-12, option (a); owned paths widened by `crates/toolaah-trade/src/pg/write.rs` and `crates/toolaah-core-bin/src/wire/trades.rs`). `GET /v1/trades/{id}` and `Writer::read` now report the derived `reallot_state` by the M12 rule (`PENDING` while a `reallot` row at or above the version is `NEW`/`CLAIMED`). Test: `cr189_reallot_state_pending_rule_in_both_readers` in `crates/toolaah-core-bin/tests/workers.rs`. | - | - |
| D-669-c | Resolved by the D-669-a fix. `reallot_done` now waits for the sale's 27-11 re-allot, which skips the not-due sale, and the delivery-day run allots it: live U3.22 12/12 (`run.log`). No holdout change. | - | - |
| D-669-b | A residual business call: a buy's create re-allot takes any free bar of its commodity, its own receipt's bar included. In the base run, buy 6 took bar 2, received against it at 23:12:26.706 (row 10 `DONE` at attempt 0). In the fixed runs it took bar 1, the bar left free by the previous test. With D-669-a fixed, `at_fr_124_b` could still fail if both earlier buys take the free bars before the delivery-day run. | `crates/toolaah-alloc/src/pg/reallot.rs` (`FREE_BARS` for a buy) or `crates/toolaah-alloc/src/reallot/mod.rs`, if the business decides that a buy takes no free bars. | Spec "Out of scope": stopping buys from being re-allotted bars is a business rule, and U3.02c needs buy re-allot `ok`. |
| D-669-d | Doc drift: `PgTrade::get` in `crates/toolaah-trade/src/pg/handle.rs` still says its `reallot_state` is `Done` "as `Writer::read`". `get` itself still returns `Done`; `PgTradeReader` overrides it for the API, and `Writer::read` no longer returns `Done`, so the "as `Writer::read`" part is now stale. | `crates/toolaah-trade/src/pg/handle.rs` (doc comment only). | Outside the two files the ruling allowed (feedback-1: "do not widen further"). |

R5 needs no holdout (`tests/**`) change.
