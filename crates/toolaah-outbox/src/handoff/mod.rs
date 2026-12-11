//! U2.44 M21 handoff choke (ADR-021; 04-lld/06-delta-v032-txn.md §1-4; 04-lld/06-delta-v032-data.md
//! §1 C-V14, §3 `dest_class`/`HELD_*`/settings, "GatedRow"; 02-prd FR-118, FR-132, FR-133, FR-135).
//!
//! `Handoff::handoff` is the one fail-closed place that moves an outbox row `NEW -> CLAIMED`, and the
//! only code that makes a `GatedRow` (G1). One txn, in F8 order: read the row unlocked, `msg_claim`
//! FOR SHARE when the row continues a claim, the outbox row FOR UPDATE SKIP LOCKED with the NEW
//! recheck (N1), the allowlist by `allowlist_version` (G5), classify by destination and write
//! `dest_class` (G4, N4), then for a gated destination the `party_send_switch` rows FOR SHARE in
//! `party_id` order and the gate FOR SHARE (N2), decide, append an event only on a hold, COMMIT,
//! and only then release the `GatedRow` with a relative `lease_ms_left` (G2). `expire_held` moves
//! `HELD_GATED` rows to `HELD_EXPIRED` at `outbox.trading_day_end`; nothing else leaves a held state
//! (option A: no release, no bulk send, no reaction to the gate opening).
//!
//! G6: the handoff runs inside `GET /v1/wa/outbox` and at M17 deliver time, never as a worker that
//! hands rows ahead. Storage goes through the `HandoffStore` seam; `MemHandoffStore` is its in-memory
//! impl and the Postgres impl lives with the wave integrator. Consumers implement `GatedDeliver`.
//!
//! Open values decided here (U2.44 spec, Assumptions):
//! - Only `HELD_GATED` and `HELD_EXPIRED` write an event; `NEW -> CLAIMED` writes none (V7).
//! - One `HANDOFF_LEASE` of 30 s for every handed row, gated or not (N3); `queue::CLAIM_LEASE` stays.
//! - Code 2013 `DEST_CLASS_UNKNOWN` is the outcome `NoHandoff(DestClassUnknown)`, not an `ErrorCode`.
//! - A gated row with no `party_id` and no mapped party, or a non-WA destination with no `party_id`,
//!   is held: "all parties ON" is never vacuously true.
//! - An internal kind carrying an external destination is unknown, not internal.
//! - The DO pack (FR-118) is a flag on the row as the store reports it.
//! - When the gate is CLOSED and a switch is OFF, the hold reason is `gate_closed`.
//! - Event times (`held_at`) are unix microseconds in the event `after` JSON.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod classify;
mod day_end;
mod gated_row;
mod mem;
mod store;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use toolaah_clock::{Clock, UtcTime};
use toolaah_ports::{Db, Error, ErrorCode, FieldErr, Ledger, NewEvent, Source, Tx};
use toolaah_types::{OutboxId, PartyId, Version};

pub use gated_row::{DestClass, GatedRow};
pub use mem::{LockEntry, LockMode, MemHandoffStore};
pub use store::{
    Allowlist, Destination, GateRead, GateState, HandoffRow, HandoffState, HandoffStore,
};

/// Lease of a handed row: `claim_until = now + HANDOFF_LEASE`, at most 30 s (N3).
pub const HANDOFF_LEASE: Duration = Duration::from_secs(30);

/// Worker identity on handoff and expiry events (V15).
const ACTOR: &str = "system";

/// Why a row was not handed and not held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoHandoffReason {
    /// 2013 `DEST_CLASS_UNKNOWN`: the destination fits no class (N4); the row stays `NEW`.
    DestClassUnknown,
}

/// Result of one handoff.
#[derive(Debug, PartialEq, Eq)]
pub enum HandoffOutcome {
    /// `CLAIMED` and committed; the consumer takes the row by value.
    Handed(GatedRow),
    /// `HELD_GATED` and committed, with one `outbox.held` event.
    Held,
    /// The row was not `NEW` or another txn holds it; nothing written.
    Skipped,
    /// No handoff; nothing written.
    NoHandoff(NoHandoffReason),
}

