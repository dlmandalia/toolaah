//! U1.6 M04 versioned `Settings::get/set` (03-hld-modules §2 M04; 04-lld/01-budgets-core M04; FR-96).
//!
//! `SettingsStore` implements the `toolaah_ports::Settings` port.
//!
//! - `get` reads an `ArcSwap<Snapshot>`: one lock-free load (Acquire), no I/O, no lock.
//! - `set` validates first, then in one txn reads the key's current version through the
//!   `SettingRows` seam, inserts one new `setting` row and appends one `setting.set` ledger event with
//!   `before`/`after` as `{"value", "version"}` objects. Old rows are never updated or deleted.
//! - Every error is typed and writes nothing: the txn is dropped (rolled back) without commit, and the
//!   snapshot changes only after `commit` returns `Ok`, by an `rcu` that replaces only that key.
//!
//! Hand-off: the Postgres `SettingRows` belongs to the wave integrator / U2.07, start-up wiring to U2.01.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

mod rows;
mod validate;

pub use rows::{SettingRow, SettingRows};

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use async_trait::async_trait;
use serde_json::{Value, json};
use toolaah_clock::Clock;
use toolaah_ports::{Db, Error, ErrorCode, Ledger, NewEvent, Setting, Settings, WriteCtx};
use toolaah_types::Version;

/// Latest `(version, value)` of every key, replaced whole on each committed set.
#[derive(Clone, Debug, Default)]
struct Snapshot {
    entries: HashMap<String, Entry>,
}

#[derive(Clone, Debug)]
struct Entry {
    ver: Version,
    value: String,
}

/// The M04 `Settings` port over the `setting` table and the ledger.
pub struct SettingsStore {
    db: Arc<dyn Db>,
    rows: Arc<dyn SettingRows>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    snapshot: ArcSwap<Snapshot>,
}

impl SettingsStore {
    /// Builds the first snapshot from `rows.latest_all()`; a load error is returned unchanged.
    pub async fn load(
        db: Arc<dyn Db>,
        rows: Arc<dyn SettingRows>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> Result<SettingsStore, Error> {
        let mut entries: HashMap<String, Entry> = HashMap::new();
        for row in rows.latest_all().await? {
            if entries.get(&row.key).is_some_and(|e| e.ver >= row.ver) {
                continue;
            }
            entries.insert(
                row.key,
                Entry {
                    ver: row.ver,
                    value: row.value,
                },
            );
        }
        Ok(SettingsStore {
            db,
            rows,
            ledger,
            clock,
            snapshot: ArcSwap::from_pointee(Snapshot { entries }),
        })
    }

    /// The event `before` for `key` at `old`: `None` for a first write, else the snapshot's value.
    /// A snapshot that does not hold `old` cannot give a true `before`, so that is `Internal`.
    fn before(&self, key: &str, old: Version) -> Result<Option<String>, Error> {
        if old.get() == 0 {
            return Ok(None);
        }
        let snap = self.snapshot.load();
        let old_value = snap
            .entries
            .get(key)
            .filter(|e| e.ver == old)
            .and_then(|e| serde_json::from_str::<Value>(&e.value).ok())
            .ok_or_else(|| Error::new(ErrorCode::Internal, "settings snapshot is behind the db"))?;
        Ok(Some(
            json!({"value": old_value, "version": old.get()}).to_string(),
        ))
    }

    /// Replaces only `key`'s entry, never with a lower version (store Release via `rcu`).
    fn publish(&self, key: &str, ver: Version, value: &str) {
        self.snapshot.rcu(|cur| {
            if cur.entries.get(key).is_some_and(|e| e.ver >= ver) {
                return Arc::clone(cur);
            }
            let mut next = Snapshot::clone(cur);
            next.entries.insert(
                key.to_owned(),
                Entry {
                    ver,
                    value: value.to_owned(),
                },
            );
            Arc::new(next)
        });
    }
}

#[async_trait]
impl Settings for SettingsStore {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match self.snapshot.load().entries.get(key) {
            Some(e) => Ok(Setting::new(key, e.ver, e.value.as_str())),
            None => Err(Error::new(ErrorCode::NotFound, "setting key not found")),
        }
    }

    async fn set(
        &self,
        ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        let parsed = validate::check(key, &value)?;
        let mut tx = self.db.tx().await?;
        let current = self
            .rows
            .current_version(&mut tx, key)
            .await?
            .unwrap_or(Version::new(0));
        if current != expected {
            return Err(Error::new(
                ErrorCode::VersionStale,
                "expected version is not current",
            ));
        }
        let new = current
            .next()
            .map_err(|_| Error::new(ErrorCode::Internal, "setting version overflow"))?;
        let before = self.before(key, current)?;
        let at = self.clock.now_utc();
        let row = SettingRow {
            key: key.to_owned(),
            ver: new,
            value,
            set_by: ctx.actor.clone(),
            set_at: at,
        };
        self.rows.insert(&mut tx, &row).await?;

        let mut event = NewEvent::new(
            at,
            ctx.actor.as_str(),
            ctx.source,
            "setting.set",
            "setting",
            key,
            new,
        );
        event.before = before;
        event.after = Some(json!({"value": parsed, "version": new.get()}).to_string());
        event.msg_id = ctx.msg_id.clone();
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;

        self.publish(key, new, &row.value);
        Ok(Setting::new(row.key, new, row.value))
    }
}
