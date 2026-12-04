//! Lock-aware in-memory store for the F9 race suite (04-lld/05-delta-v027-txn.md §1-§5).
//!
//! - Row locks: `FOR UPDATE` (and any UPDATE) is exclusive, `FOR SHARE` is shared; a conflicting
//!   request blocks the calling thread until the holder commits or rolls back.
//! - Writes go straight to the tables with an undo entry; rollback (drop without `commit`) replays
//!   the undo log, so it discards every write of the txn. Only `trade_get` (the unlocked read before
//!   BEGIN) sees the committed row while another txn has a pending trade write; every race here
//!   orders its other reads with locks or pauses.
//! - CAS updates return the row count; the partial `note_settlement_issued_uq` (`UNIQUE
//!   (settlement_id) WHERE status = 'ISSUED'`) and `settlement.ask_id` UNIQUE raise SQLSTATE 23505.
//! - Every lock acquisition is recorded per txn, in order, as a U2.27 `LockStep`.
//! - Each thread names its actor; a test pauses an actor at a named operation to force an
//!   interleaving, and waits until an actor is blocked on a lock.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, NumberRef, SeriesRow};
use toolaah_notes::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, CutAsk, Cutter, DeliveryPost, Head, LockKind,
    LockStep, SettleStore, TradeRow,
};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, Note, NoteFilter, NoteId, NoteKind, NoteStatus,
    Setting, Settings, Settlement, SettlementId, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version};

/// SQLSTATE `unique_violation`.
pub const SQLSTATE_UNIQUE: &str = "23505";
/// How long a blocked thread or a test wait may last before the run is called stuck.
const STUCK: Duration = Duration::from_secs(20);

pub const TRADE: TradeId = TradeId::new(100);
pub const ALLOCS: [i64; 2] = [201, 202];
pub const Q_SERIES: i64 = 301;
pub const ASK: AskId = AskId::new(700);

/// Kilograms as 1e-4 qty.
pub const fn kg(n: i64) -> Qty {
    Qty::from_e4(n * 10_000)
}

/// Rupees per kg as paise per kg.
pub const fn rs(n: i64) -> Money {
    Money::from_paise(n * 100)
}

/// GC-16: sell net 153752 (booked MCX + sell premium).
pub const SELL_NET: Money = rs(153_752);
/// GC-16 sq-off MCX 152000; with the confirmed premium 739 the buyback net is 152739.
pub const SQOFF_MCX: Money = rs(152_000);
pub const PREM_739: &str = "73900";

/// Runs a future to completion; the store blocks the thread instead of returning `Pending`.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

thread_local! {
    static ACTOR: Cell<&'static str> = const { Cell::new("main") };
    static CURRENT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Names the calling thread's actor; its txns and pauses carry the name.
pub fn actor(name: &'static str) {
    ACTOR.with(|a| a.set(name));
}

fn me() -> &'static str {
    ACTOR.with(Cell::get)
}

fn current() -> u64 {
    CURRENT
        .with(Cell::get)
        .unwrap_or_else(|| panic!("{}: store call outside a txn", me()))
}

/// `allocation.state`, the three values the races use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocState {
    Committed,
    Released,
    Reversed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alloc {
    pub id: i64,
    pub state: AllocState,
    /// `bar.weight`, 1e-4.
    pub weight: Qty,
}

#[derive(Clone, Debug)]
pub struct AskRec {
    pub id: AskId,
    pub state: AskState,
    pub q_no: String,
    pub cut: CutAsk,
}

#[derive(Clone, Debug)]
pub struct SeriesRec {
    pub id: i64,
    /// `None` is the Q series of asks.
    pub key: Option<(IssuerId, NoteKind, String)>,
    pub next_no: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumRec {
    pub id: i64,
    pub number: NumberRef,
    pub note_id: NoteId,
    pub burned: bool,
}

#[derive(Clone, Debug)]
pub struct ClaimRec {
    pub id: i64,
    pub key: String,
    pub row: ClaimRow,
}

/// The rows the races touch.
#[derive(Clone, Debug)]
pub struct Tables {
    pub trade: TradeRow,
    pub allocs: Vec<Alloc>,
    pub claims: Vec<ClaimRec>,
    pub asks: Vec<AskRec>,
    pub series: Vec<SeriesRec>,
    pub settlements: Vec<Settlement>,
    pub notes: Vec<NoteRecord>,
    pub numbers: Vec<NumRec>,
    pub events: Vec<ChainedEvent>,
    pub outbox: Vec<DeliveryPost>,
    pub head: Head,
    next_id: i64,
}

impl Tables {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }

