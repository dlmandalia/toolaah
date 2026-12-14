#![cfg(feature = "postgres")]
//! U2.00j M21 Postgres stores (04-lld/12-delta-u2-00-split.md; contracts/sql/0011_msg_claim.sql,
//! 0012_outbox.sql, 0013_setting_metric.sql, 0020_outbox_holding_lock.sql, 0202_party_contact.sql,
//! 0203_outbox_gate.sql; 03-hld-modules §2 M21).
//!
//! `PgOutboxStore` implements `queue::OutboxStore` over the `PgDb::outbox()` pool; `PgHandoffStore`
//! implements `handoff::HandoffStore` in the caller's `Tx` only, through `Tx::execute` and
//! `Tx::fetch_i64`, the only statements the port carries. `read_row` and `load_allowlist` need a
//! text or row read the port lacks and return `INTERNAL` (evidence/U2.00j/defects.md (b)).
//! `PgAwaitingPremium` (CR-137; contracts/sql/0003_trade_stock_alloc.sql) implements
//! `scheduler::AwaitingPremium` with one read-only `SELECT` on its pool (`PgDb::reads()`), outside
//! the caller's txn, whose `Tx` it never uses.
//!
//! Kind scoping (CR-070): `PgOutboxStore::new` is unscoped and claims every kind;
//! `PgOutboxStore::for_kinds` serves a fixed set of 0012 kinds, so workers sharing `outbox` never
//! claim each other's rows. `claim` and `next_due` filter by kind in SQL with the set bound as one
//! `text[]` (NULL when unscoped), before `LIMIT` / `FOR UPDATE SKIP LOCKED`; no row is claimed
//! and then dropped in Rust. The other methods are not kind-filtered.
//!
//! Transactions and lock order (04-lld/00-contracts-db-ledger.md §3; contracts/sql/lock_order.txt):
//! pool methods (`claim`, `complete`, `fail`, `next_due`) run in their own READ COMMITTED txn with
//! `SET LOCAL lock_timeout = '1s'` (0012), lock only `outbox`, and commit only on success, so every
//! `Err` writes nothing. In-txn methods never change the caller's `lock_timeout`
//! (evidence/U2.00j/defects.md (d)). `read_gate` locks the `party_send_switch` rows before the
//! `setting` row (F8).
//!
//! Times: "now" is always the DB `now()`; durations are bound as `bigint` microseconds, and times
//! cross as `UtcTime` unix microseconds. Every statement is a `&'static str` with bound values.
//!
//! Errors (04-lld/00-error-codes.md §2; the table of `toolaah-db/src/db/error.rs`): a pool timeout
//! and `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED`, the rest is `INTERNAL`. Details
//! are fixed strings; no DB message, SQL or bound value reaches an `Error`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod awaiting;
mod error;
mod handoff;
mod queue;

pub use awaiting::PgAwaitingPremium;
pub use handoff::PgHandoffStore;
pub use queue::PgOutboxStore;
