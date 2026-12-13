//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; the read-only subset of
//! `toolaah-asks` `pg/error.rs`).

use toolaah_ports::{Error, ErrorCode};

/// Maps a sqlx error to a port error with a fixed detail.
pub(super) fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "db: pool timed out"),
        sqlx::Error::Database(db) => classify(db.code().as_deref()),
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

/// SQLSTATE to code and detail.
fn classify(state: Option<&str>) -> Error {
    match state {
        Some("55P03") => Error::new(ErrorCode::Busy, "db: lock timeout"),
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
    }

    #[test]
    fn lock_timeout_is_busy() {
        assert_eq!(classify(Some("55P03")).code, ErrorCode::Busy);
    }

    #[test]
    fn row_not_found_is_internal() {
        let e = map(sqlx::Error::RowNotFound);
        assert_eq!(
            (e.code, e.detail.as_ref()),
            (ErrorCode::Internal, "db: query failed")
        );
    }

    #[test]
    fn unknown_sqlstate_is_internal() {
        for state in [Some("42P01"), Some("40001"), Some("23505"), None] {
            let e = classify(state);
            assert_eq!(
                (e.code, e.detail.as_ref()),
                (ErrorCode::Internal, "db: query failed")
            );
        }
    }
}
