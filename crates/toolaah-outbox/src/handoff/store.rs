//! Store seam for `Handoff`: every read, lock and write of the handoff and expiry txns on `outbox`,
//! `msg_claim`, `party_number`, `party_send_switch` and `setting` (04-lld/06-delta-v032-txn.md §1-2;
//! -data.md §3; sql/0012, 0020, 0203). The Postgres impl belongs to the wave integrator.

use std::collections::BTreeSet;

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Tx};
use toolaah_types::{OutboxId, PartyId};

use super::gated_row::DestClass;

/// `outbox.state` with the 0203 held states (sql/0012, 0203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffState {
    /// `NEW`: waiting for a handoff.
    New,
    /// `CLAIMED`: handed, with a lease until `claim_until`.
    Claimed,
    /// `DONE`.
    Done,
    /// `DEAD`.
    Dead,
    /// `HELD_GATED`: the gate or a switch said closed; never auto-sent (option A).
    HeldGated,
    /// `HELD_EXPIRED`: held past the trading-day end; never sent.
    HeldExpired,
}

/// Where a row goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A WA JID, group or DM.
    WaJid(String),
    /// An email address.
    Email(String),
    /// A vault delivery method.
    Vault(String),
    /// No recipient.
    None,
}

/// The `outbox` row fields the handoff reads and writes (sql/0012, 0203).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffRow {
    /// `id`.
    pub id: OutboxId,
    /// `kind`.
    pub kind: String,
    /// Destination from the payload.
    pub dest: Destination,
    /// `party_id`.
    pub party_id: Option<PartyId>,
    /// The `msg_claim` key the row continues, if any (N1).
    pub claim_key: Option<String>,
    /// `state`.
    pub state: HandoffState,
    /// `dest_class`; a producer value is overwritten by the handoff (G4).
    pub dest_class: Option<DestClass>,
    /// `held_at`.
    pub held_at: Option<UtcTime>,
    /// `claim_until`.
    pub claim_until: Option<UtcTime>,
    /// `gate_version` stamped at handoff.
    pub gate_version: Option<i32>,
    /// `attempts`.
    pub attempts: u32,
    /// FR-118 DO pack: needs only the global gate.
    pub do_pack: bool,
}

impl HandoffRow {
    /// A `NEW` row with no party, claim, class, times or attempts.
    pub fn new(id: OutboxId, kind: &str, dest: Destination) -> HandoffRow {
        HandoffRow {
            id,
            kind: kind.to_string(),
            dest,
            party_id: None,
            claim_key: None,
            state: HandoffState::New,
            dest_class: None,
            held_at: None,
            claim_until: None,
            gate_version: None,
            attempts: 0,
            do_pack: false,
        }
    }
}

/// `lks_jid_allowlist` at `allowlist_version` (G5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allowlist {
    /// `allowlist_version`.
    pub version: i64,
    /// LKS group JIDs.
    pub jids: BTreeSet<String>,
}

/// `outbound_gate` (FR-133, default CLOSED).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    /// Gated sends may go.
    Open,
    /// No gated send goes.
    Closed,
}

/// One combined read of the gate and the switches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateRead {
    /// `outbound_gate`.
    pub state: GateState,
    /// `gate_version` (G7).
    pub gate_version: i32,
    /// `party_send_switch` ON/OFF per asked party; a missing row is OFF.
    pub switches: Vec<(PartyId, bool)>,
}

/// Storage the handoff runs on. Every step works in the caller's `tx`; writes publish on commit.
#[async_trait]
pub trait HandoffStore: Send + Sync {
    /// Reads row `id` with no lock (N1 step 1).
    async fn read_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<HandoffRow>, Error>;

    /// `msg_claim` row `key` FOR SHARE (N1 step 2).
    async fn share_claim(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<(), Error>;

    /// Row `id` FOR UPDATE SKIP LOCKED where still `NEW` (N1 step 3); `false` on 0 rows.
    async fn lock_new(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error>;

    /// The current `allowlist_version` (G5).
    async fn allowlist_version(&self, tx: &mut Box<dyn Tx>) -> Result<i64, Error>;

    /// The allowlist with its version.
    async fn load_allowlist(&self, tx: &mut Box<dyn Tx>) -> Result<Allowlist, Error>;

    /// Parties mapped to the WA number of `jid` (C-V14), any order.
    async fn number_parties(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<Vec<PartyId>, Error>;

    /// The `party_send_switch` rows of `parties` (ascending ids) FOR SHARE in `party_id` order, then
    /// the gate setting FOR SHARE (F8 `party` before `setting`), as one read. An `Err` (timeout
    /// included) means nothing is known.
    async fn read_gate(&self, tx: &mut Box<dyn Tx>, parties: &[PartyId])
    -> Result<GateRead, Error>;

    /// Sets `dest_class` (G4).
    async fn set_dest_class(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        class: DestClass,
    ) -> Result<(), Error>;

    /// Sets `HELD_GATED` and `held_at`; attempts unchanged (V10).
    async fn set_held(&self, tx: &mut Box<dyn Tx>, id: OutboxId, at: UtcTime) -> Result<(), Error>;

    /// Sets `CLAIMED`, `claim_until` and `gate_version`.
    async fn set_claimed(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        until: UtcTime,
        gate_version: Option<i32>,
    ) -> Result<(), Error>;

    /// `HELD_GATED` rows as `(id, held_at)`, ascending id.
    async fn held_rows(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<(OutboxId, UtcTime)>, Error>;

    /// The raw `outbox.trading_day_end` setting (`HH:MM` IST).
    async fn trading_day_end(&self, tx: &mut Box<dyn Tx>) -> Result<String, Error>;

    /// CAS `HELD_GATED -> HELD_EXPIRED` on row `id`; `false` when it was no longer held.
    async fn expire(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error>;
}
