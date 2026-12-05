//! Store seam for the `query_escalate` kind rule: the `outbox` rows of this kind, the `ask` lock of
//! the retry, `gowa_presend_class` and the trigger catalog (04-lld/09-delta-v048-data.md §1-§2;
//! contracts/sql/0207_dest_jid_banner.sql). The Postgres impl belongs to the wave integrator.

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Tx};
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
    /// `ESCALATED`: the escalate txn committed.
    Escalated,
}

/// `outbox.state` of a `query_escalate` row. There is no `DEAD` (`outbox_qe_no_dead_check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QeState {
    /// `NEW`: waiting for the handoff.
    New,
    /// `CLAIMED`: handed to the bridge until `claim_until`.
    Claimed,
    /// `DONE`: the bridge acked the send.
    Done,
    /// `UNKNOWN`: the send may or may not have happened; terminal except for a late ack.
    Unknown,
    /// `FAILED_PRESEND`: a definitive pre-send failure; the retry worker may add the next row.
    FailedPresend,
    /// `HELD`: the third pre-send failure; terminal.
    Held,
}

impl QeState {
    /// `NEW` or `CLAIMED`: the rows `uq_outbox_qe_live` allows one of per ask.
    pub fn is_live(self) -> bool {
        matches!(self, QeState::New | QeState::Claimed)
    }
}

/// `outbox.dest_class` / `dest_jid.class` values this unit uses (FR-150).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClass {
    /// `lks_group`.
    LksGroup,
    /// `dipen_admin`: only the `query_escalate` kind may target it.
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

/// One `outbox` row of kind `query_escalate` (data §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QeRow {
    /// `id`.
    pub id: OutboxId,
    /// `ask_id`.
    pub ask_id: AskId,
    /// `state`.
    pub state: QeState,
    /// `dest_class` as enqueued; the handoff does not trust it.
    pub dest_class: DestClass,
    /// `dest_jid`, stamped by the CLAIM update.
    pub dest_jid: Option<String>,
    /// `allowlist_version`, stamped by the CLAIM update.
    pub allowlist_version: Option<i32>,
    /// `claim_until`, stamped by the CLAIM update.
    pub claim_until: Option<UtcTime>,
    /// `auto_attempts`: 0 for the escalate row, +1 per retry row.
    pub auto_attempts: u32,
}

/// The stamps the one `NEW -> CLAIMED` update writes (R2-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimStamp {
    /// The classified `dipen_admin` JID; `None` on an empty or mismatched destination.
    pub dest_jid: Option<String>,
    /// That `dest_jid` row's `allowlist_version`.
    pub allowlist_version: i32,
    /// `clock_timestamp() + 10 s`.
    pub claim_until: UtcTime,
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
    /// Row key: id, JID or a label.
    pub row: String,
}

/// Storage the kind rule runs on. Every method works in the caller's txn; every `Err` leaves the
/// stored rows unchanged. Only rows of kind `query_escalate` are seen.
#[async_trait]
pub trait QeStore: Send + Sync {
    /// The `gowa_presend_class` classes (migration-owned list), unlocked.
    async fn presend_classes(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<String>, Error>;

    /// Row `id` `FOR UPDATE`, or `None` if there is none. `BUSY` when another txn holds it.
    async fn lock_row(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<Option<QeRow>, Error>;

    /// Row `id` `FOR UPDATE SKIP LOCKED`; `None` if there is none or another txn holds it.
    async fn lock_row_skip_locked(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<QeRow>, Error>;

    /// Sets row `id` to `state`, and writes `stamp` when given. The store rejects an edge T7 does
    /// not allow, and a `CLAIMED` row without both stamps (`outbox_qe_claimed_check`).
    async fn update_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        state: QeState,
        stamp: Option<ClaimStamp>,
    ) -> Result<(), Error>;

    /// Ids of `CLAIMED` rows with `claim_until < now`, unlocked, by id.
    async fn expired_claims(
        &self,
        tx: &mut Box<dyn Tx>,
        now: UtcTime,
    ) -> Result<Vec<OutboxId>, Error>;

    /// Ask `id` `FOR UPDATE`, or `None` if there is none.
    async fn lock_ask(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<AskState>, Error>;

    /// The ask's rows `FOR UPDATE ORDER BY id`.
    async fn lock_ask_rows(&self, tx: &mut Box<dyn Tx>, ask_id: AskId)
    -> Result<Vec<QeRow>, Error>;

    /// Inserts a `NEW` `dipen_admin` row with NULL stamps and `auto_attempts`. The store rejects a
    /// second live row for `ask_id` (`uq_outbox_qe_live`).
    async fn insert_row(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: AskId,
        auto_attempts: u32,
    ) -> Result<OutboxId, Error>;
}

/// `pg_trigger` as the trigger check reads it.
#[async_trait]
pub trait TriggerCatalog: Send + Sync {
    /// `(tgname, tgenabled)` of each trigger in `names` that exists.
    async fn triggers(&self, names: &[&str]) -> Result<Vec<(String, char)>, Error>;
}