    /// `trade_delivery_v.delivered_qty`: the weight of delivered rows.
    pub fn delivered(&self) -> Qty {
        let e4 = self
            .allocs
            .iter()
            .filter(|a| a.state == AllocState::Released)
            .map(|a| a.weight.e4())
            .sum();
        Qty::from_e4(e4)
    }

    /// ISSUED notes of one settlement.
    pub fn issued_for(&self, s: SettlementId) -> usize {
        self.notes
            .iter()
            .filter(|r| r.note.settlement_id == Some(s) && r.note.status == NoteStatus::Issued)
            .count()
    }

    fn max_issued(&self) -> usize {
        self.settlements
            .iter()
            .map(|s| self.issued_for(s.id))
            .max()
            .unwrap_or(0)
    }

    pub fn ask(&self, id: AskId) -> Option<&AskRec> {
        self.asks.iter().find(|a| a.id == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Committed,
    RolledBack,
}

/// One write statement that changed a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub table: &'static str,
    pub what: String,
}

type Undo = Box<dyn FnOnce(&mut Tables) + Send>;

/// One txn: its actor, lock steps, writes and outcome.
pub struct TxLog {
    pub id: u64,
    pub actor: &'static str,
    pub steps: Vec<LockStep>,
    pub writes: Vec<Write>,
    pub outcome: Outcome,
    /// The row this txn is blocked on.
    pub waiting: Option<(&'static str, i64)>,
    undo: Vec<Undo>,
}

/// A copy of a [`TxLog`] without the undo log.
#[derive(Clone, Debug)]
pub struct TxView {
    pub id: u64,
    pub actor: &'static str,
    pub steps: Vec<LockStep>,
    pub writes: Vec<Write>,
    pub outcome: Outcome,
}

#[derive(Default)]
struct Held {
    excl: Option<u64>,
    shared: Vec<u64>,
}

struct PauseSpec {
    id: u64,
    actor: &'static str,
    op: &'static str,
    arrived: bool,
    released: bool,
}

struct State {
    t: Tables,
    locks: HashMap<(&'static str, i64), Held>,
    txns: BTreeMap<u64, TxLog>,
    pauses: Vec<PauseSpec>,
    next_tx: u64,
    /// The txn with a pending trade write, and the committed row it replaced.
    trade_writer: Option<(u64, TradeRow)>,
    /// Every 23505 raised: (actor, detail).
    violations: Vec<(&'static str, String)>,
    /// Most ISSUED notes ever seen at once for one settlement.
    max_issued_seen: usize,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
}

/// The store: implements U2.27 `SettleStore` and `Cutter`, U2.26 `NoteStore`, and the M18 fence
/// statements (U2.30 `FenceStore` shape) the handover script uses.
#[derive(Clone)]
pub struct Store {
    sh: Arc<Shared>,
}

fn guard(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    /// Trade 100 at version 3, 60 kg open, two COMMITTED 30 kg allocation rows; Q series at 12.
    pub fn new() -> Store {
        let t = Tables {
            trade: TradeRow {
                version: Version::new(3),
                qty: kg(60),
                party: PartyId::new(9),
                booking_serial: 42,
                sell_net: SELL_NET,
            },
            allocs: ALLOCS
                .iter()
                .map(|&id| Alloc {
                    id,
                    state: AllocState::Committed,
                    weight: kg(30),
                })
                .collect(),
            claims: Vec::new(),
            asks: Vec::new(),
            series: vec![SeriesRec {
                id: Q_SERIES,
                key: None,
                next_no: 12,
            }],
            settlements: Vec::new(),
            notes: Vec::new(),
            numbers: Vec::new(),
            events: Vec::new(),
            outbox: Vec::new(),
            head: Head {
                seq: EventSeq::new(0),
                hash: [0; 32],
            },
            next_id: 1000,
        };
        Store {
            sh: Arc::new(Shared {
                st: Mutex::new(State {
                    t,
                    locks: HashMap::new(),
                    txns: BTreeMap::new(),
                    pauses: Vec::new(),
                    next_tx: 0,
                    trade_writer: None,
                    violations: Vec::new(),
                    max_issued_seen: 0,
                }),
                cv: Condvar::new(),
            }),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        guard(&self.sh.st)
    }

    fn wait<'a>(&'a self, st: MutexGuard<'a, State>, why: &str) -> MutexGuard<'a, State> {
        let (st, timeout) = self
            .sh
            .cv
            .wait_timeout(st, STUCK)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(!timeout.timed_out(), "{}: stuck {why}", me());
        st
    }

    // ------------------------------------------------------------ seeding and reads for tests

    pub fn set_trade_version(&self, v: i32) {
        self.st().t.trade.version = Version::new(v);
    }

    pub fn put_claim(&self, key: &str, attempt_id: i32) {
        let mut st = self.st();
        let id = st.t.id();
        st.t.claims.push(ClaimRec {
            id,
            key: key.to_owned(),
            row: ClaimRow {
                attempt_id,
                state: ClaimState::InProgress,
            },
        });
    }

    pub fn put_ask(&self, id: AskId, cut: CutAsk) {
        self.st().t.asks.push(AskRec {
            id,
            state: AskState::Open,
            q_no: "Q-011".to_owned(),
            cut,
        });
    }

    /// A copy of the tables as they are now.
    pub fn tables(&self) -> Tables {
        self.st().t.clone()
    }

    /// Every txn so far, in start order.
    pub fn txns(&self) -> Vec<TxView> {
        self.st()
            .txns
            .values()
            .map(|l| TxView {
                id: l.id,
                actor: l.actor,
                steps: l.steps.clone(),
                writes: l.writes.clone(),
                outcome: l.outcome,
            })
            .collect()
    }

    /// The txns of one actor.
    pub fn txns_of(&self, actor: &str) -> Vec<TxView> {
        self.txns()
            .into_iter()
            .filter(|t| t.actor == actor)
            .collect()
    }

    /// Writes of committed txns, in txn order, from txn number `from` on.
    pub fn committed_writes_since(&self, from: u64) -> Vec<(&'static str, Write)> {
        self.txns()
            .into_iter()
            .filter(|t| t.id >= from && t.outcome == Outcome::Committed)
            .flat_map(|t| t.writes.into_iter().map(move |w| (t.actor, w)))
            .collect()
    }

    /// The number the next txn will get (a mark for [`Store::committed_writes_since`]).
    pub fn next_tx(&self) -> u64 {
        self.st().next_tx + 1
    }

    pub fn violations(&self) -> Vec<(&'static str, String)> {
        self.st().violations.clone()
    }

    pub fn max_issued_seen(&self) -> usize {
        self.st().max_issued_seen
    }

    // ------------------------------------------------------------ forced interleavings

    /// Stops `actor` when it next reaches `op` (a store method name, or `commit`) until released.
    pub fn pause(&self, actor: &'static str, op: &'static str) -> Pause {
        let mut st = self.st();
        let id = st.pauses.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        st.pauses.push(PauseSpec {
            id,
            actor,
            op,
            arrived: false,
            released: false,
        });
        Pause {
            store: self.clone(),
            id,
        }
    }

    fn hook(&self, op: &'static str) {
        let who = me();
        let mut st = self.st();
        let Some(id) = st
            .pauses
            .iter()
            .find(|p| p.actor == who && p.op == op && !p.arrived)
            .map(|p| p.id)
        else {
            return;
        };
        if let Some(p) = st.pauses.iter_mut().find(|p| p.id == id) {
            p.arrived = true;
        }
        self.sh.cv.notify_all();
        while !st.pauses.iter().any(|p| p.id == id && p.released) {
            st = self.wait(st, op);
        }
        st.pauses.retain(|p| p.id != id);
    }

    /// Waits until `actor`'s open txn is blocked on a row of `table`.
    pub fn wait_blocked(&self, actor: &str, table: &str) {
        let mut st = self.st();
        loop {
            let blocked = st.txns.values().any(|l| {
                l.actor == actor
                    && l.outcome == Outcome::Open
                    && l.waiting.is_some_and(|(t, _)| t == table)
            });
            if blocked {
                return;
            }
            st = self.wait(st, "waiting for a blocked actor");
        }
    }

    // ------------------------------------------------------------ txns and locks

    fn begin(&self) -> u64 {
        let mut st = self.st();
        st.next_tx += 1;
        let id = st.next_tx;
        st.txns.insert(
            id,
            TxLog {
                id,
                actor: me(),
                steps: Vec::new(),
                writes: Vec::new(),
                outcome: Outcome::Open,
                waiting: None,
                undo: Vec::new(),
            },
        );
        CURRENT.with(|c| c.set(Some(id)));
        id
    }

    fn finish(&self, tx: u64, commit: bool) {
        let mut st = self.st();
        let undo = st
            .txns
            .get_mut(&tx)
            .map(|l| {
                l.outcome = if commit {
                    Outcome::Committed
                } else {
                    Outcome::RolledBack
                };
                std::mem::take(&mut l.undo)
            })
            .unwrap_or_default();
        if !commit {
            for u in undo.into_iter().rev() {
                u(&mut st.t);
            }
        }
        if st.trade_writer.as_ref().is_some_and(|(w, _)| *w == tx) {
            st.trade_writer = None;
        }
        for held in st.locks.values_mut() {
            if held.excl == Some(tx) {
                held.excl = None;
            }
            held.shared.retain(|h| *h != tx);
        }
        CURRENT.with(|c| {
            if c.get() == Some(tx) {
                c.set(None);
            }
        });
        self.sh.cv.notify_all();
    }

    /// Takes a row lock for the current txn, blocking while another txn holds a conflicting one,
    /// and records the step.
    fn acquire<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        table: &'static str,
        id: i64,
        kind: LockKind,
    ) -> MutexGuard<'a, State> {
        let tx = current();
        let shared = kind == LockKind::Share;
        loop {
            let held = st.locks.entry((table, id)).or_default();
            let free = match held.excl {
                Some(h) => h == tx,
                None => shared || held.shared.iter().all(|h| *h == tx),
            };
            if free {
                if shared {
                    if held.excl != Some(tx) && !held.shared.contains(&tx) {
                        held.shared.push(tx);
                    }
                } else {
                    held.excl = Some(tx);
                }
                break;
            }
            if let Some(l) = st.txns.get_mut(&tx) {
                l.waiting = Some((table, id));
            }
            self.sh.cv.notify_all();
            st = self.wait(st, &format!("on {table} {id}"));
        }
        if let Some(l) = st.txns.get_mut(&tx) {
            l.waiting = None;
            l.steps.push(LockStep::new(table, id, kind));
        }
        st
    }

    /// Records a write of the current txn with its undo entry.
    fn wrote(st: &mut State, table: &'static str, what: String, undo: Undo) {
        let tx = current();
        if let Some(l) = st.txns.get_mut(&tx) {
            l.writes.push(Write { table, what });
            l.undo.push(undo);
        }
        let now = st.t.max_issued();
        st.max_issued_seen = st.max_issued_seen.max(now);
    }

    /// Blocks while another open txn holds `table`/`id` exclusively (a uniqueness check waits on an
    /// uncommitted conflicting row, as Postgres does).
    fn wait_row<'a>(
        &'a self,
        mut st: MutexGuard<'a, State>,
        table: &'static str,
        id: i64,
    ) -> MutexGuard<'a, State> {
        let tx = current();
        while st
            .locks
            .get(&(table, id))
            .and_then(|h| h.excl)
            .is_some_and(|h| h != tx)
        {
            if let Some(l) = st.txns.get_mut(&tx) {
                l.waiting = Some((table, id));
            }
            self.sh.cv.notify_all();
            st = self.wait(st, &format!("on unique {table} {id}"));
        }
        if let Some(l) = st.txns.get_mut(&tx) {
            l.waiting = None;
        }
        st
    }

