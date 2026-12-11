//! DB assertions against the test primary (`127.0.0.1:55432`,
//! `toolaah_test`, role `toolaah_app`; 03-hld-test.md §2). Read-only:
//! every statement is a `select`.
//!
//! Counting rules (the corpus `expect` semantics, see [`super::corpus`]):
//! - writes = distinct `(object_type, object_id)` in `event` rows whose
//!   `msg_id` is one of the case's message ids, `object_type <> 'ask'`;
//! - trades = `trade` rows whose `src_msg_id` is one of those ids;
//! - asks = `ask` rows with `id` above the pre-case mark for the chat.

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use sqlx::Row;
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgSslMode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    /// The dummy password file is missing (`tools/test-all.*` writes it).
    PasswordFile { path: String, err: String },
    /// The async runtime could not start.
    Runtime(String),
    /// Connect or query failed.
    Sql(String),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasswordFile { path, err } => write!(f, "DB password file {path}: {err}"),
            Self::Runtime(e) => write!(f, "tokio runtime: {e}"),
            Self::Sql(e) => write!(f, "postgres: {e}"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sql(e.to_string())
    }
}

/// One `metric_latency` row's t0..t7.
pub type HopRow = [Option<i64>; 8];

/// Synchronous wrapper: owns a current-thread runtime and a small pool.
pub struct Db {
    rt: tokio::runtime::Runtime,
    pool: PgPool,
}

impl fmt::Debug for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Db")
    }
}

impl Db {
    /// Connects with the fixed host URL and the dummy password file.
    pub fn connect(
        addr: SocketAddr,
        user: &str,
        database: &str,
        password_file: &Path,
        timeout: Duration,
    ) -> Result<Self, DbError> {
        let password =
            std::fs::read_to_string(password_file).map_err(|e| DbError::PasswordFile {
                path: password_file.display().to_string(),
                err: e.to_string(),
            })?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| DbError::Runtime(e.to_string()))?;
        let opts = PgConnectOptions::new_without_pgpass()
            .host(&addr.ip().to_string())
            .port(addr.port())
            .username(user)
            .password(password.trim_end_matches(['\r', '\n']))
            .database(database)
            .ssl_mode(PgSslMode::Disable);
        let pool = rt.block_on(
            PgPoolOptions::new()
                .max_connections(2)
                .acquire_timeout(timeout)
                .connect_with(opts),
        )?;
        Ok(Self { rt, pool })
    }

    /// Distinct non-ask ledger objects written by `msg_ids`.
    pub fn writes_for(&self, msg_ids: &[String]) -> Result<u64, DbError> {
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar(
                "select count(*) from (select distinct object_type, object_id from event \
                 where msg_id = any($1) and object_type <> 'ask') s",
            )
            .bind(msg_ids.to_vec())
            .fetch_one(&self.pool),
        )?;
        Ok(n.max(0) as u64)
    }

    /// `trade` rows whose `src_msg_id` is one of `msg_ids`.
    pub fn trades_for(&self, msg_ids: &[String]) -> Result<u64, DbError> {
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar("select count(*) from trade where src_msg_id = any($1)")
                .bind(msg_ids.to_vec())
                .fetch_one(&self.pool),
        )?;
        Ok(n.max(0) as u64)
    }

    /// All `event` rows whose `msg_id` is one of `msg_ids` (any type).
    pub fn events_for(&self, msg_ids: &[String]) -> Result<u64, DbError> {
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar("select count(*) from event where msg_id = any($1)")
                .bind(msg_ids.to_vec())
                .fetch_one(&self.pool),
        )?;
        Ok(n.max(0) as u64)
    }

    /// Highest `ask.id` (0 if none): the pre-case mark.
    pub fn ask_mark(&self) -> Result<i64, DbError> {
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar("select coalesce(max(id), 0)::bigint from ask")
                .fetch_one(&self.pool),
        )?;
        Ok(n)
    }

    /// `ask` rows above `mark` whose `chat_jid` is `jid` or starts with
    /// `digits@`.
    pub fn asks_since(&self, mark: i64, jid: &str, digits: &str) -> Result<u64, DbError> {
        let like = format!("{digits}@%");
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar(
                "select count(*) from ask where id > $1 and (chat_jid = $2 or chat_jid like $3)",
            )
            .bind(mark)
            .bind(jid)
            .bind(like)
            .fetch_one(&self.pool),
        )?;
        Ok(n.max(0) as u64)
    }

    /// States of `msg_claim` rows whose key contains `msg_id`.
    pub fn claim_states(&self, msg_id: &str) -> Result<Vec<String>, DbError> {
        let like = format!("%{}%", escape_like(msg_id));
        let rows: Vec<String> = self.rt.block_on(
            sqlx::query_scalar("select state from msg_claim where key like $1 escape '\\'")
                .bind(like)
                .fetch_all(&self.pool),
        )?;
        Ok(rows)
    }

    /// Row count of `metric_latency`.
    pub fn latency_rows(&self) -> Result<u64, DbError> {
        let n: i64 = self.rt.block_on(
            sqlx::query_scalar("select count(*) from metric_latency").fetch_one(&self.pool),
        )?;
        Ok(n.max(0) as u64)
    }

    /// t0..t7 of every `metric_latency` row.
    pub fn latency_hops(&self) -> Result<Vec<HopRow>, DbError> {
        let rows = self.rt.block_on(
            sqlx::query("select t0, t1, t2, t3, t4, t5, t6, t7 from metric_latency")
                .fetch_all(&self.pool),
        )?;
        rows.iter()
            .map(|r| {
                let mut out: HopRow = [None; 8];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = r.try_get::<Option<i64>, _>(i)?;
                }
                Ok(out)
            })
            .collect()
    }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
