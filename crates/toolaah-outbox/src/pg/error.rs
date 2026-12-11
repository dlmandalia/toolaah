//! sqlx errors to port `Error`s (04-lld/00-error-codes.md §2; the table of
//! `toolaah-db/src/db/error.rs`, which is crate-private there), and the fixed errors the stores
//! return themselves. No detail carries a DB message, SQL text or bound value.

use std::time::Duration;

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// Maps a sqlx error to a port error: pool timeout and `55P03` are `BUSY`, `40001`/`40P01` are
/// `RETRY_EXHAUSTED`, anything else is `INTERNAL`.
pub(super) fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => code_for_sqlstate(db.code().as_deref()),
        _ => ErrorCode::Internal,
    };
    match code {
        ErrorCode::Busy => Error::new(code, "database is busy"),
        ErrorCode::RetryExhausted => Error::new(code, "database transaction conflicted"),
        _ => internal("database error"),
    }
}

fn code_for_sqlstate(state: Option<&str>) -> ErrorCode {
    match state {
        Some("55P03") => ErrorCode::Busy,
        Some("40P01" | "40001") => ErrorCode::RetryExhausted,
        _ => ErrorCode::Internal,
    }
}

/// `NOT_FOUND` "outbox row not found", as `MemStore` and `MemHandoffStore` return it.
pub(super) fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "outbox row not found")
}

pub(super) fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// `VALIDATION` with one `FieldErr` on `path`; `rule` is fixed text, never a caller value.
pub(super) fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, rule);
    err.fields.push(FieldErr::new(path, rule));
    err
}

/// `d` as `bigint` microseconds; `INTERNAL` when it does not fit.
pub(super) fn micros(d: Duration) -> Result<i64, Error> {
    i64::try_from(d.as_micros()).map_err(|_| internal("outbox duration overflow"))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::error::Error as StdError;
    use std::fmt;
    use std::time::Duration;

    use sqlx::error::{DatabaseError, ErrorKind};
    use toolaah_ports::ErrorCode;

    use super::{map, micros};

    /// A DB error with a SQLSTATE and a message that must never leak.
    #[derive(Debug)]
    struct FakeDb {
        code: &'static str,
    }

    const SECRET: &str = "relation outbox: ('; DROP TABLE outbox; --)";

    impl fmt::Display for FakeDb {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(SECRET)
        }
    }

    impl StdError for FakeDb {}

    impl DatabaseError for FakeDb {
        fn message(&self) -> &str {
            SECRET
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.code))
        }

        fn as_error(&self) -> &(dyn StdError + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn StdError + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn StdError + Send + Sync + 'static> {
            self
        }

        fn kind(&self) -> ErrorKind {
            ErrorKind::Other
        }
    }

    fn db(code: &'static str) -> sqlx::Error {
        sqlx::Error::Database(Box::new(FakeDb { code }))
    }

    fn code(e: sqlx::Error) -> ErrorCode {
        let err = map(e);
        assert!(!err.detail.contains("DROP"), "{err:?}");
        assert!(err.fields.is_empty(), "{err:?}");
        err.code
    }

    #[test]
    fn pool_timeout_and_lock_timeout_are_busy() {
        assert_eq!(code(sqlx::Error::PoolTimedOut), ErrorCode::Busy);
        assert_eq!(code(db("55P03")), ErrorCode::Busy);
    }

    #[test]
    fn serialization_and_deadlock_are_retry_exhausted() {
        assert_eq!(code(db("40001")), ErrorCode::RetryExhausted);
        assert_eq!(code(db("40P01")), ErrorCode::RetryExhausted);
    }

    #[test]
    fn other_errors_are_internal() {
        assert_eq!(code(db("23514")), ErrorCode::Internal);
        assert_eq!(code(db("22P02")), ErrorCode::Internal);
        assert_eq!(code(sqlx::Error::RowNotFound), ErrorCode::Internal);
        assert_eq!(map(db("XX000")).detail, "database error");
    }

    #[test]
    fn durations_past_i64_micros_are_internal() {
        assert_eq!(micros(Duration::from_millis(1_500)), Ok(1_500_000));
        assert_eq!(
            micros(Duration::MAX).map_err(|e| e.code),
            Err(ErrorCode::Internal)
        );
    }
}
