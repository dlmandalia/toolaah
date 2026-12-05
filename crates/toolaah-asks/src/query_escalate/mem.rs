//! In-memory `EscalateStore` and `Ledger` with the Postgres semantics the escalate txn relies on:
//! writes staged in a txn appear on commit and vanish on drop, a txn reads its own writes, T9 runs
//! at COMMIT and `uq_outbox_qe_live` / the banner primary key reject what the database would
//! (04-lld/09-delta-v048-data.md §1-§2). Every lock and write goes to a lock log. For tests and
//! tools; no I/O.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Ledger, NewEvent, Tx};
use toolaah_types::{AskId, EventSeq, OutboxId};

use super::guard;
use super::store::{AskRow, AskState, Banner, EscalateStore, LockEntry, LockMode, QeOutboxRow};

/// Writes a txn holds until it commits.
#[derive(Default)]
struct Pending {
    asks: HashMap<AskId, AskRow>,
    banners: Vec<Banner>,
    outbox: Vec<QeOutboxRow>,
    events: Vec<NewEvent>,
}

#[derive(Default)]
struct State {
    asks: HashMap<AskId, AskRow>,
    banners: Vec<Banner>,
    outbox: BTreeMap<OutboxId, QeOutboxRow>,
    events: Vec<NewEvent>,
    last_outbox: i64,
    fail_banner: bool,
    log: Vec<LockEntry>,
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
            .ok_or_else(|| internal("txn not opened by this escalate store"))
    }

    fn ask(&self, key: usize, id: AskId) -> Option<AskRow> {
        self.open
            .get(&key)
            .and_then(|p| p.asks.get(&id))
            .or_else(|| self.asks.get(&id))
            .copied()
    }

    fn banner(&self, key: usize, id: AskId) -> Option<Banner> {
        let staged = self.open.get(&key).map(|p| p.banners.as_slice());
        self.banners
            .iter()
            .chain(staged.unwrap_or_default())
            .find(|b| b.ask_id == id)
            .cloned()
    }

    fn outbox(&self, key: usize) -> Vec<QeOutboxRow> {
        let staged = self.open.get(&key).map(|p| p.outbox.as_slice());
        self.outbox
            .values()
            .chain(staged.unwrap_or_default())
            .cloned()
            .collect()
    }

    /// T9 `trg_qe_banner` at COMMIT of txn `key`.
    fn t9(&self, key: usize, pending: &Pending) -> Result<(), Error> {
        for row in &pending.outbox {
            let escalated = pending
                .asks
                .get(&row.ask_id)
                .or_else(|| self.asks.get(&row.ask_id))
                .is_some_and(|a| a.state == AskState::Escalated);
            if !escalated || self.banner(key, row.ask_id).is_none() {
                return Err(guard("trg_qe_banner"));
            }
        }
        Ok(())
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

fn is_live(state: &str) -> bool {
    matches!(state, "NEW" | "CLAIMED")
}

/// In-memory `ask`, `banner`, `query_escalate` outbox rows and event log.
#[derive(Default)]
pub struct MemEscalateStore {
    state: Shared,
}

impl MemEscalateStore {
    /// An empty store.
    pub fn new() -> MemEscalateStore {
        MemEscalateStore::default()
    }

    /// Opens a txn on this store around `inner`: committing runs T9, then commits `inner` and
    /// publishes the staged writes only if both succeed; dropping it discards them.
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

    /// A `Ledger` whose appends lock `ledger_head` in this store's log and are staged in the
    /// caller's txn: published on commit, dropped otherwise.
    pub fn ledger(&self) -> Arc<dyn Ledger> {
        Arc::new(MemLedger {
            state: Arc::clone(&self.state),
        })
    }

    /// Sets ask `id` to `state` at version 1 (test setup).
    pub fn seed_ask(&self, id: AskId, state: AskState) {
        relock(&self.state)
            .asks
            .insert(id, AskRow { state, version: 1 });
    }

    /// Adds a committed live `NEW` row for `ask_id`, with no guard (test setup).
    pub fn seed_outbox(&self, ask_id: AskId) {
        let mut state = relock(&self.state);
        let id = OutboxId::new(state.last_outbox.saturating_add(1));
        state.last_outbox = id.get();
        state.outbox.insert(id, new_row(id, ask_id));
    }

    /// Makes every later banner insert fail (test hook).
    pub fn fail_banner_insert(&self) {
        relock(&self.state).fail_banner = true;
    }

    /// Committed state of ask `id`.
    pub fn ask(&self, id: AskId) -> Option<AskState> {
        relock(&self.state).asks.get(&id).map(|a| a.state)
    }

    /// Committed banners.
    pub fn banners(&self) -> Vec<Banner> {
        relock(&self.state).banners.clone()
    }

    /// Committed `query_escalate` rows by id.
    pub fn outbox(&self) -> Vec<QeOutboxRow> {
        relock(&self.state).outbox.values().cloned().collect()
    }

    /// Committed events in append order.
    pub fn events(&self) -> Vec<NewEvent> {
        relock(&self.state).events.clone()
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
            .map_err(|_| internal("escalate store lock poisoned"))
    }
}

fn new_row(id: OutboxId, ask_id: AskId) -> QeOutboxRow {
    QeOutboxRow {
        id,
        ask_id,
        dest_class: "dipen_admin",
        state: "NEW",
        allowlist_version: None,
        claim_until: None,
        auto_attempts: 0,
    }
}

/// Lock for cleanup paths that must not fail; no code panics while holding it.
fn relock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl EscalateStore for MemEscalateStore {
    async fn lock_ask(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<AskRow>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("ask", LockMode::ForUpdate, id.get().to_string());
        Ok(state.ask(key, id))
    }

    async fn cas_escalate(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<bool, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        // The row is already FOR UPDATE in this txn: the CAS takes no new lock, so it is not logged.
        let Some(ask) = state.ask(key, id).filter(|a| a.state == AskState::Open) else {
            return Ok(false);
        };
        let version = ask
            .version
            .checked_add(1)
            .ok_or_else(|| internal("ask version overflow"))?;
        state.pending(key)?.asks.insert(
            id,
            AskRow {
                state: AskState::Escalated,
                version,
            },
        );
        Ok(true)
    }

    async fn insert_banner(&self, tx: &mut Box<dyn Tx>, banner: Banner) -> Result<(), Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("banner", LockMode::Insert, banner.ask_id.get().to_string());
        if state.fail_banner {
            return Err(internal("banner insert failed"));
        }
        if state.banner(key, banner.ask_id).is_some() {
            return Err(guard("banner_pkey"));
        }
        state.pending(key)?.banners.push(banner);
        Ok(())
    }

    async fn read_banner(&self, tx: &mut Box<dyn Tx>, id: AskId) -> Result<Option<Banner>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("banner", LockMode::Read, id.get().to_string());
        Ok(state.banner(key, id))
    }

    async fn first_outbox(
        &self,
        tx: &mut Box<dyn Tx>,
        id: AskId,
    ) -> Result<Option<OutboxId>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("outbox", LockMode::Read, id.get().to_string());
        Ok(state
            .outbox(key)
            .iter()
            .filter(|r| r.ask_id == id)
            .map(|r| r.id)
            .min())
    }

    async fn insert_outbox(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: AskId,
    ) -> Result<Option<OutboxId>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        let next = state
            .last_outbox
            .checked_add(1)
            .ok_or_else(|| internal("outbox id overflow"))?;
        state.log("outbox", LockMode::Insert, next.to_string());
        let live_here = state
            .outbox(key)
            .iter()
            .any(|r| r.ask_id == ask_id && is_live(r.state));
        let live_elsewhere = state.open.iter().any(|(k, p)| {
            *k != key
                && p.outbox
                    .iter()
                    .any(|r| r.ask_id == ask_id && is_live(r.state))
        });
        if live_here || live_elsewhere {
            return Ok(None);
        }
        let id = OutboxId::new(next);
        state.last_outbox = next;
        state.pending(key)?.outbox.push(new_row(id, ask_id));
        Ok(Some(id))
    }
}