    fn unique_violation(st: &mut State, constraint: &str, key: String) -> Error {
        let detail = format!(
            "SQLSTATE {SQLSTATE_UNIQUE}: duplicate key value violates unique constraint \"{constraint}\" ({key})"
        );
        st.violations.push((me(), detail.clone()));
        Error::new(ErrorCode::Internal, detail)
    }

    fn set_trade(st: &mut State, next: TradeRow, what: String) {
        let tx = current();
        let before = st.t.trade.clone();
        if st.trade_writer.is_none() {
            st.trade_writer = Some((tx, before.clone()));
        }
        st.t.trade = next;
        Store::wrote(st, "trade", what, Box::new(move |t| t.trade = before));
    }

    // ------------------------------------------------------------ M18 fence statements (U2.30)

    /// `SELECT id FROM trade WHERE id = $1 FOR SHARE`.
    pub fn trade_share(&self, _tx: &mut Box<dyn Tx>, trade: TradeId) {
        self.hook("trade_share");
        let st = self.st();
        drop(self.acquire(st, "trade", trade.get(), LockKind::Share));
    }

    /// `allocation FOR UPDATE ORDER BY id` and, in the same statement, `trade.version`, the
    /// delivered qty and every row's state.
    pub fn allocations_lock_recheck(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> (Version, Qty, Vec<Alloc>) {
        self.hook("allocations_lock_recheck");
        let mut st = self.st();
        let mut ids: Vec<i64> = st.t.allocs.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        for id in ids {
            st = self.acquire(st, "allocation", id, LockKind::ForUpdate);
        }
        (st.t.trade.version, st.t.delivered(), st.t.allocs.clone())
    }

    /// The handover write: one allocation row -> RELEASED (the trade row is not written).
    pub fn allocation_release(&self, _tx: &mut Box<dyn Tx>, id: i64) -> u64 {
        self.hook("allocation_release");
        let st = self.st();
        let mut st = self.acquire(st, "allocation", id, LockKind::Update);
        let Some(i) = st.t.allocs.iter().position(|a| a.id == id) else {
            return 0;
        };
        let before = st.t.allocs[i];
        if before.state != AllocState::Committed {
            return 0;
        }
        st.t.allocs[i].state = AllocState::Released;
        Store::wrote(
            &mut st,
            "allocation",
            format!("{id} RELEASED"),
            Box::new(move |t| {
                if let Some(a) = t.allocs.iter_mut().find(|a| a.id == id) {
                    *a = before;
                }
            }),
        );
        1
    }

    /// Unlocked read of what a handover saw before its txn (version, delivered, rows).
    pub fn fence_read(&self) -> (Version, Qty, Vec<Alloc>) {
        let st = self.st();
        (st.t.trade.version, st.t.delivered(), st.t.allocs.clone())
    }
}

/// A forced stop of one actor at one operation.
pub struct Pause {
    store: Store,
    id: u64,
}

impl Pause {
    /// Waits until the actor has reached the operation and stopped.
    pub fn arrived(&self) {
        let mut st = self.store.st();
        while !st.pauses.iter().any(|p| p.id == self.id && p.arrived) {
            st = self.store.wait(st, "waiting for a paused actor");
        }
    }

