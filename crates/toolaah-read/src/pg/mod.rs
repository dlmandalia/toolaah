#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_arithmetic
)]
//! CR-056 M26 Postgres adapter for the pending-delivery report seam (`pending_delivery::store`;
//! 04-lld/10-delta-v053-data.md v0.5 §5; contracts/sql/0003, 0202, 0216, 0217). CR-062 adds the
//! `netted` column (04-lld/12-delta-v061-api.md §7).
//!
//! `PgReportStore` owns a `PgPool`; `begin` opens one transaction from `pool.begin()`, then runs
//! `BEGIN_SQL` (READ ONLY, REPEATABLE READ) and `STATEMENT_TIMEOUT_SQL` (2 s) on it. `PgReportTx`
//! runs the report statement and the two actor reads on that transaction and has no write method.
//! Dropping it without `commit` rolls back (sqlx `Transaction` drop). SQLSTATE 57014 is
//! `StoreError::StatementTimeout`; any other failure is `INTERNAL` "database error" with no DB
//! message, SQL text or bound value. Every statement is a static string with bound values.
//!
//! CR-133 adds the M26 `Read` stores over the same pool shape: `PgReadStore` (`views::ReadStore`
//! over `v_dashboard_party_period` and `v_pending`, contracts/sql/0100) and `PgStatusStore`
//! (`status_sse::StatusStore` over `v_trade_position`, contracts/sql/0105). Each call runs one
//! static SELECT, with the keyset cursor and limit bound, in its own `pool.begin()` + `BEGIN_SQL`
//! transaction and writes nothing; every failure is `INTERNAL` "database error".
//!
//! CR-153 adds `PgEventStore` (`status_sse::EventStore` over the `event` ledger, contracts/sql/0010)
//! in the same shape: one static SELECT with the filters, the `seq` cursor and the limit bound.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in src/pending_delivery/mod.rs.
#![allow(clippy::result_large_err)]

mod error;
mod event_store;
mod read_store;
mod report;
mod status_store;

pub use event_store::PgEventStore;
pub use read_store::PgReadStore;
pub use report::{PgReportStore, PgReportTx};
pub use status_store::PgStatusStore;
