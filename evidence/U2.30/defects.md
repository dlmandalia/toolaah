# U2.30 defects (work outside `owned_paths`)

Checked 2026-12-04 against `origin/main` `8b698c5`.

## D1: Trade DTO optional `due_state` (open, not owned here)

The issue scope lists a Trade DTO optional `due_state`. `Trade` lives in
`contracts/ports/src/dto.rs`, which this unit does not own. Owner: U2.37 / M00 CR.
`toolaah_trade::cut_qty::DueState::as_str` gives the wire values `"DUE"`,
`"FUTURE"` and `"HOLD"`; the field is `due_state(trade.promised_date, today_ist)`.

## D2: handover and extra-short must call the fence (open, not owned here)

U1.40 handover (`crates/toolaah-delivery/src/handover/**`) and U1.41
extra-short (`crates/toolaah-delivery/src/extra_short/**`) must call
`toolaah_delivery::cut_fence::cut_fence` at the start of their transaction,
before any write, and pass the version, `delivered_peti` and rows they read.
Their files are not owned here. Owner: U1.40 / U1.41 follow-up (U3.23 covers
the handover-vs-cut race end to end).

## D3: Postgres `CutStore` / `FenceStore` impls (open, integrator)

Neither `toolaah-trade` nor `toolaah-delivery` has `sqlx`, and no manifest is
owned here. The integrator writes the Postgres stores using the published
statements `cut_qty::{LOCK_ALLOCATIONS_SQL, REVERSE_ALLOCATIONS_SQL}` and
`cut_fence::{TRADE_SHARE_SQL, ALLOC_LOCK_RECHECK_SQL}`, plus the
`set_trade_qty` UPDATE described on `CutStore::set_trade_qty`.
