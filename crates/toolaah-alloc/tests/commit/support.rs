//! Fixtures, a fake database that enforces `allocation_bar_live_uq`, and the mocked store.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Barrier, Mutex, MutexGuard};

use async_trait::async_trait;
use toolaah_alloc::commit::{
    BarMeta, CommitStore, Committer, NewAllocation, RunSnapshot, SavedAllocation, TradeVersion,
};
use toolaah_ports::{
    AllocEngine, AllotRun, Clock, Db, Error, ErrorCode, ExcessEntryIn, ExcessLedger, IstDate,
    Ledger, Mono, NewEvent, Plan, PlanLine, PriceState, Side, SolveBar, SolveErr, SolveInput,
    SolveTrade, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{
    AllocationId, BarId, CommodityId, EventSeq, ExcessEntryId, LegalEntityId, PartyId, Qty,
    TradeId, Version,
};

// ---- fixtures -------------------------------------------------------------------------------

pub const SILVER: CommodityId = CommodityId::new(1);
pub const GOLD: CommodityId = CommodityId::new(2);
/// Silver package: 30 kg at 1e-4 kg.
pub const SILVER_PACKAGE: Qty = Qty::from_e4(300_000);
/// Gold package: 1000 g at 1e-4 g.
pub const GOLD_PACKAGE: Qty = Qty::from_e4(10_000_000);
pub const RUN_DATE: IstDate = IstDate {
    year: 2026,
    month: 11,
    day: 28,
};
pub const NOW: UtcTime = UtcTime::from_unix_micros(1_795_000_000_000_000);

pub fn run(peti: u32) -> AllotRun {
    AllotRun::new(RUN_DATE, PartyId::new(7), peti)
}

pub fn ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919800000001");
    ctx.msg_id = Some("wamid.1".to_owned());
    ctx
}

pub fn trade(id: i64, legal_entity: i64) -> SolveTrade {
    SolveTrade::new(
        TradeId::new(id),
        Side::Sell,
        LegalEntityId::new(legal_entity),
        RUN_DATE,
        1,
        Qty::from_e4(600_000),
        PriceState::OpenPriced,
    )
}

/// Snapshot builder: free bars `(id, weight, commodity, package)`, trades, pins. Each bar's
/// `commodity_package_qty` is `Some(package)`; see `with_commodity_package` to override it.
pub fn snapshot(
    trades: &[SolveTrade],
    bars: &[(i64, i64, CommodityId, Qty)],
    pins: &[(i64, i64, CommodityId, Qty)],
) -> RunSnapshot {
    let mut input = SolveInput::default();
    input.trades = trades.to_vec();
    input.bars = bars
        .iter()
        .map(|&(id, w, _, _)| SolveBar::new(BarId::new(id), Qty::from_e4(w)))
        .collect();
    let mut metas: Vec<BarMeta> = Vec::new();
    for &(id, _, commodity_id, package_qty) in bars {
        metas.push(BarMeta {
            bar_id: BarId::new(id),
            commodity_id,
            package_qty,
            commodity_package_qty: Some(package_qty),
        });
    }
    for &(bar, trade, commodity_id, package_qty) in pins {
        input
            .pins
            .push(PlanLine::new(BarId::new(bar), TradeId::new(trade), true));
        metas.push(BarMeta {
            bar_id: BarId::new(bar),
            commodity_id,
            package_qty,
            commodity_package_qty: Some(package_qty),
        });
    }
    RunSnapshot {
        input,
        bars: metas,
        trades: trades
            .iter()
            .map(|t| TradeVersion {
                trade_id: t.id,
                version: Version::new(3),
            })
            .collect(),
        bar_cap: None,
        not_due_until: None,
    }
}

/// Sets every bar's `commodity_package_qty` to `stamp`, as if `commodity.package_qty` read so.
pub fn with_commodity_package(mut snap: RunSnapshot, stamp: Option<Qty>) -> RunSnapshot {
    for meta in &mut snap.bars {
        meta.commodity_package_qty = stamp;
    }
    snap
}

