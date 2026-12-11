//! U3.26 M21 send-gate race tests: the ADR-021 handoff choke over U2.44's `MemHandoffStore` with a
//! `FakeClock`, `MockDb`/`MockTx`, a recording `Ledger` and a recording `GatedDeliver` consumer
//! (04-lld/06-delta-v032-txn.md §2-4 matrix, C-V14, option A, G16, G17; AT-FR-135-a/b).
//! The close txn, lease takeover and UI release are stood in for by the store's seed hooks.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_135;
mod c_v14;
mod g16;
mod g17;
mod matrix;
mod no_bulk;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::handoff::{
    Destination, GateState, GatedDeliver, GatedRow, Handoff, HandoffOutcome, HandoffRow,
    MemHandoffStore,
};
use toolaah_ports::{Error, ErrorCode, Ledger, MockDb, MockTx, NewEvent, Tx};
use toolaah_types::{EventSeq, OutboxId, PartyId};

/// LKS group JID on the allowlist (ungated).
pub const GROUP: &str = "120363000000000001@g.us";
/// A party DM JID (gated).
pub const DM: &str = "919800000001@s.whatsapp.net";
/// IST anchor: Mon 2026-11-30 00:00:00 IST (2026-11-29T18:30:00Z), unix seconds.
pub const MON_0000_IST: i64 = 1_795_977_000;
/// One day in seconds.
pub const DAY: i64 = 86_400;
/// One hour in seconds.
pub const HOUR: i64 = 3_600;

pub fn at(secs: i64) -> UtcTime {
    UtcTime::from_unix_micros(secs * 1_000_000)
}

pub fn oid(id: i64) -> OutboxId {
    OutboxId::new(id)
}

pub fn pid(id: i64) -> PartyId {
    PartyId::new(id)
}

/// `Ledger` fake that records every appended event.
#[derive(Default)]
pub struct RecLedger {
    events: Mutex<Vec<NewEvent>>,
}

impl RecLedger {
    pub fn events(&self) -> Vec<NewEvent> {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn count(&self, action: &str) -> usize {
        self.events().iter().filter(|e| e.action == action).count()
    }

    /// Events with `action` on outbox row `id`.
    pub fn count_for(&self, action: &str, id: i64) -> usize {
        self.events()
            .iter()
            .filter(|e| e.action == action && e.object_id == id.to_string())
            .count()
    }
}

#[async_trait]
impl Ledger for RecLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.push(event);
        Ok(EventSeq::new(i64::try_from(events.len()).unwrap()))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used by the handoff"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used by the handoff"))
    }
}

/// Test consumer on U2.44's port: records every `GatedRow` it is given, by value.
#[derive(Default)]
pub struct RecConsumer {
    rows: Mutex<Vec<GatedRow>>,
}

impl RecConsumer {
    /// How many `GatedRow`s were delivered.
    pub fn count(&self) -> usize {
        self.rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// `(outbox_id, gate_version)` of every delivered row, in order.
    pub fn delivered(&self) -> Vec<(OutboxId, Option<i32>)> {
        self.rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|r| (r.outbox_id(), r.gate_version()))
            .collect()
    }
}

#[async_trait]
impl GatedDeliver for RecConsumer {
    async fn deliver(&self, row: GatedRow) -> Result<(), Error> {
        self.rows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(row);
        Ok(())
    }
}

/// A `MockTx` whose commit succeeds.
pub fn ok_tx() -> Box<dyn Tx> {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    Box::new(inner)
}

/// A `MockDb` whose txns are `store` txns around a committing `MockTx`.
pub fn ok_db(store: &Arc<MemHandoffStore>) -> MockDb {
    let store = Arc::clone(store);
    let mut db = MockDb::new();
    db.expect_tx().returning(move || Ok(store.begin(ok_tx())));
    db
}

/// Store seeded with the gate CLOSED (version 1), the allowlist `[GROUP]` (version 1) and
/// `trading_day_end` `00:00`.
pub fn store() -> Arc<MemHandoffStore> {
    let store = Arc::new(MemHandoffStore::new());
    store.set_gate(GateState::Closed, 1);
    store.set_allowlist(&[GROUP], 1);
    store.set_trading_day_end("00:00");
    store
}

/// Core clock at the IST anchor, Mon 00:00 IST.
pub fn clock() -> FakeClock {
    FakeClock::new(at(MON_0000_IST))
}

/// What one handoff did; a handed row has already gone to the consumer by value.
#[derive(Debug, PartialEq, Eq)]
pub enum Pull {
    Handed,
    Held,
    Skipped,
    NoHandoff,
}

pub struct Rig {
    pub clock: FakeClock,
    pub store: Arc<MemHandoffStore>,
    pub ledger: Arc<RecLedger>,
    pub handoff: Arc<Handoff>,
    pub consumer: Arc<RecConsumer>,
}

pub fn rig() -> Rig {
    let store = store();
    let db = ok_db(&store);
    rig_with(store, db, clock())
}

pub fn rig_with(store: Arc<MemHandoffStore>, db: MockDb, clock: FakeClock) -> Rig {
    let ledger = Arc::new(RecLedger::default());
    let handoff = Arc::new(Handoff::new(
        Arc::new(db),
        store.clone(),
        ledger.clone(),
        Arc::new(clock.clone()),
    ));
    Rig {
        clock,
        store,
        ledger,
        handoff,
        consumer: Arc::new(RecConsumer::default()),
    }
}

/// A NEW `wa_reply` row to `jid`, for `party` when given.
pub fn wa_row(id: i64, jid: &str, party: Option<i64>) -> HandoffRow {
    let mut row = HandoffRow::new(oid(id), "wa_reply", Destination::WaJid(jid.to_string()));
    row.party_id = party.map(pid);
    row
}

impl Rig {
    /// One handoff of row `id`; a handed row goes to `consumer`.
    pub async fn try_pull_to(&self, consumer: &dyn GatedDeliver, id: i64) -> Result<Pull, Error> {
        Ok(match self.handoff.handoff(oid(id)).await? {
            HandoffOutcome::Handed(row) => {
                consumer.deliver(row).await?;
                Pull::Handed
            }
            HandoffOutcome::Held => Pull::Held,
            HandoffOutcome::Skipped => Pull::Skipped,
            HandoffOutcome::NoHandoff(_) => Pull::NoHandoff,
        })
    }

    /// One handoff of row `id` to the rig's consumer.
    pub async fn try_pull(&self, id: i64) -> Result<Pull, Error> {
        self.try_pull_to(&*self.consumer, id).await
    }

    pub async fn pull(&self, id: i64) -> Pull {
        self.try_pull(id).await.unwrap()
    }

    pub fn row(&self, id: i64) -> HandoffRow {
        self.store.row(oid(id)).unwrap()
    }

    /// Lease takeover stand-in: the committed row `id` goes back to `NEW` with no claim.
    pub fn take_over(&self, id: i64) {
        let mut row = self.row(id);
        row.state = toolaah_outbox::handoff::HandoffState::New;
        row.claim_until = None;
        row.gate_version = None;
        self.store.seed_row(row);
    }
}
