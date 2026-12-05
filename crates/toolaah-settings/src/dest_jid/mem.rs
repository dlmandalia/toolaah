//! In-memory `DestJidStore` and `Ledger` with the Postgres semantics the `dest_jid` write relies
//! on: writes staged in a txn appear on commit and vanish on drop, a txn reads its own writes, and
//! T6 (`trg_dest_jid_pin`: INSERT at 1, every write OLD + 1) rejects what the database would
//! (04-lld/09-delta-v048-data.md §1-§2). Every lock and write goes to a lock log. For tests and
//! tools; no I/O.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Ledger, NewEvent, Tx};
use toolaah_types::EventSeq;

use super::guard;
use super::store::{DestClass, DestJidRow, DestJidStore, LockEntry, LockMode};

/// Writes a txn holds until it commits: the new image of each written JID (`None` = removed).
#[derive(Default)]
struct Pending {
    rows: BTreeMap<String, Option<DestJidRow>>,
    events: Vec<NewEvent>,
}

#[derive(Default)]
struct State {
    rows: BTreeMap<String, DestJidRow>,
    /// `booking_post` id to live.
    booking_posts: BTreeMap<i64, bool>,
    /// `query_escalate` outbox id to live.
    qe_outbox: BTreeMap<i64, bool>,
    bullion: Option<String>,
    events: Vec<NewEvent>,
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
            .ok_or_else(|| internal("txn not opened by this dest_jid store"))
    }

    /// The row of `jid` as txn `key` sees it.
    fn view(&self, key: usize, jid: &str) -> Option<DestJidRow> {
        match self.open.get(&key).and_then(|p| p.rows.get(jid)) {
            Some(staged) => staged.clone(),
            None => self.rows.get(jid).cloned(),
        }
    }

    /// Shares the live ids of `rows` in id order under `table`.
    fn share(
        &mut self,
        key: usize,
        table: &'static str,
        live: Vec<i64>,
    ) -> Result<Vec<i64>, Error> {
        self.pending(key)?;
        for id in &live {
            self.log(table, LockMode::ForShare, id.to_string());
        }
        Ok(live)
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

fn live_ids(rows: &BTreeMap<i64, bool>) -> Vec<i64> {
    rows.iter()
        .filter(|(_, live)| **live)
        .map(|(id, _)| *id)
        .collect()
}

/// In-memory `dest_jid` table, the live-row slices it shares, the FR-60 setting and an event log.
#[derive(Default)]
pub struct MemDestJidStore {
    state: Shared,
}

impl MemDestJidStore {
    /// An empty store.
    pub fn new() -> MemDestJidStore {
        MemDestJidStore::default()
    }

    /// Opens a txn on this store around `inner`: committing commits `inner` first and publishes the
    /// staged writes only if that succeeds; dropping it discards them.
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

    /// Puts a committed `dest_jid` row, with no guard (test setup).
    pub fn seed_dest_jid(&self, jid: &str, class: DestClass, allowlist_version: i32) {
        relock(&self.state).rows.insert(
            jid.to_string(),
            DestJidRow {
                jid: jid.to_string(),
                class,
                allowlist_version,
            },
        );
    }

    /// Puts `booking_post` `id`, live or not (test setup).
    pub fn seed_booking_post(&self, id: i64, live: bool) {
        relock(&self.state).booking_posts.insert(id, live);
    }

    /// Puts `query_escalate` outbox row `id`, live or not (test setup).
    pub fn seed_qe_outbox(&self, id: i64, live: bool) {
        relock(&self.state).qe_outbox.insert(id, live);
    }

    /// Sets the FR-60 Bullion JID (test setup; the migration seeds it).
    pub fn set_bullion_jid(&self, jid: &str) {
        relock(&self.state).bullion = Some(jid.to_string());
    }

    /// Committed row of `jid`.
    pub fn row(&self, jid: &str) -> Option<DestJidRow> {
        relock(&self.state).rows.get(jid).cloned()
    }

    /// Committed rows by JID.
    pub fn rows(&self) -> Vec<DestJidRow> {
        relock(&self.state).rows.values().cloned().collect()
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
            .map_err(|_| internal("dest_jid store lock poisoned"))
    }
}

/// Lock for cleanup paths that must not fail; no code panics while holding it.
fn relock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl DestJidStore for MemDestJidStore {
    async fn share_live_booking_posts(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<i64>, Error> {
        let mut state = self.lock()?;
        let live = live_ids(&state.booking_posts);
        state.share(tx_key(&**tx), "booking_post", live)
    }

    async fn share_live_qe_outbox(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<i64>, Error> {
        let mut state = self.lock()?;
        let live = live_ids(&state.qe_outbox);
        state.share(tx_key(&**tx), "outbox", live)
    }

    async fn bullion_jid(&self, tx: &mut Box<dyn Tx>) -> Result<Option<String>, Error> {
        let mut state = self.lock()?;
        state.pending(tx_key(&**tx))?;
        state.log("setting", LockMode::Read, "fr60_bullion_jid".to_string());
        Ok(state.bullion.clone())
    }

    async fn lock_dest_jid(
        &self,
        tx: &mut Box<dyn Tx>,
        jid: &str,
    ) -> Result<Option<DestJidRow>, Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("dest_jid", LockMode::ForUpdate, jid.to_string());
        Ok(state.view(key, jid))
    }

    async fn insert_dest_jid(&self, tx: &mut Box<dyn Tx>, row: DestJidRow) -> Result<(), Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("dest_jid", LockMode::Insert, row.jid.clone());
        if row.allowlist_version != 1 {
            return Err(guard("trg_dest_jid_pin"));
        }
        if state.view(key, &row.jid).is_some() {
            return Err(guard("dest_jid_pkey"));
        }
        state.pending(key)?.rows.insert(row.jid.clone(), Some(row));
        Ok(())
    }

    async fn update_dest_jid(&self, tx: &mut Box<dyn Tx>, row: DestJidRow) -> Result<(), Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("dest_jid", LockMode::Update, row.jid.clone());
        let old = state
            .view(key, &row.jid)
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "dest_jid not found"))?;
        if old.allowlist_version.checked_add(1) != Some(row.allowlist_version) {
            return Err(guard("trg_dest_jid_pin"));
        }
        state.pending(key)?.rows.insert(row.jid.clone(), Some(row));
        Ok(())
    }

    async fn remove_dest_jid(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<(), Error> {
        let key = tx_key(&**tx);
        let mut state = self.lock()?;
        state.pending(key)?;
        state.log("dest_jid", LockMode::Delete, jid.to_string());
        if state.view(key, jid).is_none() {
            return Err(Error::new(ErrorCode::NotFound, "dest_jid not found"));
        }
        state.pending(key)?.rows.insert(jid.to_string(), None);
        Ok(())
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
        Err(internal("not used by the dest_jid write"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(internal("not used by the dest_jid write"))
    }
}

/// A `MemDestJidStore` txn wrapping the caller's `Tx`.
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
            .ok_or_else(|| internal("dest_jid txn already finished"))?;
        let committed = inner.commit().await;
        let mut state = relock(&self.state);
        let pending = state.open.remove(&self.key);
        committed?;
        if let Some(pending) = pending {
            for (jid, row) in pending.rows {
                match row {
                    Some(row) => state.rows.insert(jid, row),
                    None => state.rows.remove(&jid),
                };
            }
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
