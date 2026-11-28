//! Fake allocation store: committed rows, per-transaction pending writes and `trade_delivery_v` status.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use toolaah_delivery::handover::{AllocState, Handover, HandoverRow, HandoverStore, Release};
use toolaah_ports::{Db, Error, ErrorCode, IstDate, Tx, WriteCtx};
use toolaah_types::{AllocationId, TradeId, Version};

/// One committed `allocation` row plus its bar weight (sql/0003 `allocation`, `bar.weight`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub trade_id: TradeId,
    pub state: AllocState,
    pub delivery_date: IstDate,
    pub version: Version,
    pub weight: i64,
}

/// Trade status as `trade_delivery_v` computes it (sql/0003 line 94).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Open,
    PartDelivered,
    Delivered,
}

#[derive(Default)]
pub struct State {
    pub committed: BTreeMap<AllocationId, Row>,
    pub trade_qty: BTreeMap<TradeId, i64>,
    /// Writes of the open transaction; `None` when no transaction is open.
    pending: Option<Vec<Release>>,
    pub tx_opened: usize,
    pub commits: usize,
    pub lock_calls: Vec<Vec<AllocationId>>,
    pub release_calls: Vec<Vec<Release>>,
    pub tx_err: Option<Error>,
    pub lock_err: Option<Error>,
    pub release_err: Option<Error>,
    pub commit_err: Option<Error>,
    /// Rows `lock` returns on top of the real ones (a store breaking its contract).
    pub lock_extra: Vec<HandoverRow>,
    /// `lock` reports each version one lower, as if a writer bumped the row after the read.
    pub stale_lock: bool,
}

#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<State>>);

impl Fake {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    pub fn add_trade(&self, trade_id: TradeId, qty: i64) {
        self.state().trade_qty.insert(trade_id, qty);
    }

    pub fn add_row(&self, id: AllocationId, trade_id: TradeId, state: AllocState, weight: i64) {
        self.state().committed.insert(
            id,
            Row {
                trade_id,
                state,
                delivery_date: crate::DO_DATE,
                version: Version::INITIAL,
                weight,
            },
        );
    }

    pub fn row(&self, id: AllocationId) -> Row {
        self.state().committed.get(&id).cloned().unwrap()
    }

    pub fn snapshot(&self) -> BTreeMap<AllocationId, Row> {
        self.state().committed.clone()
    }

    /// `trade_delivery_v.status`: weight over `RELEASED`/`RECEIVED` rows against `trade.qty`.
    pub fn status(&self, trade_id: TradeId) -> Status {
        let st = self.state();
        let delivered: i64 = st
            .committed
            .values()
            .filter(|r| r.trade_id == trade_id)
            .filter(|r| matches!(r.state, AllocState::Released | AllocState::Received))
            .map(|r| r.weight)
            .sum();
        let qty = st.trade_qty.get(&trade_id).copied().unwrap();
        if delivered == 0 {
            Status::Open
        } else if qty - delivered > 0 {
            Status::PartDelivered
        } else {
            Status::Delivered
        }
    }

    pub fn handover(&self) -> Handover<FakeStore> {
        Handover::new(FakeStore(self.clone()), Arc::new(FakeDb(self.clone())))
    }
}

pub struct FakeDb(Fake);

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let mut st = self.0.state();
        if let Some(e) = st.tx_err.take() {
            return Err(e);
        }
        assert!(st.pending.is_none(), "fake allows one open transaction");
        st.tx_opened += 1;
        st.pending = Some(Vec::new());
        Ok(Box::new(FakeTx(self.0.clone())))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Applies the pending writes on `commit`; dropping it discards them (rollback).
pub struct FakeTx(Fake);

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut st = self.0.state();
        if let Some(e) = st.commit_err.take() {
            return Err(e);
        }
        let writes = st.pending.take().unwrap_or_default();
        for w in writes {
            let row = st.committed.get_mut(&w.id).unwrap();
            row.state = AllocState::Released;
            row.delivery_date = w.delivery_date;
            row.version = row.version.next().unwrap();
        }
        st.commits += 1;
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        self.0.state().pending = None;
    }
}

pub struct FakeStore(Fake);

#[async_trait]
impl HandoverStore for FakeStore {
    async fn lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<Vec<HandoverRow>, Error> {
        let mut st = self.0.state();
        st.lock_calls.push(ids.to_vec());
        if let Some(e) = st.lock_err.take() {
            return Err(e);
        }
        let mut rows: Vec<HandoverRow> = ids
            .iter()
            .filter_map(|id| {
                st.committed.get(id).map(|r| HandoverRow {
                    id: *id,
                    trade_id: r.trade_id,
                    state: r.state,
                    delivery_date: r.delivery_date,
                    version: if st.stale_lock {
                        Version::new(r.version.get() - 1)
                    } else {
                        r.version
                    },
                })
            })
            .collect();
        rows.extend(st.lock_extra.iter().cloned());
        Ok(rows)
    }

    async fn release(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        rows: &[Release],
    ) -> Result<(), Error> {
        let mut st = self.0.state();
        st.release_calls.push(rows.to_vec());
        if let Some(e) = st.release_err.take() {
            return Err(e);
        }
        for r in rows {
            let current = st.committed.get(&r.id).map(|row| row.version);
            if current != Some(r.expected_version) {
                return Err(Error::new(
                    ErrorCode::VersionStale,
                    "allocation version changed",
                ));
            }
            st.pending.as_mut().unwrap().push(r.clone());
        }
        Ok(())
    }
}
