//! sqlx errors to port `Error` codes, as in `toolaah-db/src/db/error.rs` (04-lld/00-error-codes §2).
//! The detail is fixed: `Delivery` and `Vaults` copy it into their own errors.

use toolaah_ports::{Error, ErrorCode};

/// SQLSTATE to code: deadlock and serialization failure are `RETRY_EXHAUSTED`, `lock_timeout`
/// is `BUSY`, the rest is `INTERNAL` (04-lld/00-contracts-db-ledger.md §3).
fn code_for_sqlstate(state: Option<&str>) -> ErrorCode {
    match state {
        Some("40P01" | "40001") => ErrorCode::RetryExhausted,
        Some("55P03") => ErrorCode::Busy,
        _ => ErrorCode::Internal,
    }
}

/// Maps a sqlx error to a port error; a pool acquire timeout is `BUSY`.
pub(super) fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => code_for_sqlstate(db.code().as_deref()),
        _ => ErrorCode::Internal,
    };
    match code {
        ErrorCode::Busy => Error::new(code, "vault db: busy"),
        ErrorCode::RetryExhausted => Error::new(code, "vault db: conflict"),
        _ => Error::new(ErrorCode::Internal, "vault db: failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlstate_mapping() {
        assert_eq!(code_for_sqlstate(Some("55P03")), ErrorCode::Busy);
        assert_eq!(code_for_sqlstate(Some("40001")), ErrorCode::RetryExhausted);
        assert_eq!(code_for_sqlstate(Some("40P01")), ErrorCode::RetryExhausted);
        assert_eq!(code_for_sqlstate(Some("23505")), ErrorCode::Internal);
        assert_eq!(code_for_sqlstate(None), ErrorCode::Internal);
    }

    #[test]
    fn pool_timeout_is_busy() {
        let err = map(sqlx::Error::PoolTimedOut);
        assert_eq!(err.code, ErrorCode::Busy);
        assert_eq!(err.detail, "vault db: busy");
    }

    #[test]
    fn detail_never_carries_sqlx_text() {
        let err = map(sqlx::Error::Protocol("secret-row-value".into()));
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(err.detail, "vault db: failed");
    }
}
