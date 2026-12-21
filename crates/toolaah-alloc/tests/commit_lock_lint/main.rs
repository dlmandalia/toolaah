//! CR-197 R-1 (D-677, G7 F-4): M5 lock-order lint of `PgCommitStore::save`
//! (`crates/toolaah-alloc/src/pg/commit.rs`) against `contracts/sql/lock_order.txt`.
//!
//! `lint` and `static_lint` are std-only and run under plain `cargo test`: the source text of
//! `save` and `lock_trades` is walked statement by statement, the order is read from
//! `lock_order.txt` at run time (no copy is kept here), and failing fixtures built by string edits
//! on the same text each trip their rule. `pg` (feature `postgres`) runs one real save on PG16
//! through a recording `Tx`, checks the recorded `(table, key)` order and captures `pg_locks`
//! before COMMIT into `evidence/CR-197/pg_locks.txt`.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); allowed in tests (ports README).
#![allow(clippy::result_large_err)]

mod lint;
#[cfg(feature = "postgres")]
mod pg;
mod static_lint;
