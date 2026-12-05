//! U2.51 M20 `query_escalate` escalate txn (04-lld/09-delta-v048-txn.md §4 and the F8 header;
//! 09-delta-v048-data.md §1 `banner`, `uq_outbox_qe_live`, §2 T9; 09-delta-v048-api.md §1 escalate;
//! 09-delta-v048-budgets.md §1 M20; 04-lld/00-error-codes-2.md 2021; FR-2, FR-151).
//!
//! `Escalate::escalate` is one txn in F8 order: ask FOR UPDATE, CAS OPEN -> ESCALATED, the required
//! banner insert (`at` from the clock), one `query_escalate` outbox insert (`dest_class
//! 'dipen_admin'`, `state 'NEW'`, `allowlist_version` and `claim_until` NULL, `auto_attempts` 0)
//! and one FR-2 event carrying the actor as the last write, then COMMIT, where T9 checks the banner.
//! A second tap on an ESCALATED ask returns the first result with no write (NFR-17). There is no
//! auto-escalate and no network I/O. Storage goes through the `EscalateStore` seam;
//! `MemEscalateStore` is its in-memory impl and the Postgres impl lives with the wave integrator.
//!
//! Open values decided here (U2.51 spec, Assumptions):
//! - `ErrorCode` has no 2021, so it is the outcome `EscalateOutcome::NotOpen` (2021
//!   `QUERY_ESCALATE_STATE`). A store guard trip (T9, the banner key) is an `INTERNAL` error whose
//!   detail is `GUARD_TRIPPED`.
//! - A live outbox row found at insert (unreachable behind the CAS) writes nothing and is 2021.
//! - The one event is `ask.escalated` (contracts/events/query_escalate.yaml); the banner and the
//!   outbox row are in its `after`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod mem;
mod store;

use std::sync::Arc;

use toolaah_ports::{Clock, Db, Error, ErrorCode, FieldErr, Ledger, NewEvent, Source};
use toolaah_types::{AskId, OutboxId, Version};

pub use mem::MemEscalateStore;
pub use store::{AskRow, AskState, Banner, EscalateStore, LockEntry, LockMode, QeOutboxRow};

/// Detail of a store guard trip, the annex name of 2024.
pub const GUARD_TRIPPED: &str = "INVOICE_QUERY_GUARD_TRIPPED";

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

/// The committed escalation of one ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escalation {
    /// The ask.
    pub ask_id: AskId,
    /// Always `ESCALATED`.
    pub state: AskState,
    /// Its banner.
    pub banner: Banner,
    /// Its first `query_escalate` outbox row.
    pub outbox_id: OutboxId,
}

/// Result of one escalate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EscalateOutcome {
    /// Escalated now, or the NFR-17 replay of the first escalate.
    Escalated(Escalation),
    /// 2021 `QUERY_ESCALATE_STATE`: the ask is not OPEN (or already has a live row); nothing
    /// written.
    NotOpen,
}

/// The escalate txn over an `EscalateStore`.
pub struct Escalate {
    db: Arc<dyn Db>,
    store: Arc<dyn EscalateStore>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

impl Escalate {
    /// An escalate whose txns come from `db`, rows from `store`, events go to `ledger` and times
    /// from `clock`.
    pub fn new(
        db: Arc<dyn Db>,
        store: Arc<dyn EscalateStore>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> Escalate {
        Escalate {
            db,
            store,
            ledger,
            clock,
        }
    }

    /// Escalates ask `ask_id` for `actor` in one txn (txn §4). Any `Err` writes nothing;
    /// `NOT_FOUND` for an unknown ask.
    pub async fn escalate(
        &self,
        ask_id: AskId,
        actor: &str,
        source: Source,
    ) -> Result<EscalateOutcome, Error> {
        let mut tx = self.db.tx().await?;
        let ask = self
            .store
            .lock_ask(&mut tx, ask_id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "ask not found"))?;
        match ask.state {
            AskState::Open => {}
            AskState::Escalated => return self.first_result(&mut tx, ask_id).await,
            AskState::Answered | AskState::Expired => return Ok(EscalateOutcome::NotOpen),
        }
        if !self.store.cas_escalate(&mut tx, ask_id).await? {
            return Ok(EscalateOutcome::NotOpen);
        }
        let banner = Banner {
            ask_id,
            at: self.clock.now_utc(),
            actor: actor.to_string(),
        };
        self.store.insert_banner(&mut tx, banner.clone()).await?;
        let Some(outbox_id) = self.store.insert_outbox(&mut tx, ask_id).await? else {
            return Ok(EscalateOutcome::NotOpen);
        };
        let version = ask
            .version
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "ask version overflow"))?;
        let mut event = NewEvent::new(
            banner.at,
            actor,
            source,
            "ask.escalated",
            "ask",
            ask_id.get().to_string(),
            Version::new(version),
        );
        event.before = Some(format!(
            r#"{{"id":{},"state":"OPEN","version":{}}}"#,
            ask_id.get(),
            ask.version
        ));
        event.after = Some(format!(
            r#"{{"id":{},"state":"ESCALATED","version":{version},"actor":{},"banner_at":{},"outbox_id":{}}}"#,
            ask_id.get(),
            json_str(actor),
            banner.at.unix_micros(),
            outbox_id.get()
        ));
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;
        Ok(EscalateOutcome::Escalated(Escalation {
            ask_id,
            state: AskState::Escalated,
            banner,
            outbox_id,
        }))
    }

    /// The NFR-17 replay: the committed banner and first outbox row, with no write.
    async fn first_result(
        &self,
        tx: &mut Box<dyn toolaah_ports::Tx>,
        ask_id: AskId,
    ) -> Result<EscalateOutcome, Error> {
        let banner = self.store.read_banner(tx, ask_id).await?;
        let outbox = self.store.first_outbox(tx, ask_id).await?;
        let (Some(banner), Some(outbox_id)) = (banner, outbox) else {
            return Err(Error::new(
                ErrorCode::Internal,
                "escalated ask without its banner or outbox row",
            ));
        };
        Ok(EscalateOutcome::Escalated(Escalation {
            ask_id,
            state: AskState::Escalated,
            banner,
            outbox_id,
        }))
    }
}

/// `s` as a JSON string literal; this crate has no JSON dependency.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len().saturating_add(2));
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
