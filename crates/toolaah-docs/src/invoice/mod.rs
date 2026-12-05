#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects
)]
// `InvoiceError::Port` and `StoreError::Port` carry `toolaah_ports::Error`, which is >= 256 bytes by
// contract (04-lld/00-error-codes §1), so result_large_err is allowed here.
#![allow(clippy::result_large_err)]
//! U2.52 M14 invoice txns (FR-152, FR-155, FR-156; 04-lld/09-delta-v048-txn.md §1-§3, §6).
//!
//! - [`ingest`]: txn.md §1. `trade FOR SHARE` only when a booking is linked, then the RECEIVED
//!   `invoice` INSERT, then `ledger_head`. `fy` comes from the Clock when omitted and is frozen.
//! - [`first_current`]: txn.md §2. The one RECEIVED row `FOR UPDATE`, then the CAS inside
//!   `SAVEPOINT first_current`. A 23505 rolls back to the savepoint (the lock is kept), the row stays
//!   RECEIVED, an FR-156 prompt notice is enqueued and the result is 2019. No auto-bind.
//! - [`confirm`]: txn.md §3, UI and WA. Both rows `FOR UPDATE ORDER BY id`, the bind token check,
//!   then both CAS (old first), then `settlement FOR SHARE`, the DN adjust step through
//!   [`InvoiceAdjust`], the LKS notice, the sheet-mirror row when the sheet was already posted, and
//!   `ledger_head`.
//! - [`bind_prompt`]: txn.md §6. The new row `FOR SHARE` only (no CAS), the `invoice_bind_prompt`
//!   INSERT (`UNIQUE(old, new)`, a repeat returns the same token), the notice and `ledger_head`.
//! - [`check_triggers`]: data.md §4 startup check, `pg_trigger.tgenabled = 'O'` for T1-T5b and T2c.
//!
//! Every statement is a constant in [`sql`]; [`PLANS`] lists each txn as prefix + arms + suffix in
//! F8 order (txn.md header) for the C-R3-lint. Storage is injected through [`InvoiceStore`] in the
//! caller's txn; nothing here opens, commits or rolls back a txn, and no step does network I/O.
//! Error codes 2019-2025 are copied from 04-lld/00-error-codes-2.md into [`InvoiceError`].

mod error;
mod extra_billed_event_hook;
mod plan;
pub mod sql;
mod store;
mod triggers;
mod txn;

pub use error::*;
pub use extra_billed_event_hook::*;
pub use plan::*;
pub use store::*;
pub use triggers::*;
pub use txn::*;
