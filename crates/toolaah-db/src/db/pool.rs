//! `PgDb`: the three pool classes, `Db::tx()` and the cached quorum pre-check
//! (04-lld/00-contracts-db-ledger.md §3; 04-lld/01-budgets-core M01).
//!
//! `DbConfig.standbys_needed` comes from `db.sync_mode` (CR-205): with 1 (`vps`, the default) every
//! `begin_with` runs the cached quorum pre-check and `Db::quorum_probe` probes `standby_name`; with
//! 0 (`single_node` or `async`, chosen only by that config value) neither one queries
//! `pg_stat_replication` and both pass.
//!
//! Reconnect (CR-215): the pools open connections lazily and keep sqlx's default
//! test-before-acquire, so after a Postgres restart an idle connection that Postgres closed fails
//! its ping at acquire and is replaced by a new one; writes, reads and the outbox serve again with
//! no core restart (`crates/toolaah-core-bin/tests/pg_restart.rs`). While Postgres is down an
//! acquire fails within the class acquire timeout (`BUSY`), and a broken transaction rolls back on
//! drop. The `toolaah_mon` connection is not a pool: `MonConn` in `mon.rs` reopens it with backoff.

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::pool::PoolConnection;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgPool, Postgres};
use toolaah_ports::{Clock, Db, Error, ErrorCode, Tx};

use super::error::map;
use super::quorum::{QuorumCache, probe};
use super::tx::{PgTx, TxOpts};

/// Size and acquire timeout of one pool class (04-lld/01-budgets-core M01).
#[derive(Clone, Debug)]
pub struct ClassConfig {
    /// Max connections in the class.
    pub max: u32,
    /// How long an acquire waits before `BUSY`.
    pub acquire_timeout: Duration,
}

/// Everything `PgDb` is built from (04-lld/00-contracts-db-ledger.md §3; 04-lld/01-budgets-core M01).
#[derive(Clone, Debug)]
pub struct DbConfig {
    /// Primary connection URL.
    pub primary_url: String,
    /// `application_name` of the sync standby the quorum probe looks for.
    pub standby_name: String,
    /// Standbys `db.sync_mode` needs: 1 for `vps` (default), 0 for `single_node` / `async`, which
    /// skips the quorum probe (CR-205).
    pub standbys_needed: u8,
    /// Writes class: save txns.
    pub writes: ClassConfig,
    /// Reads class: snapshots and the quorum probe.
    pub reads: ClassConfig,
    /// Outbox class: outbox workers.
    pub outbox: ClassConfig,
    /// Prepared statement cache capacity per connection.
    pub statement_cache: usize,
    /// Deadline `Db::tx()` uses, from now (57.85 s task deadline, 00-claim-state).
    pub tx_deadline: Duration,
}

impl DbConfig {
    /// Shipped M01 values: writes 8 / reads 6 / outbox 2, cache 64, writes acquire 1 s, standby `vps`,
    /// 1 standby needed.
    pub fn new(primary_url: impl Into<String>) -> DbConfig {
        DbConfig {
            primary_url: primary_url.into(),
            standby_name: "vps".to_owned(),
            standbys_needed: 1,
            writes: ClassConfig {
                max: 8,
                acquire_timeout: Duration::from_secs(1),
            },
            reads: ClassConfig {
                max: 6,
                acquire_timeout: Duration::from_secs(1),
            },
            outbox: ClassConfig {
                max: 2,
                acquire_timeout: Duration::from_secs(1),
            },
            statement_cache: 64,
            tx_deadline: Duration::from_millis(57_850),
        }
    }
}

/// M01 `Db` on Postgres: three lazy pool classes on the primary plus the quorum cache.
pub struct PgDb {
    writes: PgPool,
    reads: PgPool,
    outbox: PgPool,
    writes_acquire: Duration,
    standby_name: String,
    standbys_needed: u8,
    tx_deadline: Duration,
    clock: Arc<dyn Clock>,
    quorum: Mutex<QuorumCache>,
}

