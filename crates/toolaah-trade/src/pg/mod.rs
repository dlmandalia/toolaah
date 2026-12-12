#![cfg(feature = "postgres")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U2.00b (M09): Postgres stores and the `TradeService` adapter (04-lld/12-delta-u2-00-split §2).
//!
//! - **Implemented.** [`PgCreateStore`] (`CreateStore`), [`PgTotalMoreStore`]
//!   (`TotalMoreStore`), [`PgFixCancelStore`] (`FixCancelStore`, whole fix and whole cancel
//!   only) and [`PgTradeService`], which implements `TradeService` over the existing cores
//!   (`TradeCreator`, `FixCancel`, `TotalMore`) plus a version-checked `edit` / `side_fix`.
//! - **One write, one transaction.** Each write takes a pooled connection, runs
//!   `BEGIN ISOLATION LEVEL READ COMMITTED`, its bound statements (trade rows locked in the
//!   total lock order of `contracts/sql/lock_order.txt`), then one event through the M02
//!   `Ledger` port on a private `Tx` adapter over the same transaction, then COMMIT. The
//!   adapter is boxed only after the domain statements, so `ledger_head` is the last lock.
//!   Any error rolls back; an error from COMMIT itself is `HELD` (outcome unknown).
//! - **Trade create.** The serial is `max + 1` per (`commodity_id`, `side`) under a
//!   transaction-scoped advisory lock taken before any row lock; `ref` is `T-` plus the
//!   zero-padded id. A hit on `trade_dup_key_uq` is `DUPLICATE_HELD`.
//! - **Refused, writing nothing.** A part fix (`VALIDATION` `lines`/`part_fix_unsupported`), a
//!   part cancel (`RELEASED_LOCKED`) and a cancel with dependents to unwind (`VALIDATION`
//!   `id`/`has_dependents`): there is no fix-line table or cancelled-qty column, and the
//!   dependents belong to M12 and the document modules.
//! - **`CutStore`.** [`PgCutStore`] (CR-122) locks the allocation rows with
//!   `LOCK_ALLOCATIONS_SQL` in the caller's `Tx`, then reads the snapshot through its pool with
//!   `SNAPSHOT_ALLOCATIONS_SQL` (the `Tx` port reads no rows). Invariant: the snapshot is read after
//!   the locks and before this txn writes `trade` or `allocation`. The reversed ids are bound as one
//!   comma-separated text value (`REVERSE_ALLOCATIONS_TEXT_SQL`; the port binds no array).
//!
//! These gaps, and the missing quorum / deadline / detached COMMIT, are listed in
//! `evidence/U2.00b/defects.md`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod cut;
mod error;
mod handle;
mod ledger_tx;
mod rows;
mod service;
mod stores;
mod write;

pub use cut::PgCutStore;
pub use handle::PgTrade;
pub use service::PgTradeService;
pub use stores::{PgCreateStore, PgFixCancelStore, PgTotalMoreStore};
