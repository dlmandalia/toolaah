//! The stack's Postgres as the re-allot port sees it (CR-181, CR-186):
//! the `metric_latency` `path = 'reallot'` rows, read only. The driver
//! writes nothing to the DB: a trade create and a trade edit write their
//! own `reallot` outbox row and wake the worker (CR-185). The rows have no
//! trade or version column, so the driver tells them apart by baselines
//! (`real_clock` module doc). Connects as `toolaah_app` to `toolaah_test`
//! (`replay::addrs`), with the dummy password file.

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use sqlx::Row;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgSslMode};

use crate::replay::addrs::{DB_NAME, DB_USER};

/// One `metric_latency` re-allot row: the six G7 points (µs) and `outcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReallotRow {
    pub t_commit: Option<i64>,
    pub t_pickup: Option<i64>,
    pub t_solve0: Option<i64>,
    pub t_solve1: Option<i64>,
    pub t_alloc_commit: Option<i64>,
    pub t_visible: Option<i64>,
    pub outcome: String,
}

impl ReallotRow {
    /// The six points with their column names, in G7 order.
    pub fn points(&self) -> [(&'static str, Option<i64>); 6] {
        [
            ("t_commit", self.t_commit),
            ("t_pickup", self.t_pickup),
            ("t_solve0", self.t_solve0),
            ("t_solve1", self.t_solve1),
            ("t_alloc_commit", self.t_alloc_commit),
            ("t_visible", self.t_visible),
        ]
    }
}

/// Synchronous wrapper: owns a current-thread runtime and a small pool.
pub struct ReallotDb {
    rt: tokio::runtime::Runtime,
    pool: PgPool,
}

impl fmt::Debug for ReallotDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReallotDb")
    }
}

impl ReallotDb {
    /// Connects to `addr` as [`DB_USER`] on [`DB_NAME`].
    pub fn connect(
        addr: SocketAddr,
        password_file: &Path,
        timeout: Duration,
    ) -> Result<Self, String> {
        let password = std::fs::read_to_string(password_file)
            .map_err(|e| format!("DB password file {}: {e}", password_file.display()))?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?;
        let opts = PgConnectOptions::new_without_pgpass()
            .host(&addr.ip().to_string())
            .port(addr.port())
            .username(DB_USER)
            .password(password.trim_end_matches(['\r', '\n']))
            .database(DB_NAME)
            .ssl_mode(PgSslMode::Disable);
        let pool = rt
            .block_on(
                PgPoolOptions::new()
                    .max_connections(1)
                    .acquire_timeout(timeout)
                    .connect_with(opts),
            )
            .map_err(|e| format!("postgres {addr}: {e}"))?;
        Ok(Self { rt, pool })
    }

    /// Every `metric_latency` row with `path = 'reallot'`.
    pub fn reallot_rows(&self) -> Result<Vec<ReallotRow>, String> {
        let rows = self
            .rt
            .block_on(
                sqlx::query(
                    "select t_commit, t_pickup, t_solve0, t_solve1, t_alloc_commit, t_visible, \
                     outcome from metric_latency where path = 'reallot'",
                )
                .fetch_all(&self.pool),
            )
            .map_err(|e| format!("select metric_latency: {e}"))?;
        rows.iter()
            .map(|r| {
                Ok(ReallotRow {
                    t_commit: r.try_get(0)?,
                    t_pickup: r.try_get(1)?,
                    t_solve0: r.try_get(2)?,
                    t_solve1: r.try_get(3)?,
                    t_alloc_commit: r.try_get(4)?,
                    t_visible: r.try_get(5)?,
                    outcome: r.try_get(6)?,
                })
            })
            .collect::<Result<_, sqlx::Error>>()
            .map_err(|e| format!("read metric_latency row: {e}"))
    }
}
