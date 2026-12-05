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

/// Maps a sqlx error to a port error; a pool acquire timeout is `BUSY`. For every arm the detail is
/// a fixed string or a SQLSTATE only: a database error carries its SQLSTATE, never the server
/// message, and any other error is `db: driver error`, so no sqlx error text (server message,
/// driver or connection text, bound values) reaches the detail.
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
        _ => Error::new(ErrorCode::Internal, "db: driver error"),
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
        assert_eq!(map(sqlx::Error::PoolTimedOut).detail, "db: pool timed out");
    }

    #[test]
    fn row_not_found_has_fixed_detail() {
        let e = map(sqlx::Error::RowNotFound);
        assert_eq!(e.code, ErrorCode::Internal);
        assert_eq!(e.detail, "db: driver error");
    }

    #[test]
    fn protocol_text_never_reaches_detail() {
        let marker = "SECRET-MARKER host=10.0.0.1";
        let e = map(sqlx::Error::Protocol(marker.to_owned()));
        assert_eq!(e.code, ErrorCode::Internal);
        assert_eq!(e.detail, "db: driver error");
        assert!(!e.detail.contains("SECRET-MARKER"));
        assert!(!e.detail.contains("10.0.0.1"));
    }
}
