//! Store seam for the `dest_jid` write: the live `booking_post` and `query_escalate` outbox rows it
//! shares, the FR-60 Bullion JID and the `dest_jid` row (04-lld/09-delta-v048-txn.md §7;
//! 09-delta-v048-data.md §1; contracts/sql/0207_dest_jid_banner.sql). The Postgres impl belongs to
//! the wave integrator.

use async_trait::async_trait;
use toolaah_ports::{Error, Tx};

/// `dest_jid.class` (data §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClass {
    /// `lks_group`.
    LksGroup,
    /// `dipen_admin`.
    DipenAdmin,
}

impl DestClass {
    /// The SQL value.
    pub fn as_str(self) -> &'static str {
        match self {
            DestClass::LksGroup => "lks_group",
            DestClass::DipenAdmin => "dipen_admin",
        }
    }
}

/// One `dest_jid` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestJidRow {
    /// `jid`, the primary key.
    pub jid: String,
    /// `class`.
    pub class: DestClass,
    /// `allowlist_version`: 1 on insert, +1 on every write.
    pub allowlist_version: i32,
}

/// Lock or write kind in a store's lock log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// Plain read, no lock.
    Read,
    /// `FOR SHARE`.
    ForShare,
    /// `FOR UPDATE`.
    ForUpdate,
    /// `FOR UPDATE SKIP LOCKED`.
    ForUpdateSkipLocked,
    /// `INSERT`.
    Insert,
    /// `UPDATE`.
    Update,
    /// `DELETE`.
    Delete,
    /// `Ledger::append` (the `ledger_head` lock).
    LedgerHead,
}

/// One step in a store's lock log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    /// Table name.
    pub table: &'static str,
    /// Lock or write.
    pub mode: LockMode,
    /// Row key: id, JID, setting key or event action.
    pub row: String,
}

/// Storage the `dest_jid` write runs on. Every method works in the caller's txn; every `Err`
/// leaves the stored rows unchanged.
#[async_trait]
pub trait DestJidStore: Send + Sync {
    /// Ids of the live `booking_post` rows, `FOR SHARE ORDER BY id`.
    async fn share_live_booking_posts(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<i64>, Error>;

    /// Ids of the live (`NEW`/`CLAIMED`) `query_escalate` outbox rows, `FOR SHARE ORDER BY id`.
    async fn share_live_qe_outbox(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<i64>, Error>;

    /// The FR-60 Bullion JID (the `fr60_bullion_jid` setting), unlocked.
    async fn bullion_jid(&self, tx: &mut Box<dyn Tx>) -> Result<Option<String>, Error>;

    /// The `dest_jid` row `FOR UPDATE`, or `None` if there is none.
    async fn lock_dest_jid(
        &self,
        tx: &mut Box<dyn Tx>,
        jid: &str,
    ) -> Result<Option<DestJidRow>, Error>;

    /// Inserts `row`; the store rejects a version other than 1 (T6).
    async fn insert_dest_jid(&self, tx: &mut Box<dyn Tx>, row: DestJidRow) -> Result<(), Error>;

    /// Rewrites the row of `row.jid`; the store rejects a version other than OLD + 1 (T6).
    async fn update_dest_jid(&self, tx: &mut Box<dyn Tx>, row: DestJidRow) -> Result<(), Error>;

    /// Removes the row of `jid`.
    async fn remove_dest_jid(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<(), Error>;
}
