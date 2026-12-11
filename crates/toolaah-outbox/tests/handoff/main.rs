//! U2.44 M21 `handoff` tests: the ADR-021 choke over `MemHandoffStore` with a `FakeClock`, `MockDb`/
//! `MockTx` and a recording `Ledger` (AT-FR-133-d; 04-lld/06-delta-v032-txn.md §1-4), plus the F8
//! N1/N2 lock-order lint, the `GatedRow` source lint and the trybuild no-mint cases.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_133_d;
mod decide;
mod errors;
mod expiry;
mod gated_row;
mod lint;
mod lock_order;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::handoff::{
    Destination, GateState, Handoff, HandoffOutcome, HandoffRow, MemHandoffStore,
};
use toolaah_ports::{Error, ErrorCode, Ledger, MockDb, MockTx, NewEvent, Tx};
use toolaah_types::{EventSeq, OutboxId, PartyId};

/// LKS group JID on the allowlist (ungated).
pub const GROUP: &str = "120363000000000001@g.us";
/// A party DM JID (gated).
pub const DM: &str = "919800000001@s.whatsapp.net";
/// Mon 2026-11-30 00:00:00 IST (2026-11-29T18:30:00Z), unix seconds.
pub const MON_0000_IST: i64 = 1_795_977_000;
/// One day in seconds.
pub const DAY: i64 = 86_400;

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

    /// The `after` JSON of the last event with `action`.
    pub fn last_after(&self, action: &str) -> serde_json::Value {
        let ev = self
            .events()
            .into_iter()
            .rev()
            .find(|e| e.action == action)
            .unwrap_or_else(|| panic!("no {action} event"));
        serde_json::from_str(ev.after.as_deref().unwrap()).unwrap()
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

pub struct Rig {
    pub clock: FakeClock,
    pub store: Arc<MemHandoffStore>,
    pub ledger: Arc<RecLedger>,
    pub handoff: Handoff,
}

/// Store seeded with the gate CLOSED (version 1), the allowlist `[GROUP]` (version 1) and
/// `trading_day_end` `00:00`; clock at Mon 00:00 IST.
pub fn store() -> Arc<MemHandoffStore> {
    let store = Arc::new(MemHandoffStore::new());
    store.set_gate(GateState::Closed, 1);
    store.set_allowlist(&[GROUP], 1);
    store.set_trading_day_end("00:00");
    store
}

pub fn clock() -> FakeClock {
    FakeClock::new(at(MON_0000_IST))
}

pub fn rig() -> Rig {
    let store = store();
    let db = ok_db(&store);
    rig_with(store, db, clock())
}

pub fn rig_with(store: Arc<MemHandoffStore>, db: MockDb, clock: FakeClock) -> Rig {
    let ledger = Arc::new(RecLedger::default());
    let handoff = Handoff::new(
        Arc::new(db),
        store.clone(),
        ledger.clone(),
        Arc::new(clock.clone()),
    );
    Rig {
        clock,
        store,
        ledger,
        handoff,
    }
}

/// A NEW `wa_reply` row to `jid`, for `party` when given.
pub fn wa_row(id: i64, jid: &str, party: Option<i64>) -> HandoffRow {
    let mut row = HandoffRow::new(oid(id), "wa_reply", Destination::WaJid(jid.to_string()));
    row.party_id = party.map(pid);
    row
}

impl Rig {
    pub async fn run(&self, id: i64) -> HandoffOutcome {
        self.handoff.handoff(oid(id)).await.unwrap()
    }

    pub fn row(&self, id: i64) -> HandoffRow {
        self.store.row(oid(id)).unwrap()
    }

    pub fn advance(&self, secs: u64) {
        self.clock.advance(Duration::from_secs(secs));
    }
}

pub fn is_handed(out: &HandoffOutcome) -> bool {
    matches!(out, HandoffOutcome::Handed(_))
}
