//! U2.51 M04 `dest_jid` allowlist write (04-lld/09-delta-v048-txn.md §7 and the F8 header;
//! 09-delta-v048-data.md §1 `dest_jid`, §2 T6; 09-delta-v048-api.md §1 dest-jid;
//! 09-delta-v048-budgets.md §1 M04; 04-lld/00-error-codes-2.md 2022, 2024; FR-2, FR-60, FR-150).
//!
//! `DestJid::set_dest_jid` and `DestJid::remove_dest_jid` are one txn each, in F8 order: the live
//! `booking_post` rows FOR SHARE by id, the live `query_escalate` outbox rows FOR SHARE by id, the
//! `dest_jid` row FOR UPDATE (the setting slot), the write, then one FR-2 event with the actor and
//! the before/after `allowlist_version` as the last write. A new JID starts at version 1 and every
//! later write, an unchanged class included, stores OLD + 1 against `expected_version`. The FR-60
//! Bullion JID cannot be removed or moved to another class while a `booking_post` is live. No
//! network I/O. Storage goes through the `DestJidStore` seam; `MemDestJidStore` is its in-memory
//! impl and the Postgres impl lives with the wave integrator.
//!
//! Open values decided here (U2.51 spec, Assumptions):
//! - `ErrorCode` has no 2022, so it is the outcome `DestJidOutcome::Pinned` (2022
//!   `DEST_JID_PINNED`). A store guard trip (T6) is an `INTERNAL` error whose detail is
//!   `GUARD_TRIPPED` (2024 `INVOICE_QUERY_GUARD_TRIPPED`).
//! - Removing a row is a seam operation; its SQL (data §4 grants no DELETE) is the integrator's.
//! - Every write, removal included, is one `dest_jid.write` event
//!   (contracts/events/query_escalate.yaml); a removal has `class` and `allowlist_version` null in
//!   `after`.
//! - `expected_version` of a removal is required; a write to a JID with no row needs `None`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod mem;
mod store;

use std::sync::Arc;

use serde_json::json;
use toolaah_clock::Clock;
use toolaah_ports::{Db, Error, ErrorCode, FieldErr, Ledger, NewEvent, Source, Tx};
use toolaah_types::Version;

pub use mem::MemDestJidStore;
pub use store::{DestClass, DestJidRow, DestJidStore, LockEntry, LockMode};

/// Detail of a store guard trip, the annex name of 2024.
pub const GUARD_TRIPPED: &str = "INVOICE_QUERY_GUARD_TRIPPED";

/// The one event action of a `dest_jid` write.
const ACTION: &str = "dest_jid.write";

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

/// Result of one `dest_jid` write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestJidOutcome {
    /// The row as written.
    Written(DestJidRow),
    /// The row as it was before its removal.
    Removed(DestJidRow),
    /// 2022 `DEST_JID_PINNED`: the FR-60 Bullion JID with a live `booking_post`; nothing written.
    Pinned,
}

