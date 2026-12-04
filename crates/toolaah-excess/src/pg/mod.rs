#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_arithmetic
)]
//! U2.00e M13 Postgres store (04-lld/00-contracts-db-ledger §3; contracts/sql/0003 `excess_entry`).
//!
//! `PgExcessStore` implements `ExcessStore` over `excess_entry` through the caller's `Tx`: it holds
//! no pool, never begins or commits, and binds every value as a `Param`. It is append-only: the
//! only write is `INSERT`. `get` row-locks the entry (`SELECT ... FOR UPDATE`), so two `reverse`
//! calls on one entry serialise and the second sees the first reversal. The lock follows the
//! lock-order position of `excess_entry` (after `allocation`, contracts/sql/lock_order.txt).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in src/excess/mod.rs.
#![allow(clippy::result_large_err)]

mod store;

pub use store::PgExcessStore;
