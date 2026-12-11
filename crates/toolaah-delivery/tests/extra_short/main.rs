//! U1.41 M18 `extra_short` tests: `ExtraShort` against a mocked and a fake `ExtraShortStore` and
//! `CarrySettleAskHook` (AT-FR-55-a, AT-FR-56-a; a final short opens the carry/settle ask, CR-035).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_55;
mod at_fr_56;
mod carry_settle_ask_hook;
mod closed_short_stamp;
mod errors;
mod net_members;
mod port;

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_delivery::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};
use toolaah_delivery::extra_short::closed_short_stamp::SETTLE_CLOSED_SHORT_STAMP_SQL;
use toolaah_delivery::extra_short::net_member::NET_MEMBER_EXISTS_SQL;
use toolaah_delivery::extra_short::net_settle_stamp::NET_MEMBERS_STAMP_SQL;
use toolaah_delivery::extra_short::{
    ExtraRates, ExtraShort, ExtraShortStore, Settlement, TradeRow,
};
use toolaah_ports::{Db, Error, ErrorCode, Param, Side, Source, Tx, UnitQty, WriteCtx};
use toolaah_types::{Money, Qty, TradeId, Version};

// `toolaah-delivery` does not enable `toolaah-ports/mock`, so the port mocks are declared here with
// the same names and signatures `automock` gives (contracts/ports/src/service.rs `Db`, `Tx`).
mock! {
    pub Db {}

    #[async_trait]
    impl Db for Db {
        async fn tx(&self) -> Result<Box<dyn Tx>, Error>;
        async fn quorum_probe(&self) -> Result<(), Error>;
    }
}

mock! {
    pub Tx {}

    #[async_trait]
    impl Tx for Tx {
        async fn commit(self: Box<Self>) -> Result<(), Error>;
        async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error>;
        async fn fetch_i64(&mut self, sql: &'static str, params: &[Param]) -> Result<Option<i64>, Error>;
    }
}

mock! {
    pub Store {}

    #[async_trait]
    impl ExtraShortStore for Store {
        async fn lock_trade(&self, tx: &mut Box<dyn Tx>, id: TradeId) -> Result<Option<TradeRow>, Error>;
        async fn extra_rates(&self, tx: &mut Box<dyn Tx>, id: TradeId) -> Result<ExtraRates, Error>;
        async fn save(&self, tx: &mut Box<dyn Tx>, ctx: &WriteCtx, s: &Settlement) -> Result<(), Error>;
    }
}

mock! {
    pub AskHook {}

    #[async_trait]
    impl CarrySettleAskHook for AskHook {
        async fn open_ask(&self, tx: &mut Box<dyn Tx>, ctx: &WriteCtx, trade_id: TradeId, short_qty: Qty) -> Result<AskOpen, Error>;
    }
}

/// Runs a future that never waits; mock and fake futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const T1: TradeId = TradeId::new(1);
pub const V1: Version = Version::INITIAL;
/// 7 kg trade quantity.
pub const QTY_7: Qty = Qty::from_e4(70_000);
/// Rates are per 1 kg.
pub const BASIS: Qty = Qty::from_e4(10_000);
pub const R1: Money = Money::from_paise(9_000_000);
pub const R2: Money = Money::from_paise(9_100_000);
pub const DAY_RATE: Money = Money::from_paise(9_050_000);

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

pub fn kg(e4: i64) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), "kg")
}

/// Trade `T1`: 7 kg at R1 per kg, version 1, not void, not settled.
pub fn trade(side: Side) -> TradeRow {
    TradeRow {
        id: T1,
        side,
        qty: UnitQty::new(QTY_7, "kg"),
        rate: Some(R1),
        rate_basis: BASIS,
        void: false,
        settled: false,
        version: V1,
    }
}

pub fn rates(invoice_extra: Option<Money>) -> ExtraRates {
    ExtraRates {
        invoice_extra,
        delivery_day: Some(DAY_RATE),
    }
}

pub fn err(code: ErrorCode) -> Error {
    Error::new(code, "injected")
}

