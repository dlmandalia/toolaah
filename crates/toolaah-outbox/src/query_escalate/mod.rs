//! U2.51 M21 `query_escalate` kind rule (04-lld/09-delta-v048-txn.md §5 and the F8 header;
//! 09-delta-v048-data.md §1-§2 T6-T9; 09-delta-v048-api.md §1 ack, `/fail`, `/unknown` and FR-150;
//! 09-delta-v048-budgets.md §1 M21; 04-lld/00-error-codes-2.md 2014, 2018, 2024; FR-150, FR-151).
//!
//! `QueryEscalate` moves the outbox rows of kind `query_escalate` after the handoff (`handoff`)
//! claimed them: `/fail` only for a `gowa_presend_class` class with `definitive`, `/unknown`, ack
//! (also a late ack on UNKNOWN, which sends nothing), the expiry sweep (CLAIMED past `claim_until`
//! to UNKNOWN, never NEW, never DEAD) and the retry worker (ask FOR UPDATE, then the ask's rows FOR
//! UPDATE by id; a new NEW row only after a FAILED_PRESEND, never while a row is live, at most 3
//! attempts). Only T7's edges are written; there is no clerk or manual resend. `dest_class_for` is
//! the FR-150 class rule for an enqueue and `check_triggers_enabled` the `tgenabled='O'` check.
//! No txn here does network I/O. Storage goes through the `QeStore` seam; `MemQeStore` is its
//! in-memory impl and the Postgres impl lives with the wave integrator.
//!
//! Open values decided here (U2.51 spec, Assumptions):
//! - The third definitive pre-send failure of an ask (the failing row has `auto_attempts == 2`)
//!   goes to HELD, so an ask gets at most 3 send attempts.
//! - Kind-rule transitions append no event; FR-2 events are the escalate txn's and the `dest_jid`
//!   write's.
//! - `ErrorCode` has no 2014, 2018 or 2024, so they are outcomes: `KindOutcome::Stale` (2014
//!   `BOOKING_POST_STATE`), `KindOutcome::NotPresend` (2018 `FAIL_NOT_PRESEND`) and
//!   `DestClassRejected` (2024 `INVOICE_QUERY_GUARD_TRIPPED`). A store guard trip (T7, the CLAIMED
//!   CHECK, `uq_outbox_qe_live`) is an `INTERNAL` error whose detail is `GUARD_TRIPPED`.
//! - A `/fail` after the lease ran out is handled like any other `/fail`.
//! - The expiry sweep runs in one txn and rechecks each row under FOR UPDATE SKIP LOCKED.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

// U2.44's src/handoff/mod.rs does not declare `query_escalate`, so the handoff is included here
// (spec Requirement 4; evidence/U2.51/defects.md). Its code uses `crate::query_escalate` paths only.
#[path = "../handoff/query_escalate/mod.rs"]
pub mod handoff;
mod mem;
mod store;

use std::sync::Arc;

use toolaah_clock::Clock;
use toolaah_ports::{Db, Error, ErrorCode, FieldErr};
use toolaah_types::{AskId, OutboxId};

pub use mem::MemQeStore;
pub use store::{
    AskState, ClaimStamp, DestClass, LockEntry, LockMode, QeRow, QeState, QeStore, TriggerCatalog,
};

/// Detail of a store guard trip, the annex name of 2024.
pub const GUARD_TRIPPED: &str = "INVOICE_QUERY_GUARD_TRIPPED";

/// The guard triggers this kind relies on (data §2 T6-T9).
pub const TRIGGERS: [&str; 4] = [
    "trg_dest_jid_pin",
    "trg_outbox_qe",
    "trg_outbox_qe_del",
    "trg_qe_banner",
];

/// Attempts after which a definitive pre-send failure holds the row: `auto_attempts` 0, 1, 2.
pub const MAX_ATTEMPTS: u32 = 3;

/// A store guard trip (2024 `INVOICE_QUERY_GUARD_TRIPPED`) for `rule`.
pub(crate) fn guard(rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Internal, GUARD_TRIPPED);
    err.fields.push(FieldErr::new("guard", rule));
    err
}

/// Whether `err` is a store guard trip (2024 `INVOICE_QUERY_GUARD_TRIPPED`).
pub fn is_guard_tripped(err: &Error) -> bool {
    err.code == ErrorCode::Internal && err.detail == GUARD_TRIPPED
}

