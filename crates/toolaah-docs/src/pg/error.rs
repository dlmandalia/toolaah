//! sqlx error to port error, with the rules of `toolaah-db`'s `map` (04-lld/00-error-codes §2).

use toolaah_ports::{Error, ErrorCode};

/// Deadlock and serialization failure are `RETRY_EXHAUSTED`, `lock_timeout` and pool timeout are
/// `BUSY`, everything else (unique violation 23505 included) is `INTERNAL`. The detail is fixed: it
/// never carries the sqlx message, SQL text or a bound value.
pub(super) fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "database pool busy"),
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => {
                Error::new(ErrorCode::RetryExhausted, "database txn must retry")
            }
            Some("55P03") => Error::new(ErrorCode::Busy, "database lock timeout"),
            _ => Error::new(ErrorCode::Internal, "database error"),
        },
        _ => Error::new(ErrorCode::Internal, "database error"),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::error::Error as StdError;
    use std::fmt;

    use sqlx::error::{DatabaseError, ErrorKind};
    use toolaah_ports::ErrorCode;

    use super::map;

    /// A database error with only a SQLSTATE and a message that must not leak.
    #[derive(Debug)]
    struct Sqlstate(&'static str);

    impl fmt::Display for Sqlstate {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("secret value in message")
        }
    }

    impl StdError for Sqlstate {}

    impl DatabaseError for Sqlstate {
        fn message(&self) -> &str {
            "secret value in message"
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            Some(Cow::Borrowed(self.0))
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

    fn mapped(state: &'static str) -> toolaah_ports::Error {
        map(sqlx::Error::Database(Box::new(Sqlstate(state))))
    }

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
    }

    #[test]
    fn lock_timeout_55p03_is_busy() {
        assert_eq!(mapped("55P03").code, ErrorCode::Busy);
    }

    #[test]
    fn serialization_failure_40001_is_retry_exhausted() {
        assert_eq!(mapped("40001").code, ErrorCode::RetryExhausted);
    }

    #[test]
    fn deadlock_40p01_is_retry_exhausted() {
        assert_eq!(mapped("40P01").code, ErrorCode::RetryExhausted);
    }

    #[test]
    fn unique_violation_23505_is_internal() {
        assert_eq!(mapped("23505").code, ErrorCode::Internal);
    }

    #[test]
    fn unknown_sqlstate_is_internal() {
        assert_eq!(mapped("XX000").code, ErrorCode::Internal);
        assert_eq!(map(sqlx::Error::RowNotFound).code, ErrorCode::Internal);
    }

    #[test]
    fn detail_never_carries_the_message() {
        for state in ["55P03", "40001", "40P01", "23505", "XX000"] {
            assert!(!mapped(state).detail.contains("secret"));
        }
    }
}