impl PgDb {
    /// Builds the pools lazily (no connection is opened here); call inside a tokio runtime.
    pub fn new(cfg: DbConfig, clock: Arc<dyn Clock>) -> Result<PgDb, Error> {
        let opts = PgConnectOptions::from_str(&cfg.primary_url)
            .map_err(|e| Error::new(ErrorCode::Internal, format!("db url: {e}")))?
            .statement_cache_capacity(cfg.statement_cache);
        let class = |c: &ClassConfig| {
            PgPoolOptions::new()
                .max_connections(c.max)
                .acquire_timeout(c.acquire_timeout)
                .connect_lazy_with(opts.clone())
        };
        Ok(PgDb {
            writes: class(&cfg.writes),
            reads: class(&cfg.reads),
            outbox: class(&cfg.outbox),
            writes_acquire: cfg.writes.acquire_timeout,
            standby_name: cfg.standby_name,
            standbys_needed: cfg.standbys_needed,
            tx_deadline: cfg.tx_deadline,
            clock,
            quorum: Mutex::new(QuorumCache::default()),
        })
    }

    /// Writes class, for adapters that run their own write txns (CR-117).
    pub fn writes(&self) -> &PgPool {
        &self.writes
    }

    /// Reads class, for later modules' snapshot queries.
    pub fn reads(&self) -> &PgPool {
        &self.reads
    }

    /// Outbox class, for the outbox workers.
    pub fn outbox(&self) -> &PgPool {
        &self.outbox
    }

    /// The options `Db::tx()` uses: default deadline from now and the writes acquire timeout.
    pub fn default_opts(&self) -> TxOpts {
        let now = self.clock.monotonic();
        TxOpts {
            deadline: now.checked_add(self.tx_deadline).unwrap_or(now),
            acquire_timeout: self.writes_acquire,
        }
    }

    /// Begins a write txn with a caller deadline and acquire timeout (claim path <= 250 ms), in the
    /// order of 04-lld/00-contracts-db-ledger.md §3: deadline, quorum, acquire, BEGIN, lock_timeout.
    /// The quorum step is skipped when no standby is needed.
    pub async fn begin_with(&self, opts: TxOpts) -> Result<PgTx, Error> {
        if self.remaining(&opts).is_zero() {
            return Err(deadline());
        }
        if self.standbys_needed != 0 {
            self.quorum_check().await?;
        }
        let wait = opts.acquire_timeout.min(self.remaining(&opts));
        if wait.is_zero() {
            return Err(deadline());
        }
        let conn = self.acquire_writes(wait).await?;
        let lock_timeout = || self.remaining(&opts).as_millis().max(1);
        PgTx::begin(conn, opts.deadline, lock_timeout, self.clock.clone()).await
    }

    fn remaining(&self, opts: &TxOpts) -> Duration {
        opts.deadline
            .as_duration()
            .saturating_sub(self.clock.monotonic().as_duration())
    }

    async fn acquire_writes(&self, wait: Duration) -> Result<PoolConnection<Postgres>, Error> {
        let now = self.clock.monotonic();
        let at = now.checked_add(wait).unwrap_or(now);
        tokio::select! {
            conn = self.writes.acquire() => conn.map_err(map),
            () = self.clock.sleep_until(at) => Err(Error::new(
                ErrorCode::Busy,
                format!("writes pool acquire timed out after {} ms", wait.as_millis()),
            )),
        }
    }

    /// Quorum pre-check, cached for < 1 s on the `Clock` port (04-lld/00-contracts-db-ledger.md §3).
    async fn quorum_check(&self) -> Result<(), Error> {
        let now = self.clock.monotonic();
        let cached = self
            .quorum
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(now);
        match cached {
            Some(true) => Ok(()),
            Some(false) => Err(Error::new(
                ErrorCode::QuorumLost,
                format!("standby {} quorum lost (cached)", self.standby_name),
            )),
            None => {
                let result = probe(&self.reads, &self.standby_name).await;
                self.quorum
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .put(now, result.is_ok());
                result
            }
        }
    }
}

fn deadline() -> Error {
    Error::new(ErrorCode::Deadline, "txn deadline passed before BEGIN")
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency of this crate.
impl Db for PgDb {
    fn tx<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, Box<dyn Tx>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let tx = self.begin_with(self.default_opts()).await?;
            Ok(Box::new(tx) as Box<dyn Tx>)
        })
    }

    fn quorum_probe<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if self.standbys_needed == 0 {
                return Ok(());
            }
            probe(&self.reads, &self.standby_name).await
        })
    }
}