/// The store's `Ledger`: staged per txn, `ledger_head` logged on every append.
struct MemLedger {
    state: Shared,
}

#[async_trait]
impl Ledger for MemLedger {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let key = tx_key(&**tx);
        let mut state = relock(&self.state);
        state.log("ledger_head", LockMode::LedgerHead, event.action.clone());
        let committed = state.events.len();
        let pending = state.pending(key)?;
        pending.events.push(event);
        let seq = committed
            .checked_add(pending.events.len())
            .and_then(|n| i64::try_from(n).ok())
            .ok_or_else(|| internal("event seq overflow"))?;
        Ok(EventSeq::new(seq))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(internal("not used by the escalate txn"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(internal("not used by the escalate txn"))
    }
}

/// A `MemEscalateStore` txn wrapping the caller's `Tx`.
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
            .ok_or_else(|| internal("escalate txn already finished"))?;
        let checked = {
            let state = relock(&self.state);
            match state.open.get(&self.key) {
                Some(pending) => state.t9(self.key, pending),
                None => Err(internal("txn not opened by this escalate store")),
            }
        };
        if let Err(err) = checked {
            relock(&self.state).open.remove(&self.key);
            return Err(err);
        }
        let committed = inner.commit().await;
        let mut state = relock(&self.state);
        let pending = state.open.remove(&self.key);
        committed?;
        if let Some(pending) = pending {
            state.asks.extend(pending.asks);
            state.banners.extend(pending.banners);
            state
                .outbox
                .extend(pending.outbox.into_iter().map(|r| (r.id, r)));
            state.events.extend(pending.events);
        }
        Ok(())
    }
}

impl Drop for MemTx {
    /// Rolls back: staged writes are discarded.
    fn drop(&mut self) {
        relock(&self.state).open.remove(&self.key);
    }
}