/// One CR-060 membership read of `T1` answering "not a member", as on every final short of a trade
/// with no `delivery_net_trade` row.
pub fn expect_non_member(tx: &mut MockTx) {
    tx.expect_fetch_i64()
        .withf(|sql, params| sql == NET_MEMBER_EXISTS_SQL && params == [Param::I64(T1.get())])
        .times(1)
        .returning(|_, _| Ok(None));
}

/// Asserts `err` is `code` and, when given, names `field` in `fields`.
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<&str>) {
    assert_eq!(err.code, code, "{err:?}");
    if let Some(field) = field {
        assert!(
            err.fields.iter().any(|f| f.path == field),
            "expected field {field} in {err:?}"
        );
    }
}

// ---- fake store ---------------------------------------------------------------------------

/// Committed state of the fake: trades, rates, saved settlements, delivered weight and OPEN asks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub trades: HashMap<TradeId, TradeRow>,
    pub rates: HashMap<TradeId, ExtraRates>,
    pub saved: Vec<Settlement>,
    /// Total delivered per trade, written by the delivery step outside this unit.
    pub delivered: HashMap<TradeId, Qty>,
    /// `trade.closed_short_at` per trade (CR-034); a monotonic counter stands in for the time.
    pub closed_short_at: HashMap<TradeId, u64>,
    /// `trade.short_closed_qty` in 1e-4 kg per trade, set with the stamp (CR-034); absent is 0.
    pub short_closed_qty: HashMap<TradeId, i64>,
    /// OPEN `carry_settle` ask per trade, with its short qty (CR-035); at most one per trade.
    pub asks: HashMap<TradeId, Qty>,
    /// `delivery_net_trade` rows `(net_id, trade_id, resid_e4)` (CR-060; 12-delta-v061-data.md §1).
    pub net_trades: Vec<(i64, TradeId, i64)>,
    /// `delivery_net_credit` rows `(net_id, trade_id, credit_e4)`; a member may have several.
    pub net_credits: Vec<(i64, TradeId, i64)>,
}

/// Failures the fake injects at one port call.
#[derive(Default)]
pub struct Faults {
    pub tx: Option<Error>,
    pub lock: Option<Error>,
    pub rates: Option<Error>,
    pub stamp: Option<Error>,
    /// The CR-060 membership read (`Tx::fetch_i64`).
    pub member: Option<Error>,
    pub ask: Option<Error>,
    pub save: Option<Error>,
    pub commit: Option<Error>,
}

/// Writes of one open transaction; applied only on commit.
#[derive(Default)]
struct Staged {
    saved: Vec<Settlement>,
    /// Settle stamps `(closed_short_at, short_closed_qty)`; each also bumps the trade version.
    stamps: HashMap<TradeId, (u64, i64)>,
    asks: HashMap<TradeId, Qty>,
}

