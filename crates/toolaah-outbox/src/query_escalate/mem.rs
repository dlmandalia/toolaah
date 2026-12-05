//! In-memory `QeStore` (and the handoff's store) with the Postgres semantics this unit relies on:
//! writes staged in a txn appear on commit and vanish on drop, a txn reads its own writes, row locks
//! last until the txn ends, and the guards T7, `outbox_qe_claimed_check` and `uq_outbox_qe_live`
//! reject what the database would (04-lld/09-delta-v048-data.md §1-§2). Every lock and write goes
//! to a lock log. For tests and tools; no I/O.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_types::{AskId, OutboxId};

use super::guard;
use super::store::{
    AskState, ClaimStamp, DestClass, LockEntry, LockMode, QeRow, QeState, QeStore, TriggerCatalog,
};

/// Writes a txn holds until it commits: the new image of each written row.
#[derive(Default)]
struct Pending {
    rows: BTreeMap<OutboxId, QeRow>,
}

#[derive(Default)]
struct State {
    last_id: i64,
    rows: BTreeMap<OutboxId, QeRow>,
    asks: HashMap<AskId, AskState>,
    banners: Vec<AskId>,
    /// `dest_jid` by JID: class and `allowlist_version`.
    dest_jids: BTreeMap<String, (DestClass, i32)>,
    presend: Vec<String>,
    triggers: BTreeMap<String, char>,
    log: Vec<LockEntry>,
    /// Row locks: row id to the `tx_key` holding it.
    locks: HashMap<OutboxId, usize>,
    /// Open txns by `tx_key`.
    open: HashMap<usize, Pending>,
}

impl State {
    fn log(&mut self, table: &'static str, mode: LockMode, row: String) {
        self.log.push(LockEntry { table, mode, row });
    }

    fn pending(&mut self, key: usize) -> Result<&mut Pending, Error> {
        self.open
            .get_mut(&key)
            .ok_or_else(|| internal("txn not opened by this query_escalate store"))
    }

    /// Row `id` as txn `key` sees it.
    fn view(&self, key: usize, id: OutboxId) -> Option<QeRow> {
        self.open
            .get(&key)
            .and_then(|p| p.rows.get(&id))
            .or_else(|| self.rows.get(&id))
            .cloned()
    }

    /// Every row as txn `key` sees it, by id.
    fn view_all(&self, key: usize) -> Vec<QeRow> {
        let mut all = self.rows.clone();
        if let Some(p) = self.open.get(&key) {
            all.extend(p.rows.iter().map(|(id, row)| (*id, row.clone())));
        }
        all.into_values().collect()
    }

    /// Takes the row lock on `id` for `key`; false when another txn holds it.
    fn take_lock(&mut self, key: usize, id: OutboxId) -> bool {
        match self.locks.get(&id) {
            Some(holder) if *holder != key => false,
            _ => {
                self.locks.insert(id, key);
                true
            }
        }
    }

    /// Ends txn `key`: drops its staged writes and releases its row locks.
    fn end(&mut self, key: usize) -> Option<Pending> {
        self.locks.retain(|_, holder| *holder != key);
        self.open.remove(&key)
    }
}

type Shared = Arc<Mutex<State>>;

