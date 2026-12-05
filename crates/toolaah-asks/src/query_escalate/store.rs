//! Store seam for the escalate txn: the `ask` row, its `banner` and its `query_escalate` outbox
//! row (04-lld/09-delta-v048-data.md §1; contracts/sql/0207_dest_jid_banner.sql). The Postgres impl
//! belongs to the wave integrator.

use async_trait::async_trait;
use toolaah_ports::{Error, Tx, UtcTime};
use toolaah_types::{AskId, OutboxId};

/// `ask.state` (contracts/sql/0207_dest_jid_banner.sql `ask_state_check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskState {
    /// `OPEN`.
    Open,
    /// `ANSWERED`.
    Answered,
    /// `EXPIRED`.
    Expired,
    /// `ESCALATED`.
    Escalated,
}

impl AskState {
    /// The SQL value.
    pub fn as_str(self) -> &'static str {
        match self {
            AskState::Open => "OPEN",
            AskState::Answered => "ANSWERED",
            AskState::Expired => "EXPIRED",
            AskState::Escalated => "ESCALATED",
        }
    }
}

/// One `banner` row: the UI channel of an escalated ask (FR-151).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    /// `ask_id`, the primary key.
    pub ask_id: AskId,
    /// `at`.
    pub at: UtcTime,
    /// `actor`.
    pub actor: String,
}

/// The ask row under its lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskRow {
    /// `state`.
    pub state: AskState,
    /// `version`.
    pub version: i32,
}

/// One `outbox` row of kind `query_escalate` as this crate sees it (data §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QeOutboxRow {
    /// `id`.
    pub id: OutboxId,
    /// `ask_id`.
    pub ask_id: AskId,
    /// `dest_class`; always `dipen_admin` for this kind.
    pub dest_class: &'static str,
    /// `state`.
    pub state: &'static str,
    /// `allowlist_version`; NULL until the CLAIM.
    pub allowlist_version: Option<i32>,
    /// `claim_until`; NULL until the CLAIM.
    pub claim_until: Option<UtcTime>,
    /// `auto_attempts`.
    pub auto_attempts: u32,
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
    /// Row key: id or event action.
    pub row: String,
}

/// Storage the escalate txn runs on. Every method works in the caller's txn; every `Err` leaves the
/// stored rows unchanged. T9 (`trg_qe_banner`) runs at COMMIT: a staged `query_escalate` row with
/// no banner for its ask, or whose ask is not `ESCALATED`, fails the commit.
#[async_trait]
pub trait EscalateStore: Send + Sync {
    /// Ask `id` `FOR UPDATE`, or `None` if there is none.
    async fn lock_ask(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<AskRow>, Error>;

    /// CAS `OPEN -> ESCALATED` with `version + 1`; false when the ask was not `OPEN`.
    async fn cas_escalate(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<bool, Error>;

    /// Inserts the banner; an error when the ask already has one.
    async fn insert_banner(&self, tx: &mut Box<dyn Tx>, banner: Banner) -> Result<(), Error>;

    /// The banner of ask `id`, unlocked.
    async fn read_banner(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<Banner>, Error>;

    /// The first (lowest id) `query_escalate` row of ask `id`, unlocked.
    async fn first_outbox(
        &self,
        tx: &mut Box<dyn Tx>,
        id: AskId,
    ) -> Result<Option<OutboxId>, Error>;

    /// Inserts a `NEW` `dipen_admin` row with NULL stamps and `auto_attempts` 0 for `ask_id`.
    /// `None`, with nothing inserted, when the ask already has a live (`NEW`/`CLAIMED`) row
    /// (`uq_outbox_qe_live`).
    async fn insert_outbox(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: AskId,
    ) -> Result<Option<OutboxId>, Error>;
}
