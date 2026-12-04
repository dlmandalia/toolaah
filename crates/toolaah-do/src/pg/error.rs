//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; mirrors `toolaah-db` `db/error.rs`).

use toolaah_ports::{Error, ErrorCode};

/// `do_number`'s `unique (series_id, n, rev)` (sql/0201).
const DO_NUMBER_UNIQUE: &str = "do_number_series_id_n_rev_key";
/// `doc.vault_id references vault (id)` (sql/0004).
const DOC_VAULT_FKEY: &str = "doc_vault_id_fkey";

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
        (Some("40001" | "40P01"), _) => {
            Error::new(ErrorCode::RetryExhausted, "db: serialization failure or deadlock")
        }
        (Some("23505"), Some(DO_NUMBER_UNIQUE)) => {
            Error::new(ErrorCode::SeriesConflict, "DO number is already used")
        }
        (Some("23503"), Some(DOC_VAULT_FKEY)) => Error::new(ErrorCode::NotFound, "vault not found"),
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
        assert_eq!(classify(Some("40001"), None).code, ErrorCode::RetryExhausted);
        assert_eq!(classify(Some("40P01"), None).code, ErrorCode::RetryExhausted);
    }

    #[test]
    fn do_number_unique_is_series_conflict() {
        let e = classify(Some("23505"), Some(DO_NUMBER_UNIQUE));
        assert_eq!(e.code, ErrorCode::SeriesConflict);
        assert_eq!(
            classify(Some("23505"), Some("asset_pkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn doc_vault_fkey_is_not_found() {
        let e = classify(Some("23503"), Some(DOC_VAULT_FKEY));
        assert_eq!((e.code, e.detail.as_ref()), (ErrorCode::NotFound, "vault not found"));
        assert_eq!(
            classify(Some("23503"), Some("doc_issuer_id_fkey")).code,
            ErrorCode::Internal
        );
    }

    #[test]
    fn unknown_sqlstate_is_internal() {
        assert_eq!(classify(Some("22P02"), None).code, ErrorCode::Internal);
        assert_eq!(classify(None, None).code, ErrorCode::Internal);
    }
}