#[derive(Default)]
struct Shared {
    committed: State,
    /// Writes of the open transaction `(generation, writes)`.
    staged: Option<(u64, Staged)>,
    generation: u64,
    /// Last stamp value handed out.
    clock: u64,
    /// Every `Tx::execute` that returned a row count: `(sql, params, rows)`.
    executed: Vec<(&'static str, Vec<Param>, u64)>,
    /// Every `Tx::fetch_i64`: `(sql, params)`.
    fetched: Vec<(&'static str, Vec<Param>)>,
    /// Every `CarrySettleAskHook::open_ask`: `(trade_id, short_qty)`.
    ask_calls: Vec<(TradeId, Qty)>,
    faults: Faults,
}

/// In-memory store and database sharing one state; pending writes live with the open transaction.
#[derive(Clone, Default)]
pub struct Fake {
    shared: Arc<Mutex<Shared>>,
}

impl Fake {
    pub fn with_trade(row: TradeRow, rates: ExtraRates) -> Fake {
        let fake = Fake::default();
        {
            let mut s = fake.shared.lock().unwrap();
            s.committed.rates.insert(row.id, rates);
            s.committed.trades.insert(row.id, row);
        }
        fake
    }

    pub fn faults(&self, f: impl FnOnce(&mut Faults)) {
        f(&mut self.shared.lock().unwrap().faults);
    }

    pub fn committed(&self) -> State {
        self.shared.lock().unwrap().committed.clone()
    }

    pub fn saved(&self) -> Vec<Settlement> {
        self.committed().saved
    }

    /// The committed `closed_short_at` stamp of `id`.
    pub fn stamp(&self, id: TradeId) -> Option<u64> {
        self.committed().closed_short_at.get(&id).copied()
    }

    /// The committed `short_closed_qty` of `id`, in 1e-4 kg.
    pub fn short_closed_qty(&self, id: TradeId) -> Option<i64> {
        self.committed().short_closed_qty.get(&id).copied()
    }

    /// The committed version of trade `id`.
    pub fn version(&self, id: TradeId) -> Version {
        self.committed().trades[&id].version
    }

    /// Commits a stamp and qty for `id` as if an earlier settle had set them.
    pub fn set_stamp(&self, id: TradeId, at: u64, qty_e4: i64) {
        let mut s = self.shared.lock().unwrap();
        s.clock = s.clock.max(at);
        s.committed.closed_short_at.insert(id, at);
        s.committed.short_closed_qty.insert(id, qty_e4);
    }

    /// The committed OPEN asks `(trade_id, short_qty)`, by trade id.
    pub fn asks(&self) -> Vec<(TradeId, Qty)> {
        let mut asks: Vec<_> = self.committed().asks.into_iter().collect();
        asks.sort_by_key(|(id, _)| id.get());
        asks
    }

    /// Every `open_ask` call `(trade_id, short_qty)`, committed or not.
    pub fn ask_calls(&self) -> Vec<(TradeId, Qty)> {
        self.shared.lock().unwrap().ask_calls.clone()
    }

    /// Every statement `Tx::execute` ran, with its params and row count.
    pub fn executed(&self) -> Vec<(&'static str, Vec<Param>, u64)> {
        self.shared.lock().unwrap().executed.clone()
    }

    /// Every `Tx::fetch_i64` call `(sql, params)`, answered or not.
    pub fn fetched(&self) -> Vec<(&'static str, Vec<Param>)> {
        self.shared.lock().unwrap().fetched.clone()
    }

    /// Commits trade `row` next to the others.
    pub fn add_trade(&self, row: TradeRow) {
        let mut s = self.shared.lock().unwrap();
        s.committed.trades.insert(row.id, row);
    }

    /// Commits a `delivery_net_trade` row: `id` is a member of net `net_id` with `resid_e4` left.
    pub fn add_net_member(&self, net_id: i64, id: TradeId, resid_e4: i64) {
        let mut s = self.shared.lock().unwrap();
        s.committed.net_trades.push((net_id, id, resid_e4));
    }

    /// Commits a `delivery_net_credit` row of `credit_e4` for member `id` of net `net_id`.
    pub fn add_net_credit(&self, net_id: i64, id: TradeId, credit_e4: i64) {
        let mut s = self.shared.lock().unwrap();
        s.committed.net_credits.push((net_id, id, credit_e4));
    }

    pub fn set_delivered(&self, id: TradeId, qty: Qty) {
        self.shared
            .lock()
            .unwrap()
            .committed
            .delivered
            .insert(id, qty);
    }

    /// `qty - delivered`; an OPEN ask leaves the short pending until it is decided (CR-035).
    pub fn pending(&self, id: TradeId) -> Qty {
        let s = self.committed();
        let qty = s.trades[&id].qty.value;
        let delivered = s.delivered.get(&id).copied().unwrap_or(Qty::from_e4(0));
        qty.checked_sub(delivered).unwrap()
    }

    pub fn core(&self) -> ExtraShort<Fake> {
        ExtraShort::new(self.clone(), Arc::new(self.clone()), Arc::new(self.clone()))
    }
}

struct FakeTx {
    shared: Arc<Mutex<Shared>>,
    generation: u64,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.commit.clone() {
            return Err(e);
        }
        let staged = match s.staged.take() {
            Some((g, writes)) if g == self.generation => writes,
            _ => Staged::default(),
        };
        for (id, (at, qty)) in staged.stamps {
            s.committed.closed_short_at.insert(id, at);
            s.committed.short_closed_qty.insert(id, qty);
            let row = s.committed.trades.get_mut(&id).unwrap();
            row.version = row.version.next().unwrap();
        }
        s.committed.asks.extend(staged.asks);
        for w in staged.saved {
            let id = match &w {
                Settlement::Extra(b) => b.trade_id,
                Settlement::Short(c) => c.trade_id,
            };
            let row = s.committed.trades.get_mut(&id).unwrap();
            row.settled = true;
            row.version = row.version.next().unwrap();
            s.committed.saved.push(w);
        }
        Ok(())
    }

    /// Runs only [`SETTLE_CLOSED_SHORT_STAMP_SQL`], with `WHERE closed_short_at IS NULL` semantics on
    /// the committed and the staged stamp. Any other statement on `closed_short_at` or
    /// `short_closed_qty` of a stamped trade is rejected, as `trg_trade_closed_short_immut` does
    /// (04-lld/10-delta-v053-data.md §1). [`NET_MEMBERS_STAMP_SQL`] runs through [`net_stamp`] (CR-060).
    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let mut s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.stamp.clone() {
            return Err(e);
        }
        if sql == NET_MEMBERS_STAMP_SQL {
            return net_stamp(&mut s, self.generation, params);
        }
        let Some(&Param::I64(raw)) = params.first() else {
            return Err(Error::new(
                ErrorCode::Internal,
                "fake: $1 is not a trade id",
            ));
        };
        let id = TradeId::new(raw);
        let generation = self.generation;
        let staged = match s.staged.as_ref() {
            Some((g, w)) if *g == generation => w.stamps.get(&id).map(|(at, _)| *at),
            _ => None,
        };
        let current = staged.or_else(|| s.committed.closed_short_at.get(&id).copied());
        if sql != SETTLE_CLOSED_SHORT_STAMP_SQL {
            if (sql.contains("closed_short_at") || sql.contains("short_closed_qty"))
                && current.is_some()
            {
                return Err(Error::new(
                    ErrorCode::Internal,
                    "P0001 trg_trade_closed_short_immut: closed_short_at and short_closed_qty are set once",
                ));
            }
            return Err(Error::new(
                ErrorCode::Internal,
                "fake: unsupported statement",
            ));
        }
        let Some(&Param::I64(qty)) = params.get(1) else {
            return Err(Error::new(
                ErrorCode::Internal,
                "fake: $2 is not a quantity",
            ));
        };
        let rows = if current.is_some() || !s.committed.trades.contains_key(&id) {
            0
        } else {
            s.clock += 1;
            let at = s.clock;
            match s.staged.as_mut() {
                Some((g, w)) if *g == generation => w.stamps.insert(id, (at, qty)),
                _ => return Err(Error::new(ErrorCode::Internal, "no open transaction")),
            };
            1
        };
        s.executed.push((sql, params.to_vec(), rows));
        Ok(rows)
    }

