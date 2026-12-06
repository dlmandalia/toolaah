//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; mirrors `toolaah-do` `pg/error.rs`).

use toolaah_ports::{Error, ErrorCode};

/// `ask.q_no text not null unique` (sql/0005).
const ASK_Q_NO_KEY: &str = "ask_q_no_key";
/// `ask.kind` check (sql/0005, recreated by sql/0210).
const ASK_KIND_CHECK: &str = "ask_kind_check";
/// `series.issuer_id references issuer (id)` (sql/0004).
const SERIES_ISSUER_FKEY: &str = "series_issuer_id_fkey";

/// Maps a sqlx error to a port error with a fixed detail.
pub(super) fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "db: pool timed out"),
        sqlx::Error::Database(db) => classify(db.code().as_deref(), db.constraint()),
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

/// SQLSTATE and constraint name to code and detail.
fn classify(state: Option<&str>, constraint: Option<&str>) -> Error {
    match (state, constraint) {
        (Some("55P03"), _) => Error::new(ErrorCode::Busy, "db: lock timeout"),
        (Some("40001" | "40P01"), _) => Error::new(
            ErrorCode::RetryExhausted,
            "db: serialization failure or deadlock",
        ),
        (Some("23505"), Some(ASK_Q_NO_KEY)) => {
            Error::new(ErrorCode::SeriesConflict, "ask number is already used")
        }
        (Some("22P02"), _) => {
            Error::new(ErrorCode::Validation, "ask payload or answer is not JSON")
        }
        (Some("23514"), Some(ASK_KIND_CHECK)) => {
            Error::new(ErrorCode::Validation, "ask kind is not allowed")
        }
        (Some("23503"), Some(SERIES_ISSUER_FKEY)) => {
            Error::new(ErrorCode::Validation, "ask series issuer not found")
        }
        _ => Error::new(ErrorCode::Internal, "db: query failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
        assert_eq!(map(sqlx::Error::RowNotFound).code, ErrorCode::Internal);
    }

    #[test]
    fn lock_timeout_is_busy() {
        assert_eq!(classify(Some("55P03"), None).code, ErrorCode::Busy);
    }

    #[test]
    fn serialization_and_deadlock_are_retry_exhausted() {
        assert_eq!(
            classify(Some("40001"), None).code,
            ErrorCode::RetryExhausted
        );
        assert_eq!(
            classify(Some("40P01"), None).code,
            ErrorCode::RetryExhausted
        );
    }

    #[test]
    fn ask_q_no_unique_is_series_conflict() {
        let e = classify(Some("23505"), Some(ASK_Q_NO_KEY));
        assert_eq!(e.code, ErrorCode::SeriesConflict);
        assert_eq!(
            classify(Some("23505"), Some("ask_pkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn invalid_json_is_validation() {
        assert_eq!(classify(Some("22P02"), None).code, ErrorCode::Validation);
    }

    #[test]
    fn kind_check_is_validation() {
        let e = classify(Some("23514"), Some(ASK_KIND_CHECK));
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(
            classify(Some("23514"), Some("ask_state_check")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn series_issuer_fkey_is_validation() {
        let e = classify(Some("23503"), Some(SERIES_ISSUER_FKEY));
        assert_eq!(
            (e.code, e.detail.as_ref()),
            (ErrorCode::Validation, "ask series issuer not found")
        );
        assert_eq!(
            classify(Some("23503"), Some("doc_issuer_id_fkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn unknown_sqlstate_is_internal() {
        let e = classify(Some("42P01"), None);
        assert_eq!(
            (e.code, e.detail.as_ref()),
            (ErrorCode::Internal, "db: query failed")
        );
        assert_eq!(classify(None, None).code, ErrorCode::Internal);
    }
}
