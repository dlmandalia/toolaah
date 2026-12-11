//! `LedgerTx`: the port `Tx` over an open sqlx transaction, so `Ledger::append` writes in the
//! same transaction as the trade statements (modelled on `toolaah-db`'s `PgTx`).

use async_trait::async_trait;
use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{Postgres, Row, Transaction};
use toolaah_ports::{Error, Param, Tx};

use super::error::{aborted, held, map};

/// Open write transaction. Dropping it without `commit` rolls back; after a statement error it
/// never commits.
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

#[async_trait]
impl Tx for LedgerTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let LedgerTx { tx, failed } = *self;
        if failed {
            // Dropping the txn queues ROLLBACK; nothing it wrote commits.
            drop(tx);
            return Err(aborted());
        }
        tx.commit().await.map_err(held)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params).execute(&mut *self.tx).await;
        self.track(r).map(|done| done.rows_affected())
    }

    async fn fetch_i64(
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
}