    /// Answers only [`NET_MEMBER_EXISTS_SQL`]: `Some(1)` when the trade has a `delivery_net_trade` row
    /// in any net. Any other query is `INTERNAL`.
    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let mut s = self.shared.lock().unwrap();
        s.fetched.push((sql, params.to_vec()));
        if let Some(e) = s.faults.member.clone() {
            return Err(e);
        }
        if sql != NET_MEMBER_EXISTS_SQL {
            return Err(Error::new(ErrorCode::Internal, "fake: unsupported query"));
        }
        let [Param::I64(raw)] = params else {
            return Err(Error::new(
                ErrorCode::Internal,
                "fake: $1 is not a trade id",
            ));
        };
        let id = TradeId::new(*raw);
        Ok(s.committed
            .net_trades
            .iter()
            .any(|(_, t, _)| *t == id)
            .then_some(1))
    }
}

/// [`NET_MEMBERS_STAMP_SQL`] for net `$1`: each member's credits are summed first, then a member whose
/// `resid_e4 - Σcredit_e4` is above 0 and whose stamp is unset, committed or staged, is stamped with
/// that qty and its version bumped on commit. Returns the stamped count (12-delta-v061-txn2.md §5).
fn net_stamp(s: &mut Shared, generation: u64, params: &[Param]) -> Result<u64, Error> {
    let [Param::I64(net_id)] = params else {
        return Err(Error::new(ErrorCode::Internal, "fake: $1 is not a net id"));
    };
    let net_id = *net_id;
    let staged: Vec<TradeId> = match s.staged.as_ref() {
        Some((g, w)) if *g == generation => w.stamps.keys().copied().collect(),
        _ => return Err(Error::new(ErrorCode::Internal, "no open transaction")),
    };
    let mut stamps = Vec::new();
    for &(net, id, resid) in &s.committed.net_trades {
        if net != net_id
            || !s.committed.trades.contains_key(&id)
            || s.committed.closed_short_at.contains_key(&id)
            || staged.contains(&id)
        {
            continue;
        }
        let credit: i64 = s
            .committed
            .net_credits
            .iter()
            .filter(|(n, t, _)| *n == net_id && *t == id)
            .map(|(_, _, c)| c)
            .sum();
        if resid - credit > 0 {
            stamps.push((id, resid - credit));
        }
    }
    for &(id, qty) in &stamps {
        s.clock += 1;
        let at = s.clock;
        if let Some((_, w)) = s.staged.as_mut() {
            w.stamps.insert(id, (at, qty));
        }
    }
    let rows = stamps.len() as u64;
    s.executed
        .push((NET_MEMBERS_STAMP_SQL, params.to_vec(), rows));
    Ok(rows)
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        // Drop without commit rolls back: discard this transaction's pending writes.
        if let Ok(mut s) = self.shared.lock()
            && matches!(s.staged, Some((g, _)) if g == self.generation)
        {
            s.staged = None;
        }
    }
}