/// Silver GC-04a: bars 30.0351 and 30.0422 kg on trade 11 (legal co 501).
pub fn silver_snapshot() -> RunSnapshot {
    snapshot(
        &[trade(11, 501)],
        &[
            (101, 300_351, SILVER, SILVER_PACKAGE),
            (102, 300_422, SILVER, SILVER_PACKAGE),
        ],
        &[],
    )
}

pub fn silver_plan() -> Plan {
    plan(&[(101, 11, false), (102, 11, false)])
}

/// Gold: bars 1000.0150 g and 999.9875 g on trade 21 (legal co 502).
pub fn gold_snapshot() -> RunSnapshot {
    snapshot(
        &[trade(21, 502)],
        &[
            (201, 10_000_150, GOLD, GOLD_PACKAGE),
            (202, 9_999_875, GOLD, GOLD_PACKAGE),
        ],
        &[],
    )
}

pub fn gold_plan() -> Plan {
    plan(&[(202, 21, false), (201, 21, false)])
}

pub fn plan(lines: &[(i64, i64, bool)]) -> Plan {
    let mut plan = Plan::default();
    plan.lines = lines
        .iter()
        .map(|&(b, t, p)| PlanLine::new(BarId::new(b), TradeId::new(t), p))
        .collect();
    plan
}

pub fn err(code: ErrorCode) -> Error {
    Error::new(code, "injected")
}

pub fn first_field(e: &Error) -> Option<&str> {
    e.fields.first().map(|f| f.path.as_ref())
}

// ---- simple ports -----------------------------------------------------------------------------

/// Engine that returns a fixed result and counts calls.
pub struct FixedEngine {
    pub result: Result<Plan, SolveErr>,
    pub calls: Arc<Mutex<Calls>>,
}

impl AllocEngine for FixedEngine {
    fn solve(&self, _input: &SolveInput) -> Result<Plan, SolveErr> {
        lock(&self.calls).solve += 1;
        self.result.clone()
    }
}

/// Clock fixed at `NOW`.
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        NOW
    }
    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(NOW)
    }
    fn monotonic(&self) -> Mono {
        Mono::from_duration(std::time::Duration::ZERO)
    }
    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(async {})
    }
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ---- fake database ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Committed,
    Reversed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocRow {
    pub id: AllocationId,
    pub bar_id: BarId,
    pub trade_id: TradeId,
    pub state: RowState,
    pub pinned: bool,
    pub delivery_date: IstDate,
    pub package_qty: Option<Qty>,
}

/// Rows a COMMIT made visible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Committed {
    pub allocations: Vec<AllocRow>,
    pub excess: Vec<ExcessEntryIn>,
    pub events: Vec<NewEvent>,
}

impl Committed {
    pub fn live(&self, bar: i64) -> usize {
        self.allocations
            .iter()
            .filter(|a| a.bar_id == BarId::new(bar) && a.state != RowState::Reversed)
            .count()
    }
}

#[derive(Default)]
struct World {
    committed: Committed,
    versions: Vec<(TradeId, Version)>,
    /// Bars with a live row pending in an open txn: `(bar, tx id)`.
    held: Vec<(BarId, u64)>,
    next_id: i64,
    next_tx: u64,
}

#[derive(Default)]
struct Pending {
    tx_id: u64,
    allocations: Vec<AllocRow>,
    excess: Vec<ExcessEntryIn>,
    events: Vec<NewEvent>,
}

/// Calls each fake port saw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calls {
    pub snapshot: u32,
    pub solve: u32,
    pub tx: u32,
    pub save: u32,
    pub post: u32,
    pub append: u32,
    pub commit: u32,
}

/// Errors to inject at each port.
#[derive(Clone, Default)]
pub struct Faults {
    pub snapshot: Option<Error>,
    pub tx: Option<Error>,
    pub post: Option<Error>,
    pub append: Option<Error>,
    pub commit: Option<Error>,
}