/// Result of `/fail`, `/unknown` or ack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KindOutcome {
    /// The row is now in `state`: the first call, or its NFR-17 replay with no write.
    Moved {
        /// The row.
        id: OutboxId,
        /// Its state after the call.
        state: QeState,
    },
    /// 2014 `BOOKING_POST_STATE`: the call does not apply to a row in `state`; nothing written.
    Stale {
        /// The row.
        id: OutboxId,
        /// Its unchanged state.
        state: QeState,
    },
    /// 2018 `FAIL_NOT_PRESEND`: the class is not in `gowa_presend_class` or not definitive;
    /// nothing written.
    NotPresend,
}

/// Result of one retry-worker run for an ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryOutcome {
    /// One new `NEW` row was inserted.
    Enqueued(OutboxId),
    /// Nothing to retry: a row is live, the latest row is not FAILED_PRESEND, or the ask is not
    /// ESCALATED. Nothing written.
    Skipped,
}

/// What an enqueue is for, to the FR-150 class rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnqueueFor<'a> {
    /// The escalate message to Dipen.
    QueryEscalate,
    /// A query posted to the LKS group.
    GroupQuery,
    /// Any other enqueue, by `outbox.kind`.
    Kind(&'a str),
}

/// 2024 `INVOICE_QUERY_GUARD_TRIPPED`: an enqueue asked for a class FR-150 forbids; nothing written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClassRejected {
    /// `dipen_admin` on a kind other than `query_escalate`.
    AdminOnlyForQueryEscalate,
    /// A class other than `dipen_admin` on `query_escalate`.
    QueryEscalateNeedsAdmin,
}

/// FR-150: the class an enqueue gets. `query_escalate` always gets `dipen_admin` and a group
/// query always `lks_group`; `dipen_admin` on any other kind, or `lks_group` on `query_escalate`,
/// is rejected. `Ok(None)` leaves another kind's class to its own rule.
pub fn dest_class_for(
    kind: EnqueueFor<'_>,
    requested: Option<DestClass>,
) -> Result<Option<DestClass>, DestClassRejected> {
    let kind = match kind {
        EnqueueFor::Kind("query_escalate") => EnqueueFor::QueryEscalate,
        other => other,
    };
    match (kind, requested) {
        (EnqueueFor::QueryEscalate, None | Some(DestClass::DipenAdmin)) => {
            Ok(Some(DestClass::DipenAdmin))
        }
        (EnqueueFor::QueryEscalate, Some(DestClass::LksGroup)) => {
            Err(DestClassRejected::QueryEscalateNeedsAdmin)
        }
        (_, Some(DestClass::DipenAdmin)) => Err(DestClassRejected::AdminOnlyForQueryEscalate),
        (EnqueueFor::GroupQuery, _) => Ok(Some(DestClass::LksGroup)),
        (EnqueueFor::Kind(_), requested) => Ok(requested),
    }
}

/// `Ok` only when every trigger in `TRIGGERS` exists with `tgenabled = 'O'`; otherwise
/// `INTERNAL` with one field per missing or disabled trigger. A startup / CI check.
pub async fn check_triggers_enabled(catalog: &dyn TriggerCatalog) -> Result<(), Error> {
    let found = catalog.triggers(&TRIGGERS).await?;
    let mut err = Error::new(
        ErrorCode::Internal,
        "query_escalate guard triggers not enabled",
    );
    for name in TRIGGERS {
        match found.iter().find(|(n, _)| n == name) {
            None => err.fields.push(FieldErr::new(name, "trigger missing")),
            Some((_, 'O')) => {}
            Some(_) => err
                .fields
                .push(FieldErr::new(name, "tgenabled must be 'O'")),
        }
    }
    if err.fields.is_empty() {
        Ok(())
    } else {
        Err(err)
    }
}

/// The `query_escalate` kind rule over a `QeStore`.
pub struct QueryEscalate {
    db: Arc<dyn Db>,
    store: Arc<dyn QeStore>,
    clock: Arc<dyn Clock>,
}

impl QueryEscalate {
    /// A kind rule whose txns come from `db`, rows from `store` and times from `clock`.
    pub fn new(db: Arc<dyn Db>, store: Arc<dyn QeStore>, clock: Arc<dyn Clock>) -> QueryEscalate {
        QueryEscalate { db, store, clock }
    }

