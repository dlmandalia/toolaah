//! sqlx errors to port `Error` codes: a local copy of `toolaah-db`'s mapping
//! (04-lld/00-error-codes §2; 04-lld/00-contracts-db-ledger.md §3; contracts/errors.toml).

use std::borrow::Cow;

use toolaah_ports::{Error, ErrorCode};

/// The live-bar index; a 23505 on it is `BAR_ALLOCATED` (sql/0003, NFR-24).
const BAR_LIVE_UQ: &str = "allocation_bar_live_uq";

/// SQLSTATE and constraint to code: deadlock and serialization failure retry, `lock_timeout` is
/// busy, a live-bar clash is `BAR_ALLOCATED`, the rest is internal.
fn code_for(state: Option<&str>, constraint: Option<&str>) -> ErrorCode {
    match (state, constraint) {
        (Some("40P01" | "40001"), _) => ErrorCode::RetryExhausted,
        (Some("55P03"), _) => ErrorCode::Busy,
        (Some("23505"), Some(BAR_LIVE_UQ)) => ErrorCode::BarAllocated,
        _ => ErrorCode::Internal,
    }
}

/// Maps a sqlx error to a port error; a pool acquire timeout is `BUSY`. A database error carries
/// only its SQLSTATE, never the server message, so no bound value reaches the detail.
pub(crate) fn map(e: sqlx::Error) -> Error {
    match &e {
        sqlx::Error::PoolTimedOut => Error::new(ErrorCode::Busy, "db: pool timed out"),
        sqlx::Error::Database(db) => {
            let state = db.code();
            let code = code_for(state.as_deref(), db.constraint());
            let detail = match state {
                Some(s) => Cow::Owned(format!("db: SQLSTATE {s}")),
                None => Cow::Borrowed("db: database error"),
            };
            Error::new(code, detail)
        }
        _ => Error::new(ErrorCode::Internal, format!("db: {e}")),
    }
}

/// An `INTERNAL` error with a fixed detail.
pub(crate) fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlstate_mapping() {
        assert_eq!(code_for(Some("40P01"), None), ErrorCode::RetryExhausted);
        assert_eq!(code_for(Some("40001"), None), ErrorCode::RetryExhausted);
        assert_eq!(code_for(Some("55P03"), None), ErrorCode::Busy);
        assert_eq!(
            code_for(Some("23505"), Some(BAR_LIVE_UQ)),
            ErrorCode::BarAllocated
        );
        assert_eq!(
            code_for(Some("23505"), Some("trade_ref_key")),
            ErrorCode::Internal
        );
        assert_eq!(code_for(Some("23505"), None), ErrorCode::Internal);
        assert_eq!(code_for(None, None), ErrorCode::Internal);
    }

    #[test]
    fn pool_timeout_is_busy() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).code, ErrorCode::Busy);
        assert_eq!(map(sqlx::Error::RowNotFound).code, ErrorCode::Internal);
    }
}
