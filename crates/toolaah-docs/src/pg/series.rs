//! `SeriesStore` on Postgres (sql/0004 `series`) and the `Series` port over `SeriesNumbers`.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{DocKind, Error, ErrorCode, Param, Series, Tx};
use toolaah_types::IssuerId;

use super::kind_text;
use crate::series::{SeriesNumbers, SeriesStore};

/// The only `series` row lock; `series` comes after `doc_version` in the lock order.
const LOCK_NEXT_NO: &str =
    "select next_no::bigint from series where issuer_id = $1 and kind = $2 and fy = $3 for update";
const INSERT_ROW: &str = "insert into series (issuer_id, kind, fy, next_no) \
     values ($1, $2, $3, $4::int) on conflict (issuer_id, kind, fy) do nothing";
const WRITE_NEXT_NO: &str = "update series set next_no = $4::int, version = version + 1, \
     updated_at = now() where issuer_id = $1 and kind = $2 and fy = $3";

/// `series` rows in the caller's `Tx`; holds no pool and never commits.
#[derive(Clone, Copy, Debug, Default)]
pub struct PgSeriesStore;

impl PgSeriesStore {
    /// A store with no state of its own.
    pub fn new() -> PgSeriesStore {
        PgSeriesStore
    }
}

/// `$1..$3`: the series key, `fy` bound as given.
fn key(issuer_id: IssuerId, kind: DocKind, fy: &str) -> Result<Vec<Param>, Error> {
    Ok(vec![
        Param::I64(issuer_id.get()),
        Param::Text(kind_text(kind)?.into()),
        Param::Text(fy.to_owned().into()),
    ])
}

impl SeriesStore for PgSeriesStore {
    async fn lock_next_no(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> Result<Option<i32>, Error> {
        let params = key(issuer_id, kind, fy)?;
        tx.fetch_i64(LOCK_NEXT_NO, &params)
            .await?
            .map(|n| {
                i32::try_from(n)
                    .map_err(|_| Error::new(ErrorCode::Internal, "series next_no range"))
            })
            .transpose()
    }

    async fn insert_row(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> Result<(), Error> {
        let mut params = key(issuer_id, kind, fy)?;
        params.push(Param::I64(i64::from(next_no)));
        match tx.execute(INSERT_ROW, &params).await? {
            0 => Err(Error::new(
                ErrorCode::SeriesConflict,
                "series row already exists",
            )),
            _ => Ok(()),
        }
    }

    async fn write_next_no(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> Result<(), Error> {
        let mut params = key(issuer_id, kind, fy)?;
        params.push(Param::I64(i64::from(next_no)));
        match tx.execute(WRITE_NEXT_NO, &params).await? {
            0 => Err(Error::new(ErrorCode::Internal, "series row missing")),
            _ => Ok(()),
        }
    }
}

/// `toolaah_ports::Series` over [`SeriesNumbers`] on [`PgSeriesStore`], in the caller's `Tx`.
pub struct PgSeries {
    numbers: SeriesNumbers<PgSeriesStore>,
}

impl PgSeries {
    /// The adapter; it holds no pool.
    pub fn new() -> PgSeries {
        PgSeries {
            numbers: SeriesNumbers::new(PgSeriesStore::new()),
        }
    }
}

impl Default for PgSeries {
    fn default() -> PgSeries {
        PgSeries::new()
    }
}

// Hand-expanded `#[async_trait]` signature: the crate has `async-trait` only as a dev-dependency.
impl Series for PgSeries {
    fn next<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &'life2 str,
    ) -> Pin<Box<dyn Future<Output = Result<i32, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.numbers.next(tx, issuer_id, kind, fy))
    }
}
