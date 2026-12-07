//! `LedgerTx`: the port `Tx` over the open pack or reissue txn, so `Ledger::append` writes its event
//! in the same txn as the DO statements (CR-094; the pattern of `toolaah-trade`'s `pg/ledger_tx.rs`).

use std::future::Future;
use std::pin::Pin;

use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{Postgres, Row, Transaction};
use toolaah_ports::{Error, ErrorCode, Param, Tx};

use super::error::map;

/// Open write txn. Dropping it without `commit` rolls back; after a statement error it never
/// commits.
pub(super) struct LedgerTx {
    tx: Transaction<'static, Postgres>,
    failed: bool,
}

impl LedgerTx {
    /// Wraps `tx`, after every domain statement has run on it.
    pub(super) fn new(tx: Transaction<'static, Postgres>) -> LedgerTx {
        LedgerTx { tx, failed: false }
    }

    fn usable(&self) -> Result<(), Error> {
        if self.failed {
            return Err(aborted());
        }
        Ok(())
    }

    fn track<T>(&mut self, r: Result<T, sqlx::Error>) -> Result<T, Error> {
        r.map_err(|e| {
            self.failed = true;
            map(e)
        })
    }

    async fn run(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params).execute(&mut *self.tx).await;
        self.track(r).map(|done| done.rows_affected())
    }

    async fn first_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await;
        match self.track(r)? {
            Some(row) => {
                let v = row.try_get::<i64, _>(0);
                self.track(v).map(Some)
            }
            None => Ok(None),
        }
    }

    async fn finish(self) -> Result<(), Error> {
        let LedgerTx { tx, failed } = self;
        if failed {
            // Dropping the txn queues ROLLBACK; nothing it wrote commits.
            drop(tx);
            return Err(aborted());
        }
        tx.commit().await.map_err(map)
    }
}

fn aborted() -> Error {
    Error::new(
        ErrorCode::Internal,
        "txn had a statement error and is rolled back",
    )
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

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency of this crate.
impl Tx for LedgerTx {
    fn commit<'async_trait>(
        self: Box<Self>,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
    {
        Box::pin((*self).finish())
    }

    fn execute<'life0, 'life1, 'async_trait>(
        &'life0 mut self,
        sql: &'static str,
        params: &'life1 [Param],
    ) -> Pin<Box<dyn Future<Output = Result<u64, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.run(sql, params))
    }

    fn fetch_i64<'life0, 'life1, 'async_trait>(
        &'life0 mut self,
        sql: &'static str,
        params: &'life1 [Param],
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.first_i64(sql, params))
    }
}