    /// Lets the actor go on.
    pub fn release(self) {
        let mut st = self.store.st();
        if let Some(p) = st.pauses.iter_mut().find(|p| p.id == self.id) {
            p.released = true;
        }
        self.store.sh.cv.notify_all();
    }
}

// ---------------------------------------------------------------- Tx and Db

/// Commits on `commit`; dropped without it, rolls back.
pub struct FakeTx {
    store: Store,
    id: u64,
    done: bool,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(mut self: Box<Self>) -> Result<(), Error> {
        self.store.hook("commit");
        self.done = true;
        self.store.finish(self.id, true);
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        if !self.done {
            self.store.finish(self.id, false);
        }
    }
}

pub struct FakeDb {
    pub store: Store,
}

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let id = self.store.begin();
        Ok(Box::new(FakeTx {
            store: self.store.clone(),
            id,
            done: false,
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// `default_issuer` = 1; nothing else; writes refused.
pub struct FakeSettings;

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match key {
            "default_issuer" => Ok(Setting::new(key, Version::INITIAL, "1")),
            _ => Err(Error::new(ErrorCode::NotFound, "no such setting")),
        }
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "no setting writes"))
    }
}

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;

pub struct TestClock;

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(NOV_10)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

// ---------------------------------------------------------------- U2.27 SettleStore

impl SettleStore for Store {
    async fn ask_get(&self, ask: AskId) -> Result<Option<CutAsk>, Error> {
        self.hook("ask_get");
        Ok(self.st().t.ask(ask).map(|a| a.cut.clone()))
    }

