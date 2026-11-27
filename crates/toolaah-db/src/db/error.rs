//! sqlx errors to port `Error` codes (04-lld/00-error-codes §2; contracts/errors.toml).

use toolaah_ports::{Error, ErrorCode};

/// SQLSTATE to code: deadlock and serialization failure retry, `lock_timeout` is busy, the rest is
/// internal (04-lld/00-contracts-db-ledger.md §3; contracts/errors.toml).
pub(crate) fn code_for_sqlstate(state: Option<&str>) -> ErrorCode {
    match state {
        Some("40P01" | "40001") => ErrorCode::RetryExhausted,
        Some("55P03") => ErrorCode::Busy,
        _ => ErrorCode::Internal,
    }
}

/// Maps a sqlx error to a port error; a pool acquire timeout is `BUSY` (04-lld/01-budgets-core M01).
pub(crate) fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => code_for_sqlstate(db.code().as_deref()),
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use toolaah_ports::ErrorCode;

    #[test]
    fn sqlstate_mapping() {
        assert_eq!(code_for_sqlstate(Some("40P01")), ErrorCode::RetryExhausted);
        assert_eq!(code_for_sqlstate(Some("40001")), ErrorCode::RetryExhausted);
        assert_eq!(code_for_sqlstate(Some("55P03")), ErrorCode::Busy);
        assert_eq!(code_for_sqlstate(Some("23505")), ErrorCode::Internal);
        assert_eq!(code_for_sqlstate(None), ErrorCode::Internal);
    }

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
        assert_eq!(map(sqlx::Error::RowNotFound).code, ErrorCode::Internal);
    }
}