/// Identity of an open txn: the address of its boxed `Tx`, stable until the box is dropped.
fn tx_key(tx: &dyn Tx) -> usize {
    (tx as *const dyn Tx).cast::<()>().addr()
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// T7 `trg_outbox_qe`: the only state edges of a `query_escalate` row.
fn edge_allowed(from: QeState, to: QeState) -> bool {
    use QeState::{Claimed, Done, FailedPresend, Held, New, Unknown};
    matches!(
        (from, to),
        (New, Claimed) | (Claimed, Done | Unknown | FailedPresend | Held) | (Unknown, Done)
    )
}

/// In-memory `query_escalate` rows plus the `ask`, `banner`, `dest_jid`, `gowa_presend_class` and
/// `pg_trigger` slices the kind rule and the handoff read.
#[derive(Default)]
pub struct MemQeStore {
    state: Shared,
}

impl MemQeStore {
    /// An empty store.
    pub fn new() -> MemQeStore {
        MemQeStore::default()
    }

    /// Opens a txn on this store around `inner`: committing commits `inner` first and publishes the
    /// staged writes only if that succeeds; dropping it discards them and releases its locks.
    pub fn begin(&self, inner: Box<dyn Tx>) -> Box<dyn Tx> {
        let mut tx = Box::new(MemTx {
            state: Arc::clone(&self.state),
            key: 0,
            inner: Some(inner),
        });
        tx.key = tx_key(&*tx);
        relock(&self.state).open.insert(tx.key, Pending::default());
        tx
    }

    /// Sets ask `id` to `state` (test setup).
    pub fn seed_ask(&self, id: AskId, state: AskState) {
        relock(&self.state).asks.insert(id, state);
    }

    /// Adds the banner of ask `id` (test setup).
    pub fn seed_banner(&self, id: AskId) {
        relock(&self.state).banners.push(id);
    }

    /// Whether ask `id` has a banner.
    pub fn has_banner(&self, id: AskId) -> bool {
        relock(&self.state).banners.contains(&id)
    }

    /// Puts `row` as committed, with no guard (test setup).
    pub fn seed_row(&self, row: QeRow) {
        let mut state = relock(&self.state);
        state.last_id = state.last_id.max(row.id.get());
        state.rows.insert(row.id, row);
    }

    /// Puts a `dest_jid` row (test setup).
    pub fn seed_dest_jid(&self, jid: &str, class: DestClass, allowlist_version: i32) {
        relock(&self.state)
            .dest_jids
            .insert(jid.to_string(), (class, allowlist_version));
    }

    /// Removes a `dest_jid` row (test setup).
    pub fn remove_dest_jid(&self, jid: &str) {
        relock(&self.state).dest_jids.remove(jid);
    }

    /// Adds a `gowa_presend_class` class (test setup; the migration seeds it).
    pub fn seed_presend_class(&self, class: &str) {
        relock(&self.state).presend.push(class.to_string());
    }

    /// Sets `tgenabled` of trigger `name` (test setup).
    pub fn set_trigger(&self, name: &str, tgenabled: char) {
        relock(&self.state)
            .triggers
            .insert(name.to_string(), tgenabled);
    }

    /// Drops trigger `name` (test setup).
    pub fn remove_trigger(&self, name: &str) {
        relock(&self.state).triggers.remove(name);
    }

    /// Committed row `id`.
    pub fn row(&self, id: OutboxId) -> Option<QeRow> {
        relock(&self.state).rows.get(&id).cloned()
    }

    /// Committed rows by id.
    pub fn rows(&self) -> Vec<QeRow> {
        relock(&self.state).rows.values().cloned().collect()
    }

    /// The lock log since the last `clear_log`.
    pub fn lock_log(&self) -> Vec<LockEntry> {
        relock(&self.state).log.clone()
    }

    /// Empties the lock log.
    pub fn clear_log(&self) {
        relock(&self.state).log.clear();
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state
            .lock()
            .map_err(|_| internal("query_escalate store lock poisoned"))
    }

    /// Unlocked read of row `id`.
    pub(crate) fn read(&self, tx: &dyn Tx, id: OutboxId) -> Result<Option<QeRow>, Error> {
        let key = tx_key(tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("outbox", LockMode::Read, id.get().to_string());
        Ok(state.view(key, id))
    }

    /// Row `id` `FOR UPDATE SKIP LOCKED`.
    pub(crate) fn lock_skip(&self, tx: &dyn Tx, id: OutboxId) -> Result<Option<QeRow>, Error> {
        let key = tx_key(tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log(
            "outbox",
            LockMode::ForUpdateSkipLocked,
            id.get().to_string(),
        );
        let Some(row) = state.view(key, id) else {
            return Ok(None);
        };
        Ok(state.take_lock(key, id).then_some(row))
    }

    /// `dest_jid` rows of `class` `FOR SHARE ORDER BY jid`, as `(jid, allowlist_version)`.
    pub(crate) fn dest_jids_share(
        &self,
        tx: &dyn Tx,
        class: DestClass,
    ) -> Result<Vec<(String, i32)>, Error> {
        let key = tx_key(tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        let rows: Vec<(String, i32)> = state
            .dest_jids
            .iter()
            .filter(|(_, (c, _))| *c == class)
            .map(|(jid, (_, version))| (jid.clone(), *version))
            .collect();
        for (jid, _) in &rows {
            state.log("dest_jid", LockMode::ForShare, jid.clone());
        }
        Ok(rows)
    }

    /// Stages `state` (and `stamp`) on row `id` under T7 and the CLAIMED CHECK.
    pub(crate) fn update(
        &self,
        tx: &dyn Tx,
        id: OutboxId,
        to: QeState,
        stamp: Option<ClaimStamp>,
    ) -> Result<(), Error> {
        let key = tx_key(tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("outbox", LockMode::Update, id.get().to_string());
        let mut row = state
            .view(key, id)
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "outbox row not found"))?;
        if !edge_allowed(row.state, to) {
            return Err(guard("toolaah:outbox_qe_edge"));
        }
        if !state.take_lock(key, id) {
            return Err(Error::new(ErrorCode::Busy, "outbox row locked"));
        }
        if let Some(stamp) = stamp {
            row.dest_jid = stamp.dest_jid;
            row.allowlist_version = Some(stamp.allowlist_version);
            row.claim_until = Some(stamp.claim_until);
        }
        if to == QeState::Claimed && (row.allowlist_version.is_none() || row.claim_until.is_none())
        {
            return Err(guard("outbox_qe_claimed_check"));
        }
        row.state = to;
        state.pending(key)?.rows.insert(id, row);
        Ok(())
    }
}

/// Lock for cleanup paths that must not fail; no code panics while holding it.
fn relock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl QeStore for MemQeStore {
    async fn presend_classes(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<String>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("gowa_presend_class", LockMode::Read, "*".to_string());
        Ok(state.presend.clone())
    }

    async fn lock_row(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<Option<QeRow>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("outbox", LockMode::ForUpdate, id.get().to_string());
        let Some(row) = state.view(key, id) else {
            return Ok(None);
        };
        if !state.take_lock(key, id) {
            return Err(Error::new(ErrorCode::Busy, "outbox row locked"));
        }
        Ok(Some(row))
    }

    async fn lock_row_skip_locked(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<QeRow>, Error> {
        self.lock_skip(&**tx, id)
    }

    async fn update_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        state: QeState,
        stamp: Option<ClaimStamp>,
    ) -> Result<(), Error> {
        self.update(&**tx, id, state, stamp)
    }

    async fn expired_claims(
        &self,
        tx: &mut Box<dyn Tx>,
        now: UtcTime,
    ) -> Result<Vec<OutboxId>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("outbox", LockMode::Read, "expired".to_string());
        Ok(state
            .view_all(key)
            .into_iter()
            .filter(|r| r.state == QeState::Claimed && r.claim_until.is_some_and(|u| u < now))
            .map(|r| r.id)
            .collect())
    }

    async fn lock_ask(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<AskState>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("ask", LockMode::ForUpdate, id.get().to_string());
        Ok(state.asks.get(&id).copied())
    }

    async fn lock_ask_rows(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: AskId,
    ) -> Result<Vec<QeRow>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        let rows: Vec<QeRow> = state
            .view_all(key)
            .into_iter()
            .filter(|r| r.ask_id == ask_id)
            .collect();
        for row in &rows {
            state.log("outbox", LockMode::ForUpdate, row.id.get().to_string());
            if !state.take_lock(key, row.id) {
                return Err(Error::new(ErrorCode::Busy, "outbox row locked"));
            }
        }
        Ok(rows)
    }

    async fn insert_row(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: AskId,
        auto_attempts: u32,
    ) -> Result<OutboxId, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        let id = OutboxId::new(
            state
                .last_id
                .checked_add(1)
                .ok_or_else(|| internal("outbox id overflow"))?,
        );
        state.log("outbox", LockMode::Insert, id.get().to_string());
        let live_here = state
            .view_all(key)
            .iter()
            .any(|r| r.ask_id == ask_id && r.state.is_live());
        let live_elsewhere = state.open.iter().any(|(k, p)| {
            *k != key
                && p.rows
                    .values()
                    .any(|r| r.ask_id == ask_id && r.state.is_live())
        });
        if live_here || live_elsewhere {
            return Err(guard("uq_outbox_qe_live"));
        }
        state.last_id = id.get();
        state.pending(key)?.rows.insert(
            id,
            QeRow {
                id,
                ask_id,
                state: QeState::New,
                dest_class: DestClass::DipenAdmin,
                dest_jid: None,
                allowlist_version: None,
                claim_until: None,
                auto_attempts,
            },
        );
        Ok(id)
    }
}

#[async_trait]
impl TriggerCatalog for MemQeStore {
    async fn triggers(&self, names: &[&str]) -> Result<Vec<(String, char)>, Error> {
        let state = self.lock()?;
        Ok(names
            .iter()
            .filter_map(|name| {
                state
                    .triggers
                    .get(*name)
                    .map(|enabled| ((*name).to_string(), *enabled))
            })
            .collect())
    }
}

/// A `MemQeStore` txn wrapping the caller's `Tx`.
struct MemTx {
    state: Shared,
    key: usize,
    inner: Option<Box<dyn Tx>>,
}

#[async_trait]
impl Tx for MemTx {
    async fn commit(mut self: Box<Self>) -> Result<(), Error> {
        let inner = self
            .inner
            .take()
            .ok_or_else(|| internal("query_escalate txn already finished"))?;
        let committed = inner.commit().await;
        let mut state = relock(&self.state);
        let pending = state.end(self.key);
        committed?;
        if let Some(pending) = pending {
            state.rows.extend(pending.rows);
        }
        Ok(())
    }
}

impl Drop for MemTx {
    /// Rolls back: staged writes are discarded and row locks released.
    fn drop(&mut self) {
        relock(&self.state).end(self.key);
    }
}