    /// Unlocked: a pending trade write of another txn is not visible.
    async fn trade_get(&self, _trade: TradeId) -> Result<Option<TradeRow>, Error> {
        self.hook("trade_get");
        let st = self.st();
        let mine = CURRENT.with(Cell::get);
        Ok(Some(match &st.trade_writer {
            Some((w, before)) if Some(*w) != mine => before.clone(),
            _ => st.t.trade.clone(),
        }))
    }

    async fn settlement_get(&self, id: SettlementId) -> Result<Option<Settlement>, Error> {
        Ok(self.st().t.settlements.iter().find(|s| s.id == id).cloned())
    }

    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error> {
        Ok(self.st().t.settlements.clone())
    }

    async fn claim_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        key: &str,
    ) -> Result<Option<ClaimRow>, Error> {
        self.hook("claim_lock");
        let st = self.st();
        let Some(id) = st.t.claims.iter().find(|c| c.key == key).map(|c| c.id) else {
            return Ok(None);
        };
        let st = self.acquire(st, "msg_claim", id, LockKind::ForUpdate);
        Ok(st.t.claims.iter().find(|c| c.id == id).map(|c| c.row))
    }

    async fn trade_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        self.hook("trade_lock");
        let st = self.st();
        let st = self.acquire(st, "trade", trade.get(), LockKind::ForUpdate);
        Ok(Some(st.t.trade.clone()))
    }

    async fn stored(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<(Settlement, Option<Note>)>, Error> {
        self.hook("stored");
        let st = self.st();
        Ok(st.t.settlements.iter().find(|s| s.ask_id == ask).map(|s| {
            let note = st
                .t
                .notes
                .iter()
                .find(|r| r.note.settlement_id == Some(s.id) && r.note.status == NoteStatus::Issued)
                .map(|r| r.note.clone());
            (s.clone(), note)
        }))
    }

    async fn ask_state(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<AskState>, Error> {
        self.hook("ask_state");
        Ok(self.st().t.ask(ask).map(|a| a.state))
    }

    async fn settlement_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        settlement: &Settlement,
    ) -> Result<SettlementId, Error> {
        self.hook("settlement_insert");
        let mut st = self.st();
        if let Some(other) =
            st.t.settlements
                .iter()
                .find(|s| s.ask_id == settlement.ask_id)
                .map(|s| s.id.get())
        {
            st = self.wait_row(st, "settlement", other);
            if st
                .t
                .settlements
                .iter()
                .any(|s| s.ask_id == settlement.ask_id)
            {
                let key = format!("ask_id={}", settlement.ask_id.get());
                return Err(Store::unique_violation(
                    &mut st,
                    "settlement_ask_id_key",
                    key,
                ));
            }
        }
        let id = st.t.id();
        let mut st = self.acquire(st, "settlement", id, LockKind::Insert);
        let mut row = settlement.clone();
        row.id = SettlementId::new(id);
        st.t.settlements.push(row);
        Store::wrote(
            &mut st,
            "settlement",
            format!("{id} ask {}", settlement.ask_id.get()),
            Box::new(move |t| t.settlements.retain(|s| s.id.get() != id)),
        );
        Ok(SettlementId::new(id))
    }

    async fn ask_answer(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        self.hook("ask_answer");
        Ok(self.ask_cas(ask, AskState::Answered))
    }

    async fn claim_done(
        &self,
        _tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        settlement: SettlementId,
    ) -> Result<u64, Error> {
        self.hook("claim_done");
        let st = self.st();
        let Some(id) = st.t.claims.iter().find(|c| c.key == key).map(|c| c.id) else {
            return Ok(0);
        };
        let mut st = self.acquire(st, "msg_claim", id, LockKind::Update);
        let Some(i) = st.t.claims.iter().position(|c| c.id == id) else {
            return Ok(0);
        };
        let before = st.t.claims[i].row;
        if before.attempt_id != attempt_id || before.state != ClaimState::InProgress {
            return Ok(0);
        }
        st.t.claims[i].row.state = ClaimState::Done;
        Store::wrote(
            &mut st,
            "msg_claim",
            format!("{key} DONE settlement {}", settlement.get()),
            Box::new(move |t| {
                if let Some(c) = t.claims.iter_mut().find(|c| c.id == id) {
                    c.row = before;
                }
            }),
        );
        Ok(1)
    }

    async fn head_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<Head, Error> {
        self.hook("head_lock");
        let st = self.st();
        let st = self.acquire(st, "ledger_head", 1, LockKind::ForUpdate);
        Ok(st.t.head)
    }

    /// RT2: events, head and the outbox row in one statement. Like U2.27's `lock_order.rs`, no
    /// lock step: `event` is not in the lock list and the outbox insert takes no ordering lock.
    async fn head_write(
        &self,
        _tx: &mut Box<dyn Tx>,
        events: &[ChainedEvent],
        post: &DeliveryPost,
    ) -> Result<(), Error> {
        self.hook("head_write");
        let mut st = self.st();
        let head = st.t.head;
        let (n_events, n_outbox) = (st.t.events.len(), st.t.outbox.len());
        st.t.events.extend(events.iter().cloned());
        if let Some(last) = events.last() {
            st.t.head = Head {
                seq: last.seq,
                hash: last.hash,
            };
        }
        st.t.outbox.push(post.clone());
        Store::wrote(
            &mut st,
            "event",
            format!("{} events", events.len()),
            Box::new(move |t| {
                t.events.truncate(n_events);
                t.head = head;
            }),
        );
        Store::wrote(
            &mut st,
            "outbox",
            format!("wa_reply settlement {}", post.settlement.get()),
            Box::new(move |t| t.outbox.truncate(n_outbox)),
        );
        Ok(())
    }

    async fn ask_series_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<SeriesRow, Error> {
        self.hook("ask_series_lock");
        let st = self.st();
        let st = self.acquire(st, "series", Q_SERIES, LockKind::ForUpdate);
        let next_no =
            st.t.series
                .iter()
                .find(|s| s.id == Q_SERIES)
                .map_or(1, |s| s.next_no);
        Ok(SeriesRow {
            id: Q_SERIES,
            next_no,
        })
    }

    async fn ask_expire(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        self.hook("ask_expire");
        Ok(self.ask_cas(ask, AskState::Expired))
    }

    async fn ask_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        q_no: &str,
        ask: &CutAsk,
    ) -> Result<AskId, Error> {
        self.hook("ask_insert");
        let mut st = self.st();
        let id = st.t.id();
        let mut st = self.acquire(st, "ask", id, LockKind::Insert);
        st.t.asks.push(AskRec {
            id: AskId::new(id),
            state: AskState::Open,
            q_no: q_no.to_owned(),
            cut: ask.clone(),
        });
        Store::wrote(
            &mut st,
            "ask",
            format!("{id} {q_no} OPEN"),
            Box::new(move |t| t.asks.retain(|a| a.id.get() != id)),
        );
        Ok(AskId::new(id))
    }
}