/// Shared committed state; every `Conn` from it sees the same rows and index.
#[derive(Clone, Default)]
pub struct FakeDb {
    world: Arc<Mutex<World>>,
}

impl FakeDb {
    pub fn new(snapshot: &RunSnapshot) -> FakeDb {
        let db = FakeDb::default();
        lock(&db.world).versions = snapshot
            .trades
            .iter()
            .map(|t| (t.trade_id, t.version))
            .collect();
        lock(&db.world).next_id = 1000;
        db
    }

    /// Seeds a committed allocation row.
    pub fn seed(&self, bar: i64, trade: i64, state: RowState) {
        let mut w = lock(&self.world);
        w.next_id += 1;
        let id = AllocationId::new(w.next_id);
        w.committed.allocations.push(AllocRow {
            id,
            bar_id: BarId::new(bar),
            trade_id: TradeId::new(trade),
            state,
            pinned: false,
            delivery_date: RUN_DATE,
            package_qty: None,
        });
    }

    pub fn set_version(&self, trade: i64, version: i32) {
        for v in lock(&self.world).versions.iter_mut() {
            if v.0 == TradeId::new(trade) {
                v.1 = Version::new(version);
            }
        }
    }

    pub fn committed(&self) -> Committed {
        lock(&self.world).committed.clone()
    }

    pub fn held(&self) -> usize {
        lock(&self.world).held.len()
    }

    /// One connection: store, `Db`, `ExcessLedger` and `Ledger` sharing one pending buffer.
    pub fn conn(&self, snapshot: RunSnapshot) -> Conn {
        Conn {
            world: self.world.clone(),
            pending: Arc::new(Mutex::new(None)),
            calls: Arc::new(Mutex::new(Calls::default())),
            faults: Faults::default(),
            snapshot,
            barrier: None,
        }
    }
}

#[derive(Clone)]
pub struct Conn {
    world: Arc<Mutex<World>>,
    pending: Arc<Mutex<Option<Pending>>>,
    pub calls: Arc<Mutex<Calls>>,
    pub faults: Faults,
    pub snapshot: RunSnapshot,
    pub barrier: Option<Arc<Barrier>>,
}

impl Conn {
    pub fn calls(&self) -> Calls {
        *lock(&self.calls)
    }

    /// A `Committer` over this connection and an engine returning `result`.
    pub fn committer(&self, result: Result<Plan, SolveErr>) -> Committer<Conn> {
        Committer::new(
            self.clone(),
            Arc::new(self.clone()),
            Arc::new(FixedEngine {
                result,
                calls: self.calls.clone(),
            }),
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(FixedClock),
        )
    }

    fn no_tx() -> Error {
        Error::new(ErrorCode::Internal, "fake: no open txn")
    }
}

/// Txn handle: pending writes apply on `commit`, vanish on drop.
struct FakeTx {
    world: Arc<Mutex<World>>,
    pending: Arc<Mutex<Option<Pending>>>,
    calls: Arc<Mutex<Calls>>,
    fault: Option<Error>,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        lock(&self.calls).commit += 1;
        if let Some(e) = self.fault.clone() {
            return Err(e);
        }
        let mut w = lock(&self.world);
        if let Some(p) = lock(&self.pending).take() {
            w.held.retain(|h| h.1 != p.tx_id);
            w.committed.allocations.extend(p.allocations);
            w.committed.excess.extend(p.excess);
            w.committed.events.extend(p.events);
        }
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        let mut w = lock(&self.world);
        if let Some(p) = lock(&self.pending).take() {
            w.held.retain(|h| h.1 != p.tx_id);
        }
    }
}