    /// `/fail(id, class, definitive)`: CLAIMED -> FAILED_PRESEND, or HELD on the ask's third
    /// attempt. `NotPresend` unless `class` is in `gowa_presend_class` and `definitive`.
    pub async fn fail(
        &self,
        id: OutboxId,
        class: &str,
        definitive: bool,
    ) -> Result<KindOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let classes = self.store.presend_classes(&mut tx).await?;
        if !definitive || !classes.iter().any(|c| c == class) {
            return Ok(KindOutcome::NotPresend);
        }
        let row = self.locked(&mut tx, id).await?;
        let to = if row.auto_attempts.saturating_add(1) >= MAX_ATTEMPTS {
            QeState::Held
        } else {
            QeState::FailedPresend
        };
        self.apply(tx, row, &[QeState::Claimed], to).await
    }

    /// `/unknown(id)`: CLAIMED -> UNKNOWN.
    pub async fn unknown(&self, id: OutboxId) -> Result<KindOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let row = self.locked(&mut tx, id).await?;
        self.apply(tx, row, &[QeState::Claimed], QeState::Unknown)
            .await
    }

    /// Ack: CLAIMED -> DONE, and a late ack UNKNOWN -> DONE. Neither sends nor adds a row.
    pub async fn ack(&self, id: OutboxId) -> Result<KindOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let row = self.locked(&mut tx, id).await?;
        self.apply(
            tx,
            row,
            &[QeState::Claimed, QeState::Unknown],
            QeState::Done,
        )
        .await
    }

    /// Moves every CLAIMED row with `claim_until < now` to UNKNOWN in one txn, rechecking each
    /// under FOR UPDATE SKIP LOCKED; returns the ids moved.
    pub async fn sweep_expired(&self) -> Result<Vec<OutboxId>, Error> {
        let now = self.clock.now_utc();
        let mut tx = self.db.tx().await?;
        let mut moved = Vec::new();
        for id in self.store.expired_claims(&mut tx, now).await? {
            let Some(row) = self.store.lock_row_skip_locked(&mut tx, id).await? else {
                continue;
            };
            let expired = row.state == QeState::Claimed && row.claim_until.is_some_and(|u| u < now);
            if expired {
                self.store
                    .update_row(&mut tx, id, QeState::Unknown, None)
                    .await?;
                moved.push(id);
            }
        }
        tx.commit().await?;
        Ok(moved)
    }

    /// The retry worker for ask `ask_id`: ask FOR UPDATE, its rows FOR UPDATE by id, then one new
    /// `NEW` row with `auto_attempts = latest + 1` only when no row is live and the latest row is
    /// FAILED_PRESEND. HELD and UNKNOWN are never retried.
    pub async fn retry(&self, ask_id: AskId) -> Result<RetryOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let ask = self
            .store
            .lock_ask(&mut tx, ask_id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "ask not found"))?;
        if ask != AskState::Escalated {
            return Ok(RetryOutcome::Skipped);
        }
        let rows = self.store.lock_ask_rows(&mut tx, ask_id).await?;
        if rows.iter().any(|r| r.state.is_live()) {
            return Ok(RetryOutcome::Skipped);
        }
        let Some(latest) = rows.iter().max_by_key(|r| r.id) else {
            return Ok(RetryOutcome::Skipped);
        };
        if latest.state != QeState::FailedPresend {
            return Ok(RetryOutcome::Skipped);
        }
        let attempts = latest
            .auto_attempts
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "auto_attempts overflow"))?;
        let id = self.store.insert_row(&mut tx, ask_id, attempts).await?;
        tx.commit().await?;
        Ok(RetryOutcome::Enqueued(id))
    }

    /// Row `id` FOR UPDATE; `NOT_FOUND` when there is none.
    async fn locked(
        &self,
        tx: &mut Box<dyn toolaah_ports::Tx>,
        id: OutboxId,
    ) -> Result<QeRow, Error> {
        self.store
            .lock_row(tx, id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "outbox row not found"))
    }

    /// Moves `row` to `to` when its state is in `from`; a row already in `to` is the NFR-17
    /// replay; anything else is stale.
    async fn apply(
        &self,
        mut tx: Box<dyn toolaah_ports::Tx>,
        row: QeRow,
        from: &[QeState],
        to: QeState,
    ) -> Result<KindOutcome, Error> {
        let id = row.id;
        if row.state == to {
            return Ok(KindOutcome::Moved { id, state: to });
        }
        if !from.contains(&row.state) {
            return Ok(KindOutcome::Stale {
                id,
                state: row.state,
            });
        }
        self.store.update_row(&mut tx, id, to, None).await?;
        tx.commit().await?;
        Ok(KindOutcome::Moved { id, state: to })
    }
}
