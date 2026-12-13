#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The prod `DepPorts` start-up builds from the connected `PgDb` (04-lld/02-w2-core-bin §1 steps 6
//! and 7; CR-125, D-605).
//!
//! - Settings (M04): `SettingsStore::load` over [`PgSettingRows`], the `SettingRows` seam bound to
//!   the `setting` table (contracts/sql/0013_setting_metric.sql) with no rules of its own. The
//!   snapshot is loaded once (step 6); a failed load exits 5 (`settings snapshot: ...`).
//! - Outbox (M21): `Queue` over the unscoped `PgOutboxStore` on `PgDb::outbox()`, as
//!   `workers/holding.rs` builds it minus the kind filter (`Deps.outbox` only enqueues). Without
//!   the `postgres` feature there is no store, so [`prod_deps`] exits 4 naming it.
//! - Ledger (M02): [`prod_ledger`] is `toolaah_ledger::pg::PgLedger` over `PgDb::reads()`, the
//!   single `impl Ledger`. `append` and `reverse` run in the caller's `Tx` (`ledger_head` locked
//!   last, after `setting`); `verify_chain` and the JSON canonical-form query (`before`, `after`
//!   and `unit_snapshot` are hashed in Postgres's `jsonb::text` form, so the stored text is the
//!   hashed text) run on the reads pool. Without the `postgres` feature there is no `PgLedger`,
//!   so [`prod_ledger`] exits 4 naming it. [`prod_deps_with`] takes the ledger as an argument so
//!   tests can inject a double.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use sqlx::PgPool;
use toolaah_clock::Clock;
use toolaah_db::db::PgDb;
#[cfg(feature = "postgres")]
use toolaah_ledger::pg::PgLedger;
use toolaah_ports::{Db, Error, ErrorCode, Ledger, Outbox, Param, Tx, UtcTime};
use toolaah_settings::settings_store::{SettingRow, SettingRows, SettingsStore};
use toolaah_types::Version;

use crate::state::{BoxFut, DepPorts, StartError};

/// The highest `ver` row of every key, `value` as JSON text and `set_at` in microseconds.
const LATEST_ALL: &str = "SELECT DISTINCT ON (key) key, ver, value::text, set_by, \
     (extract(epoch FROM set_at) * 1000000)::bigint FROM setting ORDER BY key, ver DESC";
/// The key's current version, its row locked (lock order: setting before `ledger_head`).
const CURRENT_VERSION: &str =
    "SELECT ver::bigint FROM setting WHERE key = $1 ORDER BY ver DESC LIMIT 1 FOR UPDATE";
/// One new version row; `$5` is `set_at` in microseconds since the Unix epoch.
const INSERT: &str = "INSERT INTO setting (key, ver, value, set_by, set_at) \
     VALUES ($1, $2::int, $3::jsonb, $4, timestamptz 'epoch' + $5 * interval '1 microsecond')";

/// The M04 `SettingRows` seam over the `setting` table: reads on the `PgDb` reads pool, writes in
/// the caller's `Tx`.
pub struct PgSettingRows {
    reads: PgPool,
}

impl PgSettingRows {
    /// Rows on `pg`'s reads pool.
    pub fn new(pg: &PgDb) -> PgSettingRows {
        PgSettingRows {
            reads: pg.reads().clone(),
        }
    }
}

