#![cfg(feature = "postgres")]
//! U2.00c M10 Postgres stores and the `StockService` adapter (03-hld-modules §2 M10;
//! 04-lld/12-delta-u2-00-split.md). Built only with `--features postgres`.
//!
//! The `Tx` port runs statements and returns one `bigint`, so row locks and writes go through the
//! caller's `Tx` and row reads go through the reads pool, taken after the lock. Every query is a
//! string literal with bound `$n` parameters; `bar_no` is bound byte for byte.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), as in
// contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod dup_bar;
mod lazy;
mod receipt;
mod service;

pub use dup_bar::PgDupBarStore;
pub use lazy::LazyPgStockService;
pub use receipt::PgReceiptStore;
pub use service::PgStockService;

use toolaah_ports::{Error, ErrorCode};

/// Row lock on one bar in the caller's txn (04-lld/00-contracts-db-ledger §3 lock order).
const LOCK_BAR: &str = "select id from bar where id = $1 for update";

/// Maps a sqlx error to a port error with the rules of `toolaah-db`'s `map`: deadlock and
/// serialization failure retry, `lock_timeout` and pool timeout are busy, the rest is internal
/// (04-lld/00-error-codes §2).
fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            Some("55P03") => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
}
