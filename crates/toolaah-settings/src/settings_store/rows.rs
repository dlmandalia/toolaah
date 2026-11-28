//! Storage seam over the `setting` table (contracts/sql/0013_setting_metric.sql).

use async_trait::async_trait;
use toolaah_ports::{Error, Tx, UtcTime};
use toolaah_types::Version;

/// One `setting` row: one row per version, a change adds a row (sql/0013 `setting`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingRow {
    /// `key` (sql/0013 `setting`).
    pub key: String,
    /// `ver` (sql/0013 `setting`).
    pub ver: Version,
    /// `value` as JSON text (sql/0013 `setting`).
    pub value: String,
    /// `set_by`: the writer's actor (sql/0013 `setting`).
    pub set_by: String,
    /// `set_at` (sql/0013 `setting`).
    pub set_at: UtcTime,
}

/// Row access `SettingsStore` needs; the Postgres implementation belongs to the wave integrator.
#[async_trait]
pub trait SettingRows: Send + Sync {
    /// The highest version of every key, read once at load.
    async fn latest_all(&self) -> Result<Vec<SettingRow>, Error>;
    /// The current version of `key` inside the write txn, `None` if it has no rows. The real
    /// implementation locks the row (04-lld/00-contracts-db-ledger lock order: setting before ledger_head).
    async fn current_version(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
    ) -> Result<Option<Version>, Error>;
    /// Inserts one new version row; never updates an existing one.
    async fn insert(&self, tx: &mut Box<dyn Tx>, row: &SettingRow) -> Result<(), Error>;
}
