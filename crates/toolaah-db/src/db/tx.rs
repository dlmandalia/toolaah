//! `PgTx`: statements inside a READ COMMITTED txn and the never-cancelled COMMIT
//! (04-lld/00-contracts-db-ledger.md §3).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use sqlx::pool::PoolConnection;
use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{Postgres, Row, SqlSafeStr, Transaction};
use toolaah_ports::{Clock, Error, ErrorCode, Mono, Param, Tx};

use super::error::map;

/// Caller deadline and writes acquire timeout for `PgDb::begin_with`.
#[derive(Clone, Copy, Debug)]
pub struct TxOpts {
    /// Txn deadline on the `Clock` port's monotonic time.
    pub deadline: Mono,
    /// Writes pool acquire timeout (claim path <= 250 ms, other writes 1 s).
    pub acquire_timeout: Duration,
}

/// Open write txn. Dropping it without `commit` rolls back; after a statement error it never commits.
pub struct PgTx {
    tx: Transaction<'static, Postgres>,
    failed: bool,
    deadline: Mono,
    clock: Arc<dyn Clock>,
}

impl PgTx {
    /// BEGIN READ COMMITTED on `conn`, then `lock_timeout` = remaining deadline in ms.
    pub(crate) async fn begin(
        conn: PoolConnection<Postgres>,
        deadline: Mono,
        lock_timeout_ms: impl Fn() -> u128,
        clock: Arc<dyn Clock>,
    ) -> Result<PgTx, Error> {
        let mut tx = Transaction::begin(
            conn,
            Some("BEGIN ISOLATION LEVEL READ COMMITTED".into_sql_str()),
        )
        .await
        .map_err(map)?;
        sqlx::query("SELECT set_config('lock_timeout', $1, true)")
            .bind(format!("{}ms", lock_timeout_ms()))
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(PgTx {
            tx,
            failed: false,
            deadline,
            clock,
        })
    }

    /// `Tx::execute`: one statement with bound parameters; returns the affected row count.
    async fn run(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params).execute(&mut *self.tx).await;
        self.track(r).map(|done| done.rows_affected())
    }

    /// `Tx::fetch_i64`: one query with bound parameters; returns column 0 of the first row as `bigint`.
    async fn fetch(&mut self, sql: &'static str, params: &[Param]) -> Result<Option<i64>, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await;
        match self.track(r)? {
            Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(|e| {
                self.failed = true;
                map(e)
            }),
            None => Ok(None),
        }
    }

    /// `Tx::fetch_text`: one query with bound parameters; returns column 0 of the first row as `text`.
    async fn fetch_str(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<String>, Error> {
        self.usable()?;
        let r = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await;
        match self.track(r)? {
            Some(row) => row.try_get::<String, _>(0).map(Some).map_err(|e| {
                self.failed = true;
                map(e)
            }),
            None => Ok(None),
        }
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

    /// Detached COMMIT, waited on until the deadline (04-lld/00-contracts-db-ledger.md §3, F3).
    async fn commit_detached(self) -> Result<(), Error> {
        let PgTx {
            tx,
            failed,
            deadline,
            clock,
        } = self;
        if failed {
            // Dropping the txn queues ROLLBACK; nothing it wrote commits.
            drop(tx);
            return Err(aborted());
        }
        // The task owns the connection and is never aborted: dropping its handle only detaches it.
        let commit = tokio::spawn(tx.commit());
        tokio::select! {
            biased;
            joined = commit => match joined {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(held(format!("COMMIT failed, outcome unknown: {e}"))),
                Err(e) => Err(held(format!("COMMIT task ended, outcome unknown: {e}"))),
            },
            () = clock.sleep_until(deadline) => {
                Err(held("txn deadline passed during COMMIT, outcome unknown".to_owned()))
            }
        }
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

fn aborted() -> Error {
    Error::new(
        ErrorCode::Internal,
        "txn had a statement error and is rolled back",
    )
}

fn held(detail: String) -> Error {
    Error::new(ErrorCode::Held, detail)
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency of this crate.
impl Tx for PgTx {
    fn commit<'async_trait>(
        self: Box<Self>,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
    {
        Box::pin((*self).commit_detached())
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
        Box::pin(self.fetch(sql, params))
    }

    fn fetch_text<'life0, 'life1, 'async_trait>(
        &'life0 mut self,
        sql: &'static str,
        params: &'life1 [Param],
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.fetch_str(sql, params))
    }
}