/// A consumer of handed rows (G14): M17 deliver, the pull route. Takes the `GatedRow` by value.
#[async_trait]
pub trait GatedDeliver: Send + Sync {
    /// Sends handed row `row` within its `lease_ms_left`.
    async fn deliver(&self, row: GatedRow) -> Result<(), Error>;
}

/// The M21 handoff choke over a `HandoffStore`.
pub struct Handoff {
    db: Arc<dyn Db>,
    store: Arc<dyn HandoffStore>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    allowlist: Mutex<Option<Arc<Allowlist>>>,
}

impl Handoff {
    /// A handoff whose txns come from `db`, rows from `store`, events go to `ledger` and times
    /// from `clock`.
    pub fn new(
        db: Arc<dyn Db>,
        store: Arc<dyn HandoffStore>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> Handoff {
        Handoff {
            db,
            store,
            ledger,
            clock,
            allowlist: Mutex::new(None),
        }
    }

    /// Hands, holds or skips row `id` in one txn (txn §2 steps 1-9). Any `Err` hands nothing and
    /// publishes nothing: a failed gate read leaves the row `NEW` (V13).
    pub async fn handoff(&self, id: OutboxId) -> Result<HandoffOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let Some(row) = self.store.read_row(&mut tx, id).await? else {
            return Ok(HandoffOutcome::Skipped);
        };
        if let Some(key) = &row.claim_key {
            self.store.share_claim(&mut tx, key).await?;
        }
        if !self.store.lock_new(&mut tx, id).await? {
            return Ok(HandoffOutcome::Skipped);
        }
        let allowlist = self.allowlist(&mut tx).await?;
        let Some(class) = classify::classify(&row.kind, &row.dest, &allowlist) else {
            return Ok(HandoffOutcome::NoHandoff(NoHandoffReason::DestClassUnknown));
        };
        self.store.set_dest_class(&mut tx, id, class).await?;

        let gate_version = if class.is_gated() {
            let parties = self.switch_parties(&mut tx, &row).await?;
            let gate = self.store.read_gate(&mut tx, &parties).await?;
            if let Some(reason) = hold_reason(&row, &parties, &gate) {
                self.hold(tx, &row, class, reason).await?;
                return Ok(HandoffOutcome::Held);
            }
            Some(gate.gate_version)
        } else {
            None
        };

        let until = self
            .clock
            .now_utc()
            .checked_add(HANDOFF_LEASE)
            .ok_or_else(|| internal("claim_until overflow"))?;
        self.store
            .set_claimed(&mut tx, id, until, gate_version)
            .await?;
        tx.commit().await?;
        let left_micros = until
            .unix_micros()
            .saturating_sub(self.clock.now_utc().unix_micros());
        let lease_ms_left = u64::try_from(left_micros / 1_000).unwrap_or(0);
        Ok(HandoffOutcome::Handed(GatedRow::new(
            id,
            gate_version,
            class,
            lease_ms_left,
        )))
    }

