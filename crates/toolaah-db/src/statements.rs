//! sqlx-backed statement helpers for [`toolaah_ports::Tx`] (CR-008 / ADR-025).
//!
//! The live `PgTx` adapter is owned by U1.1 (job 012, parked for Docker) and
//! should call these so `Box<dyn Tx>` and the inherent methods stay in sync.
//! This file lives at the crate root so it does not touch `src/db/mod.rs`.

use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{Postgres, Row, Transaction};
use toolaah_ports::{Error, ErrorCode, Param};

fn map(err: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, err.to_string())
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.as_ref()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

/// Runs one statement inside an open Postgres transaction.
#[allow(clippy::result_large_err)]
pub async fn execute(
    tx: &mut Transaction<'_, Postgres>,
    sql: &'static str,
    params: &[Param],
) -> Result<u64, Error> {
    let done = bind(sqlx::query(sql), params)
        .execute(&mut **tx)
        .await
        .map_err(map)?;
    Ok(done.rows_affected())
}

/// Runs one query; returns column 0 of the first row as `bigint`.
#[allow(clippy::result_large_err)]
pub async fn fetch_i64(
    tx: &mut Transaction<'_, Postgres>,
    sql: &'static str,
    params: &[Param],
) -> Result<Option<i64>, Error> {
    match bind(sqlx::query(sql), params)
        .fetch_optional(&mut **tx)
        .await
        .map_err(map)?
    {
        Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(map),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::bind;
    use toolaah_ports::Param;

    #[test]
    fn bind_accepts_the_three_param_kinds() {
        let params = [Param::I64(1), Param::Text(::std::borrow::Cow::Borrowed("x")), Param::Bool(true)];
        let _ = bind(sqlx::query("SELECT $1, $2, $3"), &params);
    }
}
