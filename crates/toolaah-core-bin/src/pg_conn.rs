//! The Postgres step-4 connector and the `toolaah_mon` handle (CR-215: moved from `app.rs`).
//!
//! [`PgConnector`] opens the M01 pools through `toolaah-db` plus the dedicated `toolaah_mon`
//! connection, and scrubs every password from its errors. [`PgMon`] runs the `Mon` queries on that
//! connection.

use std::sync::Arc;

use sqlx::{Connection, PgConnection};
use tokio::sync::Mutex;
use toolaah_clock::Clock;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::{Error, ErrorCode};

use crate::app::{Connected, Connector, StartConfig, scrub};
use crate::state::{BoxFut, FenceProbe, Mon, Standby};

/// M01 pools through `toolaah-db` plus the dedicated `toolaah_mon` connection (step 4).
pub struct PgConnector {
    clock: Arc<dyn Clock>,
}

impl PgConnector {
    /// A connector whose pools time out on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> PgConnector {
        PgConnector { clock }
    }
}

fn db_err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorCode::Internal, e.to_string())
}

impl Connector for PgConnector {
    fn connect<'a>(&'a self, cfg: &'a StartConfig) -> BoxFut<'a, Connected> {
        Box::pin(async move {
            let attempt = async {
                let db_cfg = DbConfig {
                    standbys_needed: cfg.standbys_needed,
                    ..DbConfig::new(cfg.db_url.clone())
                };
                let db = PgDb::new(db_cfg, self.clock.clone())?;
                sqlx::query("SELECT 1")
                    .execute(db.reads())
                    .await
                    .map_err(db_err)?;
                let mon = PgConnection::connect(&cfg.mon_url).await.map_err(db_err)?;
                let db = Arc::new(db);
                Ok(Connected {
                    db: db.clone(),
                    pg: Some(db),
                    mon: Arc::new(PgMon::new(mon)),
                })
            };
            attempt.await.map_err(|e| scrub(e, cfg))
        })
    }
}

/// The dedicated non-pool `toolaah_mon` connection.
pub struct PgMon {
    conn: Mutex<PgConnection>,
}

impl PgMon {
    /// Wraps an open connection.
    pub fn new(conn: PgConnection) -> PgMon {
        PgMon {
            conn: Mutex::new(conn),
        }
    }
}

fn lsn(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

impl Mon for PgMon {
    fn fence_probe(&self) -> BoxFut<'_, FenceProbe> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let (read_only, wal_end, flush): (bool, i64, Option<i64>) = sqlx::query_as(
                "SELECT current_setting('default_transaction_read_only') = 'on', \
                 (pg_current_wal_lsn() - '0/0'::pg_lsn)::bigint, \
                 (SELECT max(flush_lsn - '0/0'::pg_lsn) FROM pg_stat_replication)::bigint",
            )
            .fetch_one(&mut *c)
            .await
            .map_err(db_err)?;
            Ok(FenceProbe {
                read_only,
                wal_end: lsn(wal_end),
                standby_flush: flush.map(lsn),
            })
        })
    }

    fn current_wal_lsn(&self) -> BoxFut<'_, u64> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let (l0,): (i64,) =
                sqlx::query_as("SELECT (pg_current_wal_lsn() - '0/0'::pg_lsn)::bigint")
                    .fetch_one(&mut *c)
                    .await
                    .map_err(db_err)?;
            Ok(lsn(l0))
        })
    }

    fn standbys(&self) -> BoxFut<'_, Vec<Standby>> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let rows: Vec<(String, bool, i64, Option<i64>)> = sqlx::query_as(
                "SELECT application_name, state = 'streaming', \
                 coalesce((flush_lsn - '0/0'::pg_lsn)::bigint, 0), \
                 (extract(epoch FROM flush_lag) * 1000)::bigint \
                 FROM pg_stat_replication",
            )
            .fetch_all(&mut *c)
            .await
            .map_err(db_err)?;
            Ok(rows
                .into_iter()
                .map(|(name, streaming, flush, lag)| Standby {
                    name,
                    streaming,
                    flush_lsn: lsn(flush),
                    flush_lag_ms: lag.map(lsn),
                })
                .collect())
        })
    }
}