#[async_trait]
impl Db for Conn {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        lock(&self.calls).tx += 1;
        if let Some(e) = self.faults.tx.clone() {
            return Err(e);
        }
        let mut w = lock(&self.world);
        w.next_tx += 1;
        *lock(&self.pending) = Some(Pending {
            tx_id: w.next_tx,
            ..Pending::default()
        });
        Ok(Box::new(FakeTx {
            world: self.world.clone(),
            pending: self.pending.clone(),
            calls: self.calls.clone(),
            fault: self.faults.commit.clone(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl CommitStore for Conn {
    async fn snapshot(&self, _run: &AllotRun) -> Result<RunSnapshot, Error> {
        lock(&self.calls).snapshot += 1;
        if let Some(e) = self.faults.snapshot.clone() {
            return Err(e);
        }
        if let Some(b) = &self.barrier {
            b.wait();
        }
        Ok(self.snapshot.clone())
    }

    async fn save(
        &self,
        _tx: &mut Box<dyn Tx>,
        rows: &[NewAllocation],
    ) -> Result<Vec<SavedAllocation>, Error> {
        lock(&self.calls).save += 1;
        let mut w = lock(&self.world);
        let mut pending = lock(&self.pending);
        let p = pending.as_mut().ok_or_else(Conn::no_tx)?;
        for r in rows {
            let current = w.versions.iter().find(|v| v.0 == r.trade_id).map(|v| v.1);
            if current != Some(r.trade_version) {
                return Err(Error::new(ErrorCode::VersionStale, "trade version changed"));
            }
            // allocation_bar_live_uq: one non-REVERSED row per bar, committed or in an open txn.
            let committed = w
                .committed
                .allocations
                .iter()
                .any(|a| a.bar_id == r.bar_id && a.state != RowState::Reversed);
            let held = w.held.iter().any(|h| h.0 == r.bar_id);
            if committed || held {
                return Err(Error::new(
                    ErrorCode::BarAllocated,
                    "23505 on allocation_bar_live_uq",
                ));
            }
        }
        let mut saved = Vec::new();
        for r in rows {
            w.next_id += 1;
            let id = AllocationId::new(w.next_id);
            w.held.push((r.bar_id, p.tx_id));
            p.allocations.push(AllocRow {
                id,
                bar_id: r.bar_id,
                trade_id: r.trade_id,
                state: RowState::Committed,
                pinned: r.pinned,
                delivery_date: r.delivery_date,
                package_qty: r.package_qty,
            });
            saved.push(SavedAllocation {
                alloc_id: id,
                bar_id: r.bar_id,
            });
        }
        Ok(saved)
    }
}

#[async_trait]
impl ExcessLedger for Conn {
    async fn post(
        &self,
        _tx: &mut Box<dyn Tx>,
        entry: ExcessEntryIn,
    ) -> Result<ExcessEntryId, Error> {
        lock(&self.calls).post += 1;
        if let Some(e) = self.faults.post.clone() {
            return Err(e);
        }
        let mut pending = lock(&self.pending);
        let p = pending.as_mut().ok_or_else(Conn::no_tx)?;
        p.excess.push(entry);
        Ok(ExcessEntryId::new(
            i64::try_from(p.excess.len()).unwrap_or(0),
        ))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: ExcessEntryId,
    ) -> Result<ExcessEntryId, Error> {
        Err(Error::new(ErrorCode::Internal, "fake: reverse not used"))
    }
}

#[async_trait]
impl Ledger for Conn {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        lock(&self.calls).append += 1;
        if let Some(e) = self.faults.append.clone() {
            return Err(e);
        }
        let mut pending = lock(&self.pending);
        let p = pending.as_mut().ok_or_else(Conn::no_tx)?;
        p.events.push(event);
        Ok(EventSeq::new(1))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "fake: reverse not used"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "fake: verify_chain not used",
        ))
    }
}

// ---- mocked store -------------------------------------------------------------------------

mockall::mock! {
    pub Store {}

    #[async_trait]
    impl CommitStore for Store {
        async fn snapshot(&self, run: &AllotRun) -> Result<RunSnapshot, Error>;
        async fn save(
            &self,
            tx: &mut Box<dyn Tx>,
            rows: &[NewAllocation],
        ) -> Result<Vec<SavedAllocation>, Error>;
    }
}
