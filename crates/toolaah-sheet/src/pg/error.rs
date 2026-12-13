//! sqlx errors to the rollback seam error, with fixed details (see the module doc).

use crate::rollback::SeamError;

/// Maps a sqlx error to a seam error with a fixed detail.
pub(super) fn map(e: sqlx::Error) -> SeamError {
    match e {
        sqlx::Error::PoolTimedOut => SeamError::new("db: pool timed out"),
        _ => SeamError::new("db: query failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_timeout_is_fixed_text() {
        assert_eq!(map(sqlx::Error::PoolTimedOut).detail, "db: pool timed out");
    }

    #[test]
    fn other_errors_are_query_failed() {
        assert_eq!(map(sqlx::Error::RowNotFound).detail, "db: query failed");
        assert_eq!(map(sqlx::Error::PoolClosed).detail, "db: query failed");
        let e = sqlx::Error::Protocol("secret-host:5432 password=hunter2".into());
        assert_eq!(map(e).detail, "db: query failed");
    }
}
