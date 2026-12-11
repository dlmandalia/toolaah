//! In-memory `HandoffStore` with the Postgres semantics the handoff relies on: writes staged in a
//! txn appear on commit and vanish on drop, and `lock_new` behaves like `FOR UPDATE SKIP LOCKED`.
//! It logs every lock step in order for the F8 lint, and has seed and fault hooks. For tests and
//! tools; no I/O.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_types::{OutboxId, PartyId};

use super::gated_row::DestClass;
use super::store::{Allowlist, GateRead, GateState, HandoffRow, HandoffState, HandoffStore};

/// How a logged step touched its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// Plain read, no lock (the N1 step 1 outbox read).
    Read,
    /// `FOR SHARE`.
    Share,
    /// `FOR UPDATE SKIP LOCKED`.
    UpdateSkipLocked,
    /// `FOR UPDATE` (the expiry CAS).
    Update,
}

/// One step in the lock log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockEntry {
    /// Table name; switches log as `party_send_switch`, the gate as `setting`.
    pub table: &'static str,
    /// Lock taken.
    pub mode: LockMode,
    /// Row key: outbox id, claim key, party id or setting key.
    pub row: String,
}

enum Write {
    DestClass(DestClass),
    Held(UtcTime),
    Claimed(UtcTime, Option<i32>),
    Expired,
}

impl Write {
    fn apply(self, row: &mut HandoffRow) {
        match self {
            Write::DestClass(class) => row.dest_class = Some(class),
            Write::Held(at) => {
                row.state = HandoffState::HeldGated;
                row.held_at = Some(at);
            }
            Write::Claimed(until, version) => {
                row.state = HandoffState::Claimed;
                row.claim_until = Some(until);
                row.gate_version = version;
            }
            Write::Expired => row.state = HandoffState::HeldExpired,
        }
    }
}

/// Writes a txn holds until it commits, and the outbox rows it has locked.
#[derive(Default)]
struct Pending {
    writes: Vec<(OutboxId, Write)>,
    locked: Vec<OutboxId>,
}

struct State {
    rows: BTreeMap<OutboxId, HandoffRow>,
    numbers: HashMap<String, Vec<PartyId>>,
    switches: HashMap<PartyId, bool>,
    gate: GateState,
    gate_version: i32,
    allowlist: Allowlist,
    trading_day_end: String,
    fail_gate: bool,
    allowlist_loads: usize,
    log: Vec<LockEntry>,
    open: HashMap<usize, Pending>,
}

impl State {
    fn publish(&mut self, pending: Pending) {
        for (id, write) in pending.writes {
            if let Some(row) = self.rows.get_mut(&id) {
                write.apply(row);
            }
        }
    }

    fn pending(&mut self, tx: &dyn Tx) -> Result<&mut Pending, Error> {
        self.open
            .get_mut(&tx_key(tx))
            .ok_or_else(|| internal("txn not opened by this handoff store"))
    }

    /// Whether an open txn other than `tx` holds row `id` locked.
    fn locked_elsewhere(&self, tx: &dyn Tx, id: OutboxId) -> bool {
        let key = tx_key(tx);
        self.open
            .iter()
            .any(|(k, p)| *k != key && p.locked.contains(&id))
    }

    fn log(&mut self, table: &'static str, mode: LockMode, row: String) {
        self.log.push(LockEntry { table, mode, row });
    }