fn db_err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorCode::Internal, e.to_string())
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
impl SettingRows for PgSettingRows {
    fn latest_all<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, Vec<SettingRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let rows: Vec<(String, i32, String, String, i64)> = sqlx::query_as(LATEST_ALL)
                .fetch_all(&self.reads)
                .await
                .map_err(db_err)?;
            Ok(rows
                .into_iter()
                .map(|(key, ver, value, set_by, set_at)| SettingRow {
                    key,
                    ver: Version::new(ver),
                    value,
                    set_by,
                    set_at: UtcTime::from_unix_micros(set_at),
                })
                .collect())
        })
    }

    fn current_version<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        key: &'life2 str,
    ) -> BoxFut<'async_trait, Option<Version>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let ver = tx
                .fetch_i64(CURRENT_VERSION, &[Param::Text(key.to_owned().into())])
                .await?;
            ver.map(|v| i32::try_from(v).map(Version::new).map_err(db_err))
                .transpose()
        })
    }

    fn insert<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        row: &'life2 SettingRow,
    ) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            tx.execute(
                INSERT,
                &[
                    Param::Text(row.key.clone().into()),
                    Param::I64(i64::from(row.ver.get())),
                    Param::Text(row.value.clone().into()),
                    Param::Text(row.set_by.clone().into()),
                    Param::I64(row.set_at.unix_micros()),
                ],
            )
            .await?;
            Ok(())
        })
    }
}

/// The M21 outbox: `Queue` over the unscoped `PgOutboxStore` on `pg`'s outbox pool.
#[cfg(feature = "postgres")]
pub fn prod_outbox(pg: &PgDb, clock: Arc<dyn Clock>) -> Result<Arc<dyn Outbox>, StartError> {
    use toolaah_outbox::pg::PgOutboxStore;
    use toolaah_outbox::queue::Queue;

    Ok(Arc::new(Queue::new(
        Arc::new(PgOutboxStore::new(pg.outbox().clone())),
        clock,
        Arc::new(crate::workers::outbox::SeqJitter::new(0)),
    )))
}

/// Without the `postgres` feature there is no `PgOutboxStore`: exit 4.
#[cfg(not(feature = "postgres"))]
pub fn prod_outbox(_: &PgDb, _: Arc<dyn Clock>) -> Result<Arc<dyn Outbox>, StartError> {
    Err(StartError::new(
        4,
        "outbox (M21): PgOutboxStore needs the `postgres` feature, which this build lacks",
    ))
}

/// The M02 ledger for prod: `PgLedger` over `pg`'s reads pool; writes run in the caller's `Tx`.
#[cfg(feature = "postgres")]
pub fn prod_ledger(pg: &PgDb) -> Result<Arc<dyn Ledger>, StartError> {
    Ok(Arc::new(PgLedger::new(pg.reads().clone())))
}

/// Without the `postgres` feature there is no `PgLedger`: exit 4.
#[cfg(not(feature = "postgres"))]
pub fn prod_ledger(_: &PgDb) -> Result<Arc<dyn Ledger>, StartError> {
    Err(StartError::new(
        4,
        "ledger (M02): PgLedger needs the `postgres` feature, which this build lacks",
    ))
}

/// Settings (M04, snapshot loaded once; a failed load exits 5) and outbox (M21) on `pg`, over
/// `ledger`.
pub async fn prod_deps_with(
    pg: &Arc<PgDb>,
    clock: Arc<dyn Clock>,
    ledger: Arc<dyn Ledger>,
) -> Result<DepPorts, StartError> {
    let settings = SettingsStore::load(
        pg.clone() as Arc<dyn Db>,
        Arc::new(PgSettingRows::new(pg)),
        ledger.clone(),
        clock.clone(),
    )
    .await
    .map_err(|e| StartError::new(5, format!("settings snapshot: {e}")))?;
    let outbox = prod_outbox(pg, clock)?;
    Ok(DepPorts {
        settings: Arc::new(settings),
        outbox,
        ledger,
    })
}

/// The prod `DepPorts`: [`prod_ledger`] (`PgLedger`), then [`prod_deps_with`]. Without the
/// `postgres` feature the missing outbox store exits 4 first.
pub async fn prod_deps(pg: &Arc<PgDb>, clock: Arc<dyn Clock>) -> Result<DepPorts, StartError> {
    #[cfg(not(feature = "postgres"))]
    prod_outbox(pg, clock.clone())?;
    let ledger = prod_ledger(pg)?;
    prod_deps_with(pg, clock, ledger).await
}
