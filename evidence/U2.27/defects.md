# U2.27 defects and gaps (outside the owned paths)

U2.27 owns only `crates/toolaah-notes/src/settle.rs`, `crates/toolaah-notes/tests/settle.rs`,
`crates/toolaah-notes/tests/lock_order.rs` and `evidence/U2.27/**`. Nothing below was edited; each
item names the owner. Ruling 04-12 13:45 IST (Lakshmana for Dipen; LLD wins) covers items 1-4.

## Port gaps (Requirement 16)

1. **No cut-sender field in `SettleService::confirm` (M00 / U2.37; ruling item 4).** The port
   passes the answer only as `answer: String`. The cut sender X (FR-128 `mentions`) comes from
   the stored ask: `qty_cut` records `ctx.actor` as `CutAsk.cut_sender` and `ctx.msg_id` as
   `CutAsk.cut_msg_id`, and `confirm` reads the payload back through `SettleStore::ask_get`. For a
   UI cut `ctx.actor` is `ui`, so the LKS post mentions `ui`; the UI cut path (U2.28) should pass
   the WA sender to mention, or the port should carry it.
2. **Answer shape is not in the LLD (U2.29 / M00).** `confirm` reads `answer` as a JSON integer:
   the confirmed buyback premium in paise per kg (e.g. `73900`). Anything else (empty, `null`,
   text, a fraction, `+n`, leading zeros) is "not confirmed": 1001 `VALIDATION`, 0 writes, the
   ask stays OPEN (AT-FR-126-b). U2.29's router must send that form, or the port must define it.
3. **The port cannot return the C-2 new ask as a distinct outcome (M00 / U2.37).** `confirm`
   returns `(Settlement, Option<Note>)`. The inherent `Settle::confirm_in` returns
   `Confirmed::{Settled, Stored, NewAsk}`; through the port a C-2 comes back as 2001
   `VERSION_STALE` with `Error.ask_id` = the new ask (00-error-codes: 2001 is the F6 code).
4. **`WriteCtx` has no `attempt_id` (M00).** The fence locks the answer claim by key
   (`ctx.msg_id`) and takes `attempt_id` from the locked row; claim DONE is a CAS on that
   `attempt_id`. A confirm without `ctx.msg_id` is 1001 (no fence, no settle). A FAILED claim, or
   a DONE claim with nothing stored for the ask, is 2008 `CLAIM_LEASE_LOST` with 0 writes; a DONE
   claim with a stored settlement returns the stored result (replay, txn §5).

## Wiring the injected traits (integrator)

5. **`Cutter` wraps M09 `cut_qty` (ruling item 1).** `toolaah-notes` may depend only on
   `toolaah-ports` and `toolaah-types` (`lib.rs` test `notes_crate_and_0200_0201_apply`), so the
   wiring layer implements `settle::Cutter` by calling `toolaah_trade::cut_qty::cut_qty` with its
   `CutStore`, returning `CutOutcome.qty`.
6. **`SettleStore` is a new store (integrator / Postgres).** One method per statement, SQL in the
   doc comments. `head_write` is the C-1 RT2 CTE (events unnest + head update + `wa_reply` outbox
   row carrying `DeliveryPost`); the event hash rule is injected as a `Fn(&Hash32, EventSeq,
   &NewEvent) -> Hash32` and must match `toolaah-ledger` `append`. `ask_series_lock` locks the Q
   series; `NoteStore::series_advance` advances it (same `series` table).
7. **`settle_prem` is not an `AskKind` (M00).** `contracts/ports` `AskKind` has no
   `SettlePrem`, so `qty_cut` and C-2 insert the ask through `SettleStore::ask_insert`, not the
   M20 `Asks::open` port.

## Behaviour choices inside the LLD

8. **Series lock order (ruling item 2).** When the amount is not 0, settle locks the CN/DN series
   with `NoteStore::series_lock` (issuer from `resolve_issuer`, seed from the now-public
   `Notes::seed_next`, FY from Clock `today_ist`) before the settlement insert, then calls
   `Notes::issue`, whose series re-lock is a no-op on the held row. `lock_order.rs` records that
   re-lock and the checker skips it.
9. **Cuttable qty.** F6 compares `trade.version` with the ask's. A cut above the trade's open
   qty is 1001 under the trade lock, before any write; below the delivered qty M09 refuses with
   2005 (Requirement 4.4). Neither opens a C-2 ask; only a version mismatch does.
10. **2009 hold + ask.** A `settle_dup_key` conflict returns 2009 and rolls back; the existing
    `settle_prem` ask stays OPEN as the hold's ask. `settle_dup_key` = trade id, trade version,
    qty, sq-off MCX and premium, big-endian.
11. **Edit/cancel lock trace.** U2.26 `edit_in` / `cancel_in` run no fence or head, so
    `lock_order.rs` records them through a recording `NoteStore` inside the txn §2 edit/cancel
    frame (fence + `settlement FOR SHARE` before, claim DONE + `ledger_head` after).

## Missing dev-dependencies (`Cargo.toml` is not owned)

12. No `tokio` and no `toolaah-clock` dev-dependency: the tests use the same no-wait executor and
    hand `TestClock` as U2.26 (`evidence/U2.26/defects.md` items 6-7).