impl Store {
    /// `UPDATE ask SET state = $2 WHERE id = $1 AND state = 'OPEN'`: the row lock first, then the
    /// WHERE re-evaluated on the row as it is after any earlier holder committed.
    fn ask_cas(&self, ask: AskId, to: AskState) -> u64 {
        let st = self.st();
        let mut st = self.acquire(st, "ask", ask.get(), LockKind::Update);
        let Some(i) = st.t.asks.iter().position(|a| a.id == ask) else {
            return 0;
        };
        if st.t.asks[i].state != AskState::Open {
            return 0;
        }
        st.t.asks[i].state = to;
        Store::wrote(
            &mut st,
            "ask",
            format!("{} OPEN->{to:?}", ask.get()),
            Box::new(move |t| {
                if let Some(a) = t.asks.iter_mut().find(|a| a.id == ask) {
                    a.state = AskState::Open;
                }
            }),
        );
        1
    }
}

// ---------------------------------------------------------------- U2.30 cut_qty as the Cutter

impl Cutter for Store {
    /// U2.30 `cut_qty` on the fake: allocation rows `FOR UPDATE ORDER BY id`, refused below the
    /// delivered qty with 2005 before any write, unreleased rows reversed newest first, then
    /// `trade.qty` down and `trade.version + 1`.
    async fn cut(&self, _tx: &mut Box<dyn Tx>, trade: TradeId, qty: Qty) -> Result<Qty, Error> {
        self.hook("cut");
        let mut st = self.st();
        let mut ids: Vec<i64> = st.t.allocs.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        for id in &ids {
            st = self.acquire(st, "allocation", *id, LockKind::ForUpdate);
        }
        let open = st.t.trade.qty;
        if qty > open {
            return Err(Error::new(ErrorCode::Validation, "cut_qty: cut over qty"));
        }
        let new_qty = Qty::from_e4(open.e4() - qty.e4());
        let delivered = st.t.delivered();
        if new_qty < delivered {
            return Err(Error::new(
                ErrorCode::ReleasedLocked,
                format!(
                    "cut_qty: qty {} would be below delivered {}",
                    new_qty.e4(),
                    delivered.e4()
                ),
            ));
        }
        let mut live: i64 =
            st.t.allocs
                .iter()
                .filter(|a| a.state != AllocState::Reversed)
                .map(|a| a.weight.e4())
                .sum();
        let mut plan = Vec::new();
        for id in ids.iter().rev() {
            if live <= new_qty.e4() {
                break;
            }
            if let Some(a) = st.t.allocs.iter().find(|a| a.id == *id)
                && a.state == AllocState::Committed
            {
                live -= a.weight.e4();
                plan.push(*id);
            }
        }
        for id in plan {
            st = self.acquire(st, "allocation", id, LockKind::Update);
            if let Some(a) = st.t.allocs.iter_mut().find(|a| a.id == id) {
                a.state = AllocState::Reversed;
            }
            Store::wrote(
                &mut st,
                "allocation",
                format!("{id} REVERSED"),
                Box::new(move |t| {
                    if let Some(a) = t.allocs.iter_mut().find(|a| a.id == id) {
                        a.state = AllocState::Committed;
                    }
                }),
            );
        }
        st = self.acquire(st, "trade", trade.get(), LockKind::Update);
        let mut next = st.t.trade.clone();
        next.qty = new_qty;
        next.version = Version::new(next.version.get() + 1);
        let what = format!("qty {} version {}", new_qty.e4(), next.version.get());
        Store::set_trade(&mut st, next, what);
        Ok(new_qty)
    }
}