    /// Stages `write` on existing row `id` in `tx`.
    fn stage(&mut self, tx: &dyn Tx, id: OutboxId, write: Write) -> Result<(), Error> {
        if !self.rows.contains_key(&id) {
            return Err(Error::new(ErrorCode::NotFound, "outbox row not found"));
        }
        self.pending(tx)?.writes.push((id, write));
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

/// Lock for paths that must not fail; no code panics while holding it.
fn relock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// In-memory handoff tables. Starts with no rows, the gate CLOSED at version 0, an empty
/// allowlist at version 0 and `trading_day_end` `00:00`.
pub struct MemHandoffStore {
    state: Shared,
}

impl Default for MemHandoffStore {
    fn default() -> MemHandoffStore {
        MemHandoffStore::new()
    }
}

impl MemHandoffStore {
    /// An empty store.
    pub fn new() -> MemHandoffStore {
        MemHandoffStore {
            state: Arc::new(Mutex::new(State {
                rows: BTreeMap::new(),
                numbers: HashMap::new(),
                switches: HashMap::new(),
                gate: GateState::Closed,
                gate_version: 0,
                allowlist: Allowlist::default(),
                trading_day_end: "00:00".to_string(),
                fail_gate: false,
                allowlist_loads: 0,
                log: Vec::new(),
                open: HashMap::new(),
            })),
        }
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

    /// Inserts or replaces committed row `row`.
    pub fn seed_row(&self, row: HandoffRow) {
        relock(&self.state).rows.insert(row.id, row);
    }

    /// Maps the WA number of `jid` to `parties` (C-V14).
    pub fn set_number_parties(&self, jid: &str, parties: &[PartyId]) {
        relock(&self.state)
            .numbers
            .insert(jid.to_string(), parties.to_vec());
    }

    /// Sets `party_send_switch` for `party`; a party never set reads OFF.
    pub fn set_switch(&self, party: PartyId, on: bool) {
        relock(&self.state).switches.insert(party, on);
    }

    /// Sets `outbound_gate` and `gate_version`.
    pub fn set_gate(&self, gate: GateState, version: i32) {
        let mut state = relock(&self.state);
        state.gate = gate;
        state.gate_version = version;
    }

    /// Sets `lks_jid_allowlist` and `allowlist_version`.
    pub fn set_allowlist(&self, jids: &[&str], version: i64) {
        relock(&self.state).allowlist = Allowlist {
            version,
            jids: jids.iter().map(|j| (*j).to_string()).collect(),
        };
    }

    /// Sets the raw `outbox.trading_day_end` value, unchecked.
    pub fn set_trading_day_end(&self, value: &str) {
        relock(&self.state).trading_day_end = value.to_string();
    }

    /// Makes `read_gate` fail like a lock timeout while `fail` is set.
    pub fn fail_gate_read(&self, fail: bool) {
        relock(&self.state).fail_gate = fail;
    }

    /// Committed row `id`.
    pub fn row(&self, id: OutboxId) -> Option<HandoffRow> {
        relock(&self.state).rows.get(&id).cloned()
    }

    /// Every lock step so far, in order.
    pub fn lock_log(&self) -> Vec<LockEntry> {
        relock(&self.state).log.clone()
    }

    /// Empties the lock log.
    pub fn clear_lock_log(&self) {
        relock(&self.state).log.clear();
    }

    /// How many times the allowlist was loaded.
    pub fn allowlist_loads(&self) -> usize {
        relock(&self.state).allowlist_loads
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state
            .lock()
            .map_err(|_| internal("handoff store lock poisoned"))
    }
}

#[async_trait]
impl HandoffStore for MemHandoffStore {
    async fn read_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<HandoffRow>, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        state.log("outbox", LockMode::Read, id.get().to_string());
        Ok(state.rows.get(&id).cloned())
    }

    async fn share_claim(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<(), Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        state.log("msg_claim", LockMode::Share, key.to_string());
        Ok(())
    }

    async fn lock_new(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        state.log("outbox", LockMode::UpdateSkipLocked, id.get().to_string());
        let new = state
            .rows
            .get(&id)
            .is_some_and(|r| r.state == HandoffState::New);
        if !new || state.locked_elsewhere(&**tx, id) {
            return Ok(false);
        }
        state.pending(&**tx)?.locked.push(id);
        Ok(true)
    }

    async fn allowlist_version(&self, tx: &mut Box<dyn Tx>) -> Result<i64, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        Ok(state.allowlist.version)
    }

    async fn load_allowlist(&self, tx: &mut Box<dyn Tx>) -> Result<Allowlist, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        state.allowlist_loads = state.allowlist_loads.saturating_add(1);
        Ok(state.allowlist.clone())
    }

    async fn number_parties(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<Vec<PartyId>, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        Ok(state.numbers.get(jid).cloned().unwrap_or_default())
    }

    async fn read_gate(
        &self,
        tx: &mut Box<dyn Tx>,
        parties: &[PartyId],
    ) -> Result<GateRead, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        if state.fail_gate {
            return Err(Error::new(ErrorCode::Deadline, "gate read lock timeout"));
        }
        let mut ids = parties.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut switches = Vec::with_capacity(ids.len());
        for id in ids {
            state.log("party_send_switch", LockMode::Share, id.get().to_string());
            switches.push((id, state.switches.get(&id).copied().unwrap_or(false)));
        }
        state.log("setting", LockMode::Share, "outbound_gate".to_string());
        Ok(GateRead {
            state: state.gate,
            gate_version: state.gate_version,
            switches,
        })
    }

    async fn set_dest_class(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        class: DestClass,
    ) -> Result<(), Error> {
        self.lock()?.stage(&**tx, id, Write::DestClass(class))
    }

    async fn set_held(&self, tx: &mut Box<dyn Tx>, id: OutboxId, at: UtcTime) -> Result<(), Error> {
        self.lock()?.stage(&**tx, id, Write::Held(at))
    }

    async fn set_claimed(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        until: UtcTime,
        gate_version: Option<i32>,
    ) -> Result<(), Error> {
        self.lock()?
            .stage(&**tx, id, Write::Claimed(until, gate_version))
    }

    async fn held_rows(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<(OutboxId, UtcTime)>, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        Ok(state
            .rows
            .values()
            .filter(|r| r.state == HandoffState::HeldGated)
            .filter_map(|r| r.held_at.map(|at| (r.id, at)))
            .collect())
    }

    async fn trading_day_end(&self, tx: &mut Box<dyn Tx>) -> Result<String, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        Ok(state.trading_day_end.clone())
    }

    async fn expire(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        let mut state = self.lock()?;
        state.pending(&**tx)?;
        state.log("outbox", LockMode::Update, id.get().to_string());
        let held = state
            .rows
            .get(&id)
            .is_some_and(|r| r.state == HandoffState::HeldGated);
        if !held || state.locked_elsewhere(&**tx, id) || state.pending(&**tx)?.locked.contains(&id)
        {
            return Ok(false);
        }
        let pending = state.pending(&**tx)?;
        pending.locked.push(id);
        pending.writes.push((id, Write::Expired));
        Ok(true)
    }
}

/// A `MemHandoffStore` txn wrapping the caller's `Tx`.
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
            .ok_or_else(|| internal("handoff txn already finished"))?;
        let committed = inner.commit().await;
        let mut state = relock(&self.state);
        let pending = state.open.remove(&self.key);
        committed?;
        if let Some(pending) = pending {
            state.publish(pending);
        }
        Ok(())
    }
}

impl Drop for MemTx {
    /// Rolls back: staged writes are discarded and row locks released.
    fn drop(&mut self) {
        relock(&self.state).open.remove(&self.key);
    }
}