    /// Expires every `HELD_GATED` row whose first `outbox.trading_day_end` strictly after `held_at`
    /// is at or before now, with one `outbox.expired` event each, in one txn; returns the count.
    /// No send, no `GatedRow`, attempts unchanged. A malformed setting is `VALIDATION`.
    pub async fn expire_held(&self) -> Result<usize, Error> {
        let mut tx = self.db.tx().await?;
        let day_end = self.store.trading_day_end(&mut tx).await?;
        let minutes = day_end::parse_hhmm(&day_end).ok_or_else(|| {
            let rule = "outbox.trading_day_end must be HH:MM IST, 00:00 to 23:59";
            let mut err = Error::new(ErrorCode::Validation, rule);
            err.fields
                .push(FieldErr::new("outbox.trading_day_end", rule));
            err
        })?;
        let now = self.clock.now_utc();
        let mut expired = Vec::new();
        for (id, held_at) in self.store.held_rows(&mut tx).await? {
            let end = day_end::day_end_after(held_at, minutes)
                .ok_or_else(|| internal("trading day end overflow"))?;
            if now >= end && self.store.expire(&mut tx, id).await? {
                expired.push((id, held_at));
            }
        }
        // Events after every row write, so `ledger_head` is locked last (F8).
        for (id, held_at) in &expired {
            let after = json!({
                "state": "HELD_EXPIRED",
                "held_at": held_at.unix_micros(),
                "trading_day_end": day_end,
            });
            let event = event(now, "outbox.expired", *id, "HELD_GATED", &after);
            self.ledger.append(&mut tx, event).await?;
        }
        tx.commit().await?;
        Ok(expired.len())
    }

    /// The allowlist at the current `allowlist_version`, reloaded only when the version moved (G5).
    async fn allowlist(&self, tx: &mut Box<dyn Tx>) -> Result<Arc<Allowlist>, Error> {
        let version = self.store.allowlist_version(tx).await?;
        if let Some(cached) = self.cache().as_ref().filter(|a| a.version == version) {
            return Ok(Arc::clone(cached));
        }
        let fresh = Arc::new(self.store.load_allowlist(tx).await?);
        *self.cache() = Some(Arc::clone(&fresh));
        Ok(fresh)
    }

    fn cache(&self) -> MutexGuard<'_, Option<Arc<Allowlist>>> {
        self.allowlist
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Parties whose switches must all be ON, ascending: the row's party, else every party mapped
    /// to its WA number (C-V14); none for the DO pack (FR-133 only) or a non-WA row with no party.
    async fn switch_parties(
        &self,
        tx: &mut Box<dyn Tx>,
        row: &HandoffRow,
    ) -> Result<Vec<PartyId>, Error> {
        if row.do_pack {
            return Ok(Vec::new());
        }
        let mut ids = match (row.party_id, &row.dest) {
            (Some(party), _) => vec![party],
            (None, Destination::WaJid(jid)) => self.store.number_parties(tx, jid).await?,
            (None, _) => Vec::new(),
        };
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// Stages `HELD_GATED`, appends `outbox.held` last and commits.
    async fn hold(
        &self,
        mut tx: Box<dyn Tx>,
        row: &HandoffRow,
        class: DestClass,
        reason: &'static str,
    ) -> Result<(), Error> {
        let now = self.clock.now_utc();
        self.store.set_held(&mut tx, row.id, now).await?;
        let after = json!({
            "state": "HELD_GATED",
            "party_id": row.party_id.map(PartyId::get),
            "dest_class": class.as_str(),
            "held_at": now.unix_micros(),
            "reason": reason,
        });
        let event = event(now, "outbox.held", row.id, "NEW", &after);
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await
    }
}

/// `gate_closed` when the gate is not OPEN; else `switch_off` unless this is the DO pack or every
/// one of `parties` (at least one) is ON; else `None`.
fn hold_reason(row: &HandoffRow, parties: &[PartyId], gate: &GateRead) -> Option<&'static str> {
    if gate.state != GateState::Open {
        return Some("gate_closed");
    }
    let all_on = !parties.is_empty() && parties.iter().all(|p| gate.switches.contains(&(*p, true)));
    (!row.do_pack && !all_on).then_some("switch_off")
}

/// An FR-2 event on outbox row `id` (contracts/events/outbound.yaml).
fn event(
    at: UtcTime,
    action: &str,
    id: OutboxId,
    before: &str,
    after: &serde_json::Value,
) -> NewEvent {
    let mut event = NewEvent::new(
        at,
        ACTOR,
        Source::System,
        action,
        "outbox",
        id.get().to_string(),
        Version::INITIAL,
    );
    event.before = Some(json!({ "state": before }).to_string());
    event.after = Some(after.to_string());
    event
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}
