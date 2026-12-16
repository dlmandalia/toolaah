//! In-memory `OutboxStore` with the Postgres semantics of `outbox` under the M21 rules: rows staged
//! in a txn appear on commit and vanish on drop, and claims behave like `FOR UPDATE SKIP LOCKED`
//! (contracts/sql/0012_outbox.sql). For tests and tools; no I/O.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_clock::{Clock, UtcTime};
use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_types::OutboxId;

use super::store::{ClaimedRow, DeadRow, OutboxStore, Row, RowState};

/// Writes a txn holds until it commits.
#[derive(Default)]
struct Pending {
    inserts: Vec<Row>,
    /// Rows to set `DONE`; they stay row-locked (skipped by claims) until the txn ends.
    done: Vec<OutboxId>,
}

#[derive(Default)]
struct State {
    last_id: i64,
    rows: Vec<Row>,
    /// Open txns by `tx_key`.
    open: HashMap<usize, Pending>,
}

impl State {
    fn publish(&mut self, pending: Pending) {
        self.rows.extend(pending.inserts);
        for id in pending.done {
            if let Some(row) = self.rows.iter_mut().find(|r| r.id == id) {
                finish(row, RowState::Done);
            }
        }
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

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "outbox row not found")
}

fn is_open(state: RowState) -> bool {
    matches!(state, RowState::New | RowState::Claimed)
}

/// Moves an open row to `DONE` or `DEAD`; a finished row is left as is.
fn finish(row: &mut Row, to: RowState) {
    if is_open(row.state) {
        row.state = to;
        row.claim_until = None;
    }
}

/// The `fail` rule on an open row: attempts +1, then `DEAD` (returned) or `NEW` due `now + wait`.
fn fail_row(
    row: &mut Row,
    now: UtcTime,
    retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
) -> Result<Option<DeadRow>, Error> {
    let attempts = row
        .attempts
        .checked_add(1)
        .ok_or_else(|| internal("outbox attempts overflow"))?;
    let dead = match retry(attempts) {
        None => {
            finish(row, RowState::Dead);
            Some(DeadRow {
                id: row.id,
                kind: row.kind,
                attempts,
            })
        }
        Some(wait) => {
            row.due_at = now
                .checked_add(wait)
                .ok_or_else(|| internal("outbox due_at overflow"))?;
            row.state = RowState::New;
            row.claim_until = None;
            None
        }
    };
    row.attempts = attempts;
    Ok(dead)
}

fn claimable(row: &Row, now: UtcTime) -> bool {
    match row.state {
        RowState::New => row.due_at <= now,
        RowState::Claimed => row.claim_until.is_some_and(|until| until <= now),
        RowState::Done | RowState::Dead => false,
    }
}

/// In-memory `outbox` table; "now" comes from the injected `Clock`.
pub struct MemStore {
    clock: Arc<dyn Clock>,
    state: Shared,
}

impl MemStore {
    /// An empty table on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> MemStore {
        MemStore {
            clock,
            state: Shared::default(),
        }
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

    /// Committed rows by id.
    pub fn snapshot(&self) -> Result<Vec<Row>, Error> {
        let mut rows = self.lock()?.rows.clone();
        rows.sort_unstable_by_key(|r| r.id);
        Ok(rows)
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state
            .lock()
            .map_err(|_| internal("outbox store lock poisoned"))
    }
}