/// The `dest_jid` write over a `DestJidStore`.
pub struct DestJid {
    db: Arc<dyn Db>,
    store: Arc<dyn DestJidStore>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

fn stale() -> Error {
    Error::new(
        ErrorCode::VersionStale,
        "dest_jid allowlist_version is stale",
    )
}

impl DestJid {
    /// A writer whose txns come from `db`, rows from `store`, events go to `ledger` and times
    /// from `clock`.
    pub fn new(
        db: Arc<dyn Db>,
        store: Arc<dyn DestJidStore>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> DestJid {
        DestJid {
            db,
            store,
            ledger,
            clock,
        }
    }

    /// Inserts `jid` at version 1 (`expected_version` `None`) or rewrites it as `class` at
    /// OLD + 1 (`expected_version` `Some(OLD)`); else `VERSION_STALE` with no write.
    pub async fn set_dest_jid(
        &self,
        jid: &str,
        class: DestClass,
        expected_version: Option<i32>,
        actor: &str,
        source: Source,
    ) -> Result<DestJidOutcome, Error> {
        let (mut tx, bp_live, old) = self.lock(jid).await?;
        let row = match (old, expected_version) {
            (None, None) => {
                let row = DestJidRow {
                    jid: jid.to_string(),
                    class,
                    allowlist_version: 1,
                };
                self.store.insert_dest_jid(&mut tx, row.clone()).await?;
                self.append(&mut tx, None, Some(&row), actor, source)
                    .await?;
                row
            }
            (Some((old, pinned)), Some(expected)) if old.allowlist_version == expected => {
                if pinned && bp_live && class != old.class {
                    return Ok(DestJidOutcome::Pinned);
                }
                let row = DestJidRow {
                    jid: jid.to_string(),
                    class,
                    allowlist_version: old
                        .allowlist_version
                        .checked_add(1)
                        .ok_or_else(|| Error::new(ErrorCode::Internal, "version overflow"))?,
                };
                self.store.update_dest_jid(&mut tx, row.clone()).await?;
                self.append(&mut tx, Some(&old), Some(&row), actor, source)
                    .await?;
                row
            }
            _ => return Err(stale()),
        };
        tx.commit().await?;
        Ok(DestJidOutcome::Written(row))
    }

    /// Removes `jid` at `expected_version`; `NOT_FOUND` when there is no row, `VERSION_STALE`
    /// when the version moved.
    pub async fn remove_dest_jid(
        &self,
        jid: &str,
        expected_version: i32,
        actor: &str,
        source: Source,
    ) -> Result<DestJidOutcome, Error> {
        let (mut tx, bp_live, old) = self.lock(jid).await?;
        let (old, pinned) =
            old.ok_or_else(|| Error::new(ErrorCode::NotFound, "dest_jid not found"))?;
        if old.allowlist_version != expected_version {
            return Err(stale());
        }
        if pinned && bp_live {
            return Ok(DestJidOutcome::Pinned);
        }
        self.store.remove_dest_jid(&mut tx, jid).await?;
        self.append(&mut tx, Some(&old), None, actor, source)
            .await?;
        tx.commit().await?;
        Ok(DestJidOutcome::Removed(old))
    }

    /// Steps 1-3 of txn §7: the live rows FOR SHARE, the Bullion JID, the row FOR UPDATE.
    /// Returns the txn, whether a `booking_post` is live, and the row with whether it is the
    /// Bullion JID.
    async fn lock(
        &self,
        jid: &str,
    ) -> Result<(Box<dyn Tx>, bool, Option<(DestJidRow, bool)>), Error> {
        let mut tx = self.db.tx().await?;
        let bp_live = !self
            .store
            .share_live_booking_posts(&mut tx)
            .await?
            .is_empty();
        self.store.share_live_qe_outbox(&mut tx).await?;
        let bullion = self.store.bullion_jid(&mut tx).await?;
        let pinned = bullion.as_deref() == Some(jid);
        let old = self.store.lock_dest_jid(&mut tx, jid).await?;
        Ok((tx, bp_live, old.map(|row| (row, pinned))))
    }

    /// The FR-2 event of one write, last in the txn.
    async fn append(
        &self,
        tx: &mut Box<dyn Tx>,
        before: Option<&DestJidRow>,
        after: Option<&DestJidRow>,
        actor: &str,
        source: Source,
    ) -> Result<(), Error> {
        let jid = after.or(before).map(|r| r.jid.clone()).unwrap_or_default();
        let version = after.or(before).map_or(1, |r| r.allowlist_version);
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            actor,
            source,
            ACTION,
            "dest_jid",
            jid.clone(),
            Version::new(version),
        );
        event.before = Some(
            json!({
                "jid": jid,
                "class": before.map(|r| r.class.as_str()),
                "allowlist_version": before.map(|r| r.allowlist_version),
            })
            .to_string(),
        );
        event.after = Some(
            json!({
                "jid": jid,
                "class": after.map(|r| r.class.as_str()),
                "allowlist_version": after.map(|r| r.allowlist_version),
                "actor": actor,
            })
            .to_string(),
        );
        self.ledger.append(tx, event).await?;
        Ok(())
    }
}