// ---------------------------------------------------------------- U2.26 NoteStore

impl NoteStore for Store {
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        Ok(None)
    }

    async fn series_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer: IssuerId,
        kind: NoteKind,
        fy: &str,
        seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        self.hook("series_lock");
        let mut st = self.st();
        let key = Some((issuer, kind, fy.to_owned()));
        let id = match st.t.series.iter().find(|s| s.key == key).map(|s| s.id) {
            Some(id) => id,
            None => {
                let id = st.t.id();
                st.t.series.push(SeriesRec {
                    id,
                    key,
                    next_no: seed_next,
                });
                Store::wrote(
                    &mut st,
                    "series",
                    format!("{id} upsert"),
                    Box::new(move |t| t.series.retain(|s| s.id != id)),
                );
                id
            }
        };
        let st = self.acquire(st, "series", id, LockKind::ForUpdate);
        let next_no =
            st.t.series
                .iter()
                .find(|s| s.id == id)
                .map_or(seed_next, |s| s.next_no);
        Ok(SeriesRow { id, next_no })
    }

    async fn series_advance(
        &self,
        _tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> Result<(), Error> {
        self.hook("series_advance");
        let st = self.st();
        let mut st = self.acquire(st, "series", series_id, LockKind::Update);
        let Some(s) =
            st.t.series
                .iter_mut()
                .find(|s| s.id == series_id && s.next_no == n)
        else {
            return Err(Error::new(ErrorCode::SeriesConflict, "series moved"));
        };
        s.next_no = n + 1;
        Store::wrote(
            &mut st,
            "series",
            format!("{series_id} next_no {}", n + 1),
            Box::new(move |t| {
                if let Some(s) = t.series.iter_mut().find(|s| s.id == series_id) {
                    s.next_no = n;
                }
            }),
        );
        Ok(())
    }

    /// The partial `note_settlement_issued_uq` is checked here, not deferred: a second ISSUED row
    /// for one settlement is SQLSTATE 23505.
    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        self.hook("note_insert");
        let mut st = self.st();
        if let (Some(s), NoteStatus::Issued) = (record.note.settlement_id, record.note.status) {
            let clash = |t: &Tables| {
                t.notes
                    .iter()
                    .find(|r| {
                        r.note.settlement_id == Some(s) && r.note.status == NoteStatus::Issued
                    })
                    .map(|r| r.note.id.get())
            };
            if let Some(other) = clash(&st.t) {
                st = self.wait_row(st, "note", other);
                if clash(&st.t).is_some() {
                    let key = format!("settlement_id={}", s.get());
                    return Err(Store::unique_violation(
                        &mut st,
                        "note_settlement_issued_uq",
                        key,
                    ));
                }
            }
        }
        let id = st.t.id();
        let mut st = self.acquire(st, "note", id, LockKind::Insert);
        let mut row = record.clone();
        row.note.id = NoteId::new(id);
        row.note.version = Version::INITIAL;
        let what = format!(
            "{id} {:?} {}",
            row.note.status,
            row.note.note_number.clone().unwrap_or_default()
        );
        st.t.notes.push(row);
        Store::wrote(
            &mut st,
            "note",
            what,
            Box::new(move |t| t.notes.retain(|r| r.note.id.get() != id)),
        );
        Ok(NoteId::new(id))
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        number: NumberRef,
        note: NoteId,
    ) -> Result<(), Error> {
        self.hook("number_insert");
        let mut st = self.st();
        if st.t.numbers.iter().any(|r| r.number == number) {
            return Err(Error::new(ErrorCode::SeriesConflict, "number taken"));
        }
        let id = st.t.id();
        let mut st = self.acquire(st, "note_number", id, LockKind::Insert);
        st.t.numbers.push(NumRec {
            id,
            number,
            note_id: note,
            burned: false,
        });
        Store::wrote(
            &mut st,
            "note_number",
            format!("{id} n {} rev {}", number.n, number.rev),
            Box::new(move |t| t.numbers.retain(|r| r.id != id)),
        );
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        self.hook("note_lock");
        let st = self.st();
        let st = self.acquire(st, "note", id.get(), LockKind::ForUpdate);
        let Some(record) = st.t.notes.iter().find(|r| r.note.id == id).cloned() else {
            return Ok(None);
        };
        let number =
            st.t.numbers
                .iter()
                .find(|r| r.note_id == id)
                .map(|r| r.number);
        Ok(Some(LockedNote { record, number }))
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, id: NoteId) -> Result<u64, Error> {
        self.hook("note_supersede");
        let st = self.st();
        let mut st = self.acquire(st, "note", id.get(), LockKind::Update);
        let Some(r) =
            st.t.notes
                .iter_mut()
                .find(|r| r.note.id == id && r.note.status == NoteStatus::Issued)
        else {
            return Ok(0);
        };
        let version = r.note.version;
        r.note.status = NoteStatus::Superseded;
        r.note.version = Version::new(version.get() + 1);
        Store::wrote(
            &mut st,
            "note",
            format!("{} SUPERSEDED version {}", id.get(), version.get() + 1),
            Box::new(move |t| {
                if let Some(r) = t.notes.iter_mut().find(|r| r.note.id == id) {
                    r.note.status = NoteStatus::Issued;
                    r.note.version = version;
                }
            }),
        );
        Ok(1)
    }

    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, series_id: i64, n: i32) -> Result<i16, Error> {
        self.hook("max_rev");
        Ok(self
            .st()
            .t
            .numbers
            .iter()
            .filter(|r| r.number.series_id == series_id && r.number.n == n)
            .map(|r| r.number.rev)
            .max()
            .unwrap_or(0))
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<u64, Error> {
        Err(Error::new(ErrorCode::Internal, "cancel is not raced here"))
    }

    async fn note_get(&self, id: NoteId) -> Result<Option<NoteRecord>, Error> {
        Ok(self.st().t.notes.iter().find(|r| r.note.id == id).cloned())
    }

    async fn note_list(&self, _filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        Ok(self.st().t.notes.clone())
    }
}
