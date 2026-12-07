#![cfg(feature = "postgres")]
//! CR-085 M06 Postgres `Units` loader (03-hld-modules §2 M06). Built only with
//! `--features postgres`.
//!
//! `PgUnits` reads sql/0001 `unit` and `commodity` once into a `CommodityUnits` snapshot and
//! answers the sync `Units` lookups from it. Every query is a string literal.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), as in
// contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod units;

pub use units::PgUnits;

use toolaah_ports::{Error, ErrorCode};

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
