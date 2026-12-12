//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; contracts/errors.toml), as
//! `toolaah-db`'s `map`, plus the trade dup key (04-lld/00-contracts-db-domain §3).

use std::borrow::Cow;

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// The partial unique index whose 23505 is 2002 `DUPLICATE_HELD` (sql/0003; NFR-25).
const DUP_KEY_INDEX: &str = "trade_dup_key_uq";

/// Deadlock and serialization failure are `RETRY_EXHAUSTED`, `lock_timeout` and a pool acquire
/// timeout are `BUSY`, 23505 on [`DUP_KEY_INDEX`] is `DUPLICATE_HELD`, the rest is `INTERNAL`.
pub(super) fn map(e: sqlx::Error) -> Error {
    Error::new(code(&e), String::from("db: ") + &e.to_string())
}

/// [`map`]'s code with the fixed detail `database error`: no SQL text, DB message or bound value
/// (the `PgCutStore` pool reads).
pub(super) fn map_fixed(e: sqlx::Error) -> Error {
    Error::new(code(&e), "database error")
}

fn code(e: &sqlx::Error) -> ErrorCode {
    match e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            Some("55P03") => ErrorCode::Busy,
            Some("23505") if db.constraint() == Some(DUP_KEY_INDEX) => ErrorCode::DuplicateHeld,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    }
}

/// COMMIT returned an error: the outcome is unknown, never success.
pub(super) fn held(e: sqlx::Error) -> Error {
    Error::new(
        ErrorCode::Held,
        String::from("COMMIT failed, outcome unknown: ") + &e.to_string(),
    )
}

/// A statement failed earlier in this transaction; it only rolls back now.
pub(super) fn aborted() -> Error {
    Error::new(
        ErrorCode::Internal,
        "txn had a statement error and is rolled back",
    )
}

pub(super) fn internal(detail: impl Into<Cow<'static, str>>) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// A `VALIDATION` error with one field.
pub(super) fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "trade write is invalid");
    err.fields.push(FieldErr::new(path, rule));
    err
}
