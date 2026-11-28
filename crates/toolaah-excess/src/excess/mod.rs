#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_arithmetic
)]
//! U1.26 M13 excess ledger (03-hld-modules §2 M13; 02-prd FR-86, FR-87; 04-lld/01-budgets-core M13).
//!
//! `ExcessLedgerService` implements the `ExcessLedger` port (`post`, `reverse`) inside the caller's
//! txn. Entries are kept per legal company and commodity as exact `Qty` (i64, 4 dp, FR-86), and the
//! ledger is append-only: `reverse` inserts a negating entry and no path updates or deletes a row.
//! Storage goes through the `ExcessStore` seam; its Postgres impl belongs to a later unit.
//! The FR-87 `OldSheetNote` is not persisted yet: `excess_entry` and the port have nowhere to keep
//! it (evidence/U1.26/defects.md).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod balance;
mod ledger;
mod note;
mod store;

pub use balance::balance;
pub use ledger::ExcessLedgerService;
pub use note::OldSheetNote;
pub use store::{ExcessEntry, ExcessStore};
