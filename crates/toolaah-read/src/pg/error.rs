//! sqlx errors to `StoreError` (04-lld/00-error-codes.md §1-§3). No detail carries a DB message,
//! SQL text or bound value.

use toolaah_ports::{Error, ErrorCode};

use crate::pending_delivery::StoreError;

/// SQLSTATE 57014 (`query_canceled`, raised by `statement_timeout`) is
/// [`StoreError::StatementTimeout`]; everything else is `INTERNAL` "database error".
pub(super) fn map(e: sqlx::Error) -> StoreError {
    match &e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("57014") => {
            StoreError::StatementTimeout
        }
        _ => StoreError::Other(Error::new(ErrorCode::Internal, "database error")),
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
    use crate::pending_delivery::StoreError;

    /// A DB error with a SQLSTATE and a message that must never leak.
    #[derive(Debug)]
    struct FakeDb {
        code: &'static str,
    }

    const SECRET: &str =
        "canceling statement: SELECT * FROM trade WHERE ref = '; DROP TABLE trade; --'";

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

    /// Asserts `e` maps to `INTERNAL` "database error" with no field and nothing of [`SECRET`].
    fn assert_internal(e: sqlx::Error) {
        match map(e) {
            StoreError::Other(err) => {
                assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
                assert_eq!(err.detail, "database error");
                assert!(err.fields.is_empty(), "{err:?}");
                let shown = format!("{err:?}");
                assert!(!shown.contains("DROP"), "{shown}");
                assert!(!shown.contains("SELECT"), "{shown}");
                assert!(!shown.contains("canceling"), "{shown}");
            }
            StoreError::StatementTimeout => unreachable!("not a 57014"),
        }
    }

    #[test]
    fn pg_map_57014_is_statement_timeout() {
        assert!(matches!(map(db("57014")), StoreError::StatementTimeout));
    }

    #[test]
    fn pg_map_other_sqlstate_is_internal() {
        assert_internal(db("XX000"));
        assert_internal(db("55P03"));
        assert_internal(db("40001"));
    }

    #[test]
    fn pg_map_row_not_found_and_pool_timeout_are_internal() {
        assert_internal(sqlx::Error::RowNotFound);
        assert_internal(sqlx::Error::PoolTimedOut);
    }

    #[test]
    fn pg_map_never_leaks_the_db_message() {
        for e in [db("57014"), db("XX000")] {
            let shown = format!("{:?}", map(e));
            assert!(!shown.contains(SECRET), "{shown}");
            assert!(!shown.contains("DROP TABLE"), "{shown}");
        }
    }
}
