# CR-076 defects and gaps

All items are open. The delivery-net flag on `PgDelivery` is off by default, and nothing in the repo
turns it on (`git grep -n "with_delivery_net(true" -- ':!crates/toolaah-delivery/tests'` is empty).
Each item names the check that covers it.

a. **Nothing on main stamps `allocation.do_id` at release (CR-060).** With the flag on, `handover`
   reads the DO only from the handed-over allocations' `do_id` and refuses a NULL with `VALIDATION`
   on `do_id`. It never looks a DO up by another key. Today only `delivery_net` step 4 writes
   `do_id`, so every real handover would be refused. The flag must stay off until a CR stamps
   `do_id` at release. The tests seed `do_id` directly. Covered by
   `refusals::pg_delivery_net_on_do_id_null_is_validation` and `..._mixed_do_id_is_validation`.
b. **The UI route does not pass the Idempotency-Key to the service.**
   `crates/toolaah-api/src/routes/delivery.rs` builds its `WriteCtx` with `routes::stock::write_ctx`.
   That function requires the Idempotency-Key header but does not put it in the ctx; `msg_id` is
   set only from the optional `X-Msg-Id` header, which the UI does not send. With the flag on, the
   key comes only from `WriteCtx.msg_id`, and a missing one is `VALIDATION` on `msg_id` before any
   database access. So a UI handover with the flag on is always `VALIDATION`. Passing the header
   through is a follow-up CR. Covered by
   `refusals::pg_delivery_net_on_msg_id_absent_is_validation`.
c. **The real FR-55 writer is not built.** `pg::PgNetFr55` is the production `NetFr55`. It always
   returns the `EXTRA_BILLING_CLOSED` `VALIDATION` of `PgExtraShortStore`, runs no statement, and
   writes no `excess_entry`, `invoice_line` or EXTRA_BILLED event. Until a CR signed off by Hanuman
   or Dipen ships the writer, any over-delivery on a non-member trade (gold, buy, not final, or a
   credit-only member) rolls the whole handover back. Covered by
   `refusals::pg_delivery_net_on_fr55_over_delivery_rolls_back`.
d. **2024, 2028, 2030 and 2033 reach `DeliveryService` callers as `RELEASED_LOCKED`.**
   `toolaah_ports::ErrorCode` has no variants for them (U2.62 defect c). `pg::map_net_error` maps
   each refusal to `ErrorCode::ReleasedLocked` (409), with `"<code> <NAME>"` first in `detail`, for
   example `2033 NET_HANDOVER_DONE`. A ports CR that adds the variants can switch the map without
   losing information. Covered by `errors::pg_delivery_net_error_map_*` and the 2030 / 2033 cases in
   `refusals`.
e. **`final_trades` is read outside the delivery txn.** `DeliveryNetReq` takes the final trades and
   the DO as inputs before BEGIN, so `PgDelivery` reads them on a short txn that it drops
   uncommitted. A trade is final when no COMMITTED or BILLED allocation of it is left outside this
   handover's ids (`pg::BOOKED_LEFT_SQL`). A booking committed between that read and the delivery
   txn can misjudge finality. `deliver` re-checks the DO stamp under the allocation lock (2024), but
   it does not re-check finality. Covered by `on::pg_delivery_net_on_final_trade_selection`.
f. **`allocation.delivery_date` is NOT NULL.** Acceptance criterion 6 asks that a refused handover
   leave `delivery_date` NULL. sql/0003 declares `allocation.delivery_date date not null`, and the
   allocation holds the DO date until the handover overwrites it. So the tests assert instead that
   `delivery_date` is unchanged: it is still the seeded DO date, the state is not RELEASED, and the
   version is the same.
g. **The real-database URL is the owner role.** As in U2.62 defect g, applying the full migration
   set to a fresh schema needs the migration owner (the compose `postgres` superuser). The logs show
   the URL with the user only. The password comes from `tests/.secrets` through `PGPASSWORD` and is
   never printed.
h. **Windows host has no Rust toolchain.** The Windows run goes through WSL2 from PowerShell (WSL2
   counts as the Windows host), as in `evidence/U2.62/windows.log`.