/// Lock for cleanup paths that must not fail; no code panics while holding it.
fn relock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[async_trait]
impl OutboxStore for MemStore {
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: &'static str,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error> {
        let due_at = self
            .clock
            .now_utc()
            .checked_add(delay)
            .ok_or_else(|| internal("outbox due_at overflow"))?;
        let mut guard = self.lock()?;
        let state = &mut *guard;
        let pending = state
            .open
            .get_mut(&tx_key(&**tx))
            .ok_or_else(|| internal("txn not opened by this outbox store"))?;
        let last = state
            .last_id
            .checked_add(1)
            .ok_or_else(|| internal("outbox id overflow"))?;
        let id = OutboxId::new(last);
        pending.inserts.push(Row {
            id,
            kind,
            payload,
            due_at,
            state: RowState::New,
            attempts: 0,
            claim_until: None,
        });
        state.last_id = last;
        Ok(id)
    }

    async fn claim(
        &self,
        limit: usize,
        lease: Duration,
        out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error> {
        let now = self.clock.now_utc();
        let until = now
            .checked_add(lease)
            .ok_or_else(|| internal("outbox claim_until overflow"))?;
        let mut state = self.lock()?;
        let locked: Vec<OutboxId> = state
            .open
            .values()
            .flat_map(|p| p.done.iter().copied())
            .collect();
        let mut due: Vec<(UtcTime, OutboxId)> = state
            .rows
            .iter()
            .filter(|r| claimable(r, now) && !locked.contains(&r.id))
            .map(|r| (r.due_at, r.id))
            .collect();
        due.sort_unstable();
        due.truncate(limit);
        for (_, id) in due {
            let Some(row) = state.rows.iter_mut().find(|r| r.id == id) else {
                continue;
            };
            row.state = RowState::Claimed;
            row.claim_until = Some(until);
            out.push(ClaimedRow {
                id,
                kind: row.kind,
                payload: row.payload.clone(),
                attempts: row.attempts,
            });
        }
        Ok(())
    }

    async fn complete(&self, id: OutboxId) -> Result<(), Error> {
        let mut state = self.lock()?;
        let row = state
            .rows
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(not_found)?;
        finish(row, RowState::Done);
        Ok(())
    }

    async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error> {
        let mut state = self.lock()?;
        let row = state
            .rows
            .iter_mut()
            .find(|r| r.id == id && kinds.contains(&r.kind))
            .ok_or_else(not_found)?;
        finish(row, RowState::Done);
        Ok(())
    }

    async fn fail(
        &self,
        id: OutboxId,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<Option<DeadRow>, Error> {
        let now = self.clock.now_utc();
        let mut state = self.lock()?;
        let row = state
            .rows
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(not_found)?;
        if !is_open(row.state) {
            return Ok(None);
        }
        fail_row(row, now, retry)
    }

    async fn expire_leases(
        &self,
        limit: usize,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
        out: &mut Vec<DeadRow>,
    ) -> Result<(), Error> {
        let now = self.clock.now_utc();
        let mut state = self.lock()?;
        let locked: Vec<OutboxId> = state
            .open
            .values()
            .flat_map(|p| p.done.iter().copied())
            .collect();
        let mut lapsed: Vec<(UtcTime, OutboxId)> = state
            .rows
            .iter()
            .filter(|r| {
                r.state == RowState::Claimed && claimable(r, now) && !locked.contains(&r.id)
            })
            .map(|r| (r.due_at, r.id))
            .collect();
        lapsed.sort_unstable();
        lapsed.truncate(limit);
        // Work on a copy so an `Err` part-way leaves every row as it was.
        let mut rows = state.rows.clone();
        let mut dead = Vec::new();
        for (_, id) in lapsed {
            let Some(row) = rows.iter_mut().find(|r| r.id == id) else {
                continue;
            };
            dead.extend(fail_row(row, now, retry)?);
        }
        state.rows = rows;
        out.extend(dead);
        Ok(())
    }

    async fn requeue_dead(&self, ids: &[OutboxId]) -> Result<Vec<OutboxId>, Error> {
        let now = self.clock.now_utc();
        let mut state = self.lock()?;
        let mut changed = Vec::new();
        for row in state.rows.iter_mut() {
            if row.state == RowState::Dead && ids.contains(&row.id) {
                row.state = RowState::New;
                row.attempts = 0;
                row.due_at = now;
                row.claim_until = None;
                changed.push(row.id);
            }
        }
        changed.sort_unstable();
        Ok(changed)
    }

    async fn mark_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error> {
        let mut guard = self.lock()?;
        let state = &mut *guard;
        let pending = state
            .open
            .get_mut(&tx_key(&**tx))
            .ok_or_else(|| internal("txn not opened by this outbox store"))?;
        let committed = state.rows.iter().find(|r| r.id == id).map(|r| r.state);
        let staged = pending.inserts.iter().any(|r| r.id == id);
        match committed {
            Some(s) if !is_open(s) => Ok(()),
            None if !staged => Err(not_found()),
            _ => {
                if !pending.done.contains(&id) {
                    pending.done.push(id);
                }
                Ok(())
            }
        }
    }

    async fn next_due(&self) -> Result<Option<UtcTime>, Error> {
        let now = self.clock.now_utc();
        let state = self.lock()?;
        Ok(state
            .rows
            .iter()
            .filter(|r| r.state == RowState::New && r.due_at > now)
            .map(|r| r.due_at)
            .min())
    }
}

/// A `MemStore` txn wrapping the caller's `Tx`.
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
            .ok_or_else(|| internal("outbox txn already finished"))?;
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