#[async_trait]
impl Db for Fake {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let mut s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.tx.clone() {
            return Err(e);
        }
        s.generation += 1;
        let generation = s.generation;
        s.staged = Some((generation, Staged::default()));
        Ok(Box::new(FakeTx {
            shared: Arc::clone(&self.shared),
            generation,
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl ExtraShortStore for Fake {
    async fn lock_trade(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        let s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.lock.clone() {
            return Err(e);
        }
        Ok(s.committed.trades.get(&id).cloned())
    }

    async fn extra_rates(&self, _tx: &mut Box<dyn Tx>, id: TradeId) -> Result<ExtraRates, Error> {
        let s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.rates.clone() {
            return Err(e);
        }
        Ok(s.committed.rates.get(&id).cloned().unwrap_or(ExtraRates {
            invoice_extra: None,
            delivery_day: None,
        }))
    }

    async fn save(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        st: &Settlement,
    ) -> Result<(), Error> {
        let mut s = self.shared.lock().unwrap();
        if let Some(e) = s.faults.save.clone() {
            return Err(e);
        }
        let (id, expected) = match st {
            Settlement::Extra(b) => (b.trade_id, b.expected_version),
            Settlement::Short(c) => (c.trade_id, c.expected_version),
        };
        let current = s.committed.trades.get(&id).map(|r| r.version);
        if current != Some(expected) {
            return Err(Error::new(ErrorCode::VersionStale, "trade version moved"));
        }
        match s.staged.as_mut() {
            Some((_, writes)) => writes.saved.push(st.clone()),
            None => return Err(Error::new(ErrorCode::Internal, "no open transaction")),
        }
        Ok(())
    }
}

/// The OPEN ask is staged with the open transaction; a trade with an OPEN ask, committed or staged,
/// gets `AlreadyOpen` and nothing new, like `ON CONFLICT ... DO NOTHING` (04-lld/10-delta-v053-txn.md §3).
#[async_trait]
impl CarrySettleAskHook for Fake {
    async fn open_ask(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        trade_id: TradeId,
        short_qty: Qty,
    ) -> Result<AskOpen, Error> {
        let mut s = self.shared.lock().unwrap();
        s.ask_calls.push((trade_id, short_qty));
        if let Some(e) = s.faults.ask.clone() {
            return Err(e);
        }
        let committed = s.committed.asks.contains_key(&trade_id);
        let Some((_, writes)) = s.staged.as_mut() else {
            return Err(Error::new(ErrorCode::Internal, "no open transaction"));
        };
        if committed || writes.asks.contains_key(&trade_id) {
            return Ok(AskOpen::AlreadyOpen);
        }
        writes.asks.insert(trade_id, short_qty);
        Ok(AskOpen::Opened)
    }
}
