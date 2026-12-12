//! U2.27 M38 SettleService tests (AT-FR-126-a..e, AT-FR-128-a..b, txn §5 rows) over in-memory
//! hand fakes that keep the 0200_note.sql rules, roll back on `Tx` drop and log every write.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, NumberRef, SeriesRow};
use toolaah_notes::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, Confirmed, CutAsk, Cutter, DeliveryPost, Hash32,
    Head, Settle, SettleConfig, SettlePorts, SettleStore, TradeRow,
};
use toolaah_ports::{
    AskRef, Clock, Db, Error, ErrorCode, IstDate, Mono, NewEvent, Note, NoteDirection, NoteFilter,
    NoteId, NoteKind, QtyCut, Setting, Settings, SettleService, Settlement, SettlementId, Source,
    Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version};

// ---------------------------------------------------------------- fakes

/// Runs a future that never waits (every fake is ready at once); the crate has no tokio dev-dep.
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone, Debug)]
struct AskRec {
    id: AskId,
    state: AskState,
    q_no: String,
    cut: CutAsk,
}

#[derive(Clone, Debug)]
struct SeriesRec {
    id: i64,
    /// `None` is the Q series of asks.
    note: Option<(IssuerId, NoteKind, String)>,
    next_no: i32,
}

#[derive(Clone, Debug)]
struct NumRec {
    series_id: i64,
    n: i32,
    rev: i16,
    note_id: NoteId,
}

#[derive(Clone, Debug)]
struct Tables {
    trades: HashMap<TradeId, TradeRow>,
    asks: Vec<AskRec>,
    settlements: Vec<Settlement>,
    notes: Vec<NoteRecord>,
    numbers: Vec<NumRec>,
    series: Vec<SeriesRec>,
    claims: HashMap<String, ClaimRow>,
    events: Vec<ChainedEvent>,
    outbox: Vec<DeliveryPost>,
    head: Head,
    next_id: i64,
}

impl Tables {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }
}

struct State {
    committed: Tables,
    /// Copy of `committed` the open transaction writes; `None` outside a transaction.
    staged: Option<Tables>,
    /// Table of every write statement, in call order (not rolled back).
    writes: Vec<&'static str>,
    /// Test hook: the C-2 old-ask CAS finds the ask no longer OPEN.
    expire_misses: bool,
    /// Test hook: the settlement insert hits 23505 on `settle_dup_key`.
    dup_key_taken: bool,
}

impl State {
    fn work(&mut self) -> &mut Tables {
        let committed = &self.committed;
        self.staged.get_or_insert_with(|| committed.clone())
    }

    fn write(&mut self, table: &'static str) -> &mut Tables {
        self.writes.push(table);
        self.work()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct World {
    state: Arc<Mutex<State>>,
}

impl World {
    fn new() -> World {
        World {
            state: Arc::new(Mutex::new(State {
                committed: Tables {
                    trades: HashMap::new(),
                    asks: Vec::new(),
                    settlements: Vec::new(),
                    notes: Vec::new(),
                    numbers: Vec::new(),
                    series: Vec::new(),
                    claims: HashMap::new(),
                    events: Vec::new(),
                    outbox: Vec::new(),
                    head: Head {
                        seq: EventSeq::new(0),
                        hash: [0; 32],
                    },
                    next_id: 1000,
                },
                staged: None,
                writes: Vec::new(),
                expire_misses: false,
                dup_key_taken: false,
            })),
        }
    }

    fn tables(&self) -> Tables {
        lock(&self.state).committed.clone()
    }

    fn writes(&self) -> Vec<&'static str> {
        lock(&self.state).writes.clone()
    }

    fn writes_to(&self, table: &str) -> usize {
        self.writes().iter().filter(|t| **t == table).count()
    }

    fn clear_writes(&self) {
        lock(&self.state).writes.clear();
    }

    fn put_trade(&self, id: TradeId, row: TradeRow) {
        lock(&self.state).committed.trades.insert(id, row);
    }

    fn trade(&self, id: TradeId) -> TradeRow {
        self.tables().trades.get(&id).cloned().unwrap()
    }

    fn put_ask(&self, id: AskId, state: AskState, cut: CutAsk) {
        lock(&self.state).committed.asks.push(AskRec {
            id,
            state,
            q_no: format!("Q-{:03}", id.get()),
            cut,
        });
    }

    fn ask(&self, id: AskId) -> AskRec {
        self.tables().asks.into_iter().find(|a| a.id == id).unwrap()
    }

    fn put_claim(&self, key: &str, attempt_id: i32, state: ClaimState) {
        lock(&self.state)
            .committed
            .claims
            .insert(key.to_owned(), ClaimRow { attempt_id, state });
    }

    fn claim(&self, key: &str) -> ClaimRow {
        self.tables().claims.get(key).cloned().unwrap()
    }
}

/// `CutAsk` has no `PartialEq` requirement here; the fake compares by field.
fn ask_of(t: &Tables, id: AskId) -> Option<&AskRec> {
    t.asks.iter().find(|a| a.id == id)
}

impl SettleStore for World {
    async fn ask_get(&self, ask: AskId) -> Result<Option<CutAsk>, Error> {
        Ok(ask_of(&self.tables(), ask).map(|a| a.cut.clone()))
    }

    async fn trade_get(&self, trade: TradeId) -> Result<Option<TradeRow>, Error> {
        Ok(self.tables().trades.get(&trade).cloned())
    }

    async fn settlement_get(&self, id: SettlementId) -> Result<Option<Settlement>, Error> {
        Ok(self.tables().settlements.into_iter().find(|s| s.id == id))
    }

    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error> {
        Ok(self.tables().settlements)
    }

    async fn claim_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        key: &str,
    ) -> Result<Option<ClaimRow>, Error> {
        Ok(lock(&self.state).work().claims.get(key).cloned())
    }

    async fn trade_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        Ok(lock(&self.state).work().trades.get(&trade).cloned())
    }

    async fn stored(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<(Settlement, Option<Note>)>, Error> {
        let mut st = lock(&self.state);
        let t = st.work();
        Ok(t.settlements.iter().find(|s| s.ask_id == ask).map(|s| {
            let note = t
                .notes
                .iter()
                .find(|r| r.note.settlement_id == Some(s.id))
                .map(|r| r.note.clone());
            (s.clone(), note)
        }))
    }

    async fn ask_state(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<AskState>, Error> {
        Ok(ask_of(lock(&self.state).work(), ask).map(|a| a.state))
    }

    async fn settlement_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        settlement: &Settlement,
    ) -> Result<SettlementId, Error> {
        let mut st = lock(&self.state);
        let taken = st.dup_key_taken;
        let t = st.write("settlement");
        // ask_id NOT NULL UNIQUE; unique (settle_dup_key, dup_ord).
        if t.settlements.iter().any(|s| s.ask_id == settlement.ask_id) {
            return Err(Error::new(ErrorCode::Internal, "settlement_ask_id_key"));
        }
        if taken
            || t.settlements.iter().any(|s| {
                s.settle_dup_key == settlement.settle_dup_key && s.dup_ord == settlement.dup_ord
            })
        {
            return Err(Error::new(ErrorCode::SettleDupHeld, "settle_dup_key"));
        }
        let id = SettlementId::new(t.id());
        let mut row = settlement.clone();
        row.id = id;
        t.settlements.push(row);
        Ok(id)
    }

    async fn ask_answer(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        let mut st = lock(&self.state);
        let t = st.write("ask");
        Ok(cas(t, ask, AskState::Answered))
    }

    async fn claim_done(
        &self,
        _tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        _settlement: SettlementId,
    ) -> Result<u64, Error> {
        let mut st = lock(&self.state);
        let t = st.write("msg_claim");
        match t.claims.get_mut(key) {
            Some(c) if c.attempt_id == attempt_id && c.state == ClaimState::InProgress => {
                c.state = ClaimState::Done;
                Ok(1)
            }
            _ => Ok(0),
        }
    }

    async fn head_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<Head, Error> {
        Ok(lock(&self.state).work().head)
    }

    async fn head_write(
        &self,
        _tx: &mut Box<dyn Tx>,
        events: &[ChainedEvent],
        post: &DeliveryPost,
    ) -> Result<(), Error> {
        let mut st = lock(&self.state);
        for _ in events {
            st.writes.push("event");
        }
        st.writes.push("ledger_head");
        let t = st.write("outbox");
        let mut prev = t.head;
        for e in events {
            assert_eq!(e.seq.get(), prev.seq.get() + 1, "seq gap");
            assert_eq!(e.prev_hash, prev.hash, "chain break");
            assert_eq!(e.hash, test_hash(&e.prev_hash, e.seq, &e.event).unwrap());
            prev = Head {
                seq: e.seq,
                hash: e.hash,
            };
        }
        t.events.extend_from_slice(events);
        t.head = prev;
        t.outbox.push(post.clone());
        Ok(())
    }

    async fn ask_series_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<SeriesRow, Error> {
        let mut st = lock(&self.state);
        let t = st.work();
        if let Some(s) = t.series.iter().find(|s| s.note.is_none()) {
            return Ok(SeriesRow {
                id: s.id,
                next_no: s.next_no,
            });
        }
        let id = t.id();
        t.series.push(SeriesRec {
            id,
            note: None,
            next_no: 1,
        });
        Ok(SeriesRow { id, next_no: 1 })
    }

    async fn ask_expire(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        let mut st = lock(&self.state);
        let misses = st.expire_misses;
        let t = st.write("ask");
        if misses {
            return Ok(0);
        }
        Ok(cas(t, ask, AskState::Expired))
    }

    async fn ask_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        q_no: &str,
        ask: &CutAsk,
    ) -> Result<AskId, Error> {
        let mut st = lock(&self.state);
        let t = st.write("ask");
        let id = AskId::new(t.id());
        t.asks.push(AskRec {
            id,
            state: AskState::Open,
            q_no: q_no.to_owned(),
            cut: ask.clone(),
        });
        Ok(id)
    }
}

/// `UPDATE ask SET state = $to WHERE id = $1 AND state = 'OPEN'`.
fn cas(t: &mut Tables, ask: AskId, to: AskState) -> u64 {
    match t
        .asks
        .iter_mut()
        .find(|a| a.id == ask && a.state == AskState::Open)
    {
        Some(a) => {
            a.state = to;
            1
        }
        None => 0,
    }
}

/// M09 stand-in: lowers `trade.qty` and bumps `trade.version`; below delivered is 2005.
#[derive(Clone)]
struct FakeCutter {
    world: World,
    delivered: Qty,
}

impl Cutter for FakeCutter {
    async fn cut(&self, _tx: &mut Box<dyn Tx>, trade: TradeId, qty: Qty) -> Result<Qty, Error> {
        let mut st = lock(&self.world.state);
        let row = st.work().trades.get(&trade).cloned().unwrap();
        let left = Qty::from_e4(row.qty.e4() - qty.e4());
        if left < self.delivered {
            return Err(Error::new(ErrorCode::ReleasedLocked, "below delivered"));
        }
        st.writes.push("allocation");
        let t = st.write("trade");
        let r = t.trades.get_mut(&trade).unwrap();
        r.qty = left;
        r.version = Version::new(r.version.get() + 1);
        Ok(left)
    }
}

impl NoteStore for World {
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
        let mut st = lock(&self.state);
        let t = st.work();
        let key = Some((issuer, kind, fy.to_owned()));
        if let Some(s) = t.series.iter().find(|s| s.note == key) {
            return Ok(SeriesRow {
                id: s.id,
                next_no: s.next_no,
            });
        }
        let id = t.id();
        t.series.push(SeriesRec {
            id,
            note: key,
            next_no: seed_next,
        });
        Ok(SeriesRow {
            id,
            next_no: seed_next,
        })
    }

    async fn series_advance(
        &self,
        _tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> Result<(), Error> {
        let mut st = lock(&self.state);
        let t = st.write("series");
        match t
            .series
            .iter_mut()
            .find(|s| s.id == series_id && s.next_no == n)
        {
            Some(s) => {
                s.next_no = n + 1;
                Ok(())
            }
            None => Err(Error::new(ErrorCode::SeriesConflict, "series moved")),
        }
    }

    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        let mut st = lock(&self.state);
        let t = st.write("note");
        let id = NoteId::new(t.id());
        let mut row = record.clone();
        row.note.id = id;
        t.notes.push(row);
        Ok(id)
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        number: NumberRef,
        note: NoteId,
    ) -> Result<(), Error> {
        let mut st = lock(&self.state);
        let t = st.write("note_number");
        t.numbers.push(NumRec {
            series_id: number.series_id,
            n: number.n,
            rev: number.rev,
            note_id: note,
        });
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, _id: NoteId) -> Result<u64, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<i16, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<u64, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "settle never cancels a note",
        ))
    }

    async fn note_get(&self, id: NoteId) -> Result<Option<NoteRecord>, Error> {
        Ok(self.tables().notes.into_iter().find(|r| r.note.id == id))
    }

    async fn note_list(&self, _filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        Ok(self.tables().notes)
    }
}

/// Commits the staged tables; dropping it without `commit` discards them.
struct FakeTx {
    state: Arc<Mutex<State>>,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut st = lock(&self.state);
        if let Some(t) = st.staged.take() {
            st.committed = t;
        }
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        lock(&self.state).staged = None;
    }
}

struct FakeDb {
    world: World,
}

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(FakeTx {
            state: self.world.state.clone(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Settings snapshot; a missing key is `NOT_FOUND`; `set` is refused (settle writes no setting).
#[derive(Default)]
struct FakeSettings {
    values: HashMap<String, String>,
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.values
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, v.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such setting"))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "settle must not write settings",
        ))
    }
}

/// Fixed wall clock (`toolaah_clock::FakeClock` is not a dev-dep of this crate).
struct TestClock {
    now: UtcTime,
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        self.now
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// Deterministic stand-in for the ledger hash rule: mixes `prev`, `seq` and `action`.
fn test_hash(prev: &Hash32, seq: EventSeq, event: &NewEvent) -> Result<Hash32, Error> {
    let mut h = *prev;
    for (i, b) in seq
        .get()
        .to_be_bytes()
        .iter()
        .chain(event.action.as_bytes())
        .enumerate()
    {
        h[i % 32] = h[i % 32].rotate_left(3) ^ b;
    }
    Ok(h)
}

// ---------------------------------------------------------------- rig

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;
const BULLION: &str = "bullion@g.us";
const DELIVERY: &str = "delivery@g.us";
/// X: sender of the qty-cut message (FR-128 mention).
const CUT_SENDER_X: &str = "919800000001@s.whatsapp.net";
/// Y: the member who confirms the buyback premium; never mentioned.
const CONFIRMER_Y: &str = "919800000002@s.whatsapp.net";
const TRADE: TradeId = TradeId::new(100);
const ASK: AskId = AskId::new(500);
const KEY: &str = "answer-msg-1";

/// Kilograms as 1e-4 qty.
const fn kg(n: i64) -> Qty {
    Qty::from_e4(n * 10_000)
}

/// Rupees per kg as paise per kg.
const fn rs(n: i64) -> Money {
    Money::from_paise(n * 100)
}

/// GC-16: sell net 153752 (booked MCX + sell premium).
const SELL_NET: Money = rs(153_752);
/// GC-16 buy-back: sq-off MCX 152000 + confirmed premium 739 = buyback net 152739.
const SQOFF_MCX: Money = rs(152_000);
const PREM_739: &str = "73900";

type Svc =
    Settle<World, World, FakeCutter, fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>>;

struct Rig {
    world: World,
    svc: Svc,
}

fn booking(qty: Qty) -> TradeRow {
    TradeRow {
        version: Version::new(3),
        qty,
        party: PartyId::new(9),
        booking_serial: 42,
        sell_net: SELL_NET,
    }
}

fn cut_ask(qty: Qty, sqoff: Option<Money>) -> CutAsk {
    CutAsk {
        trade: TRADE,
        trade_version: Version::new(3),
        party: PartyId::new(9),
        booking_serial: 42,
        qty,
        sell_net: SELL_NET,
        sqoff_mcx: sqoff,
        cut_msg_id: Some("cut-msg-1".to_owned()),
        cut_sender: CUT_SENDER_X.to_owned(),
        chat_jid: BULLION.to_owned(),
    }
}

/// Booking of `book` kg with an OPEN `settle_prem` ask cutting `cut`, and a live answer claim.
fn rig_with(book: Qty, ask: CutAsk) -> Rig {
    let world = World::new();
    world.put_trade(TRADE, booking(book));
    world.put_ask(ASK, AskState::Open, ask);
    world.put_claim(KEY, 1, ClaimState::InProgress);
    let mut values = HashMap::new();
    values.insert("default_issuer".to_owned(), "1".to_owned());
    let ports = SettlePorts {
        db: Arc::new(FakeDb {
            world: world.clone(),
        }),
        settings: Arc::new(FakeSettings { values }),
        clock: Arc::new(TestClock {
            now: UtcTime::from_unix_micros(NOV_10),
        }),
    };
    let cutter = FakeCutter {
        world: world.clone(),
        delivered: Qty::from_e4(0),
    };
    let config = SettleConfig {
        bullion_jid: BULLION.to_owned(),
        delivery_jid: DELIVERY.to_owned(),
    };
    let hash: fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> = test_hash;
    let svc = Settle::new(ports, world.clone(), world.clone(), cutter, hash, config);
    Rig { world, svc }
}

/// GC-16 rig: book 35 kg, cut 35 kg at sq-off MCX 152000.
fn rig() -> Rig {
    rig_with(kg(35), cut_ask(kg(35), Some(SQOFF_MCX)))
}

/// The answer context: member Y answers in the group; the claim key is the answer msg id.
fn answer_ctx(key: &str) -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, CONFIRMER_Y);
    ctx.msg_id = Some(key.to_owned());
    ctx
}

impl Rig {
    fn confirm(&self, key: &str, answer: &str) -> Result<Confirmed, Error> {
        run(self
            .svc
            .confirm_in(&answer_ctx(key), ASK, answer.to_owned()))
    }

    fn settled(&self) -> (Settlement, Option<Note>) {
        match self.confirm(KEY, PREM_739).unwrap() {
            Confirmed::Settled(s, n) => (s, n),
            other => panic!("expected Settled, got {other:?}"),
        }
    }
}

/// Business tables a settle writes; "0 writes" means none of these, committed or attempted.
const SETTLE_TABLES: [&str; 5] = ["settlement", "note", "note_number", "outbox", "event"];

fn assert_zero_writes(r: &Rig) {
    for table in SETTLE_TABLES {
        assert_eq!(r.world.writes_to(table), 0, "{table} written");
    }
    let t = r.world.tables();
    assert!(t.settlements.is_empty(), "settlement row");
    assert!(t.notes.is_empty(), "note row");
    assert!(t.numbers.is_empty(), "note_number row");
    assert!(t.outbox.is_empty(), "outbox row");
    assert!(t.events.is_empty(), "event row");
}

fn assert_nothing_written(r: &Rig) {
    assert_zero_writes(r);
    assert_eq!(
        r.world.writes(),
        Vec::<&str>::new(),
        "no write statement at all"
    );
}

// ---------------------------------------------------------------- AT-FR-126

/// AT-FR-126-a / GC-16: 35 x (153752 - 152739) = 35,455 receivable, DN, after the premium is confirmed.
#[test]
fn at_fr_126_a() {
    let r = rig();
    let (s, note) = r.settled();
    assert_eq!(s.qty, kg(35));
    assert_eq!(s.sell_net, rs(153_752));
    assert_eq!(s.buyback_net, rs(152_739));
    assert_eq!(s.diff_per_kg, rs(1_013));
    assert_eq!(s.sqoff_mcx, rs(152_000));
    assert_eq!(s.amount_rupee, 35_455);
    assert_eq!(s.ask_id, ASK);
    assert_eq!(s.cut_msg_id.as_deref(), Some("cut-msg-1"));
    assert_eq!(s.trade_version, Version::new(3));
    let note = note.unwrap();
    assert_eq!(note.kind, NoteKind::Dn);
    assert_eq!(note.direction, NoteDirection::Receivable);
    assert_eq!(note.amount_rupee, 35_455);
    assert_eq!(note.settlement_id, Some(s.id));
    assert_eq!(note.qty, kg(35));
    assert_eq!(note.note_number.as_deref(), Some("DN/26-27/1"));

    let t = r.world.tables();
    assert_eq!(t.settlements.len(), 1);
    assert_eq!(t.numbers.len(), 1);
    let number = &t.numbers[0];
    assert_eq!((number.n, number.rev, number.note_id), (1, 0, note.id));
    let series = t.series.iter().find(|s| s.id == number.series_id).unwrap();
    assert_eq!(series.next_no, 2);
    assert_eq!(ask_of(&t, ASK).unwrap().state, AskState::Answered);
    assert_eq!(r.world.claim(KEY).state, ClaimState::Done);
    let actions: Vec<&str> = t.events.iter().map(|e| e.event.action.as_str()).collect();
    assert_eq!(actions, ["settlement.settled", "note.issued"]);
    assert_eq!(t.head.seq, EventSeq::new(2));
}

/// AT-FR-126-b: buyback premium unconfirmed or no confirm: asked in the group, 0 writes.
#[test]
fn at_fr_126_b() {
    for unconfirmed in ["", "null", "\"no\"", "{}", "7.5", "+73900", "0739"] {
        let r = rig();
        let err = r.confirm(KEY, unconfirmed).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "answer {unconfirmed:?}");
        assert_nothing_written(&r);
        assert_eq!(r.world.ask(ASK).state, AskState::Open, "ask stays asked");
        assert_eq!(r.world.claim(KEY).state, ClaimState::InProgress);
    }
    // No answer at all: the ask is open in the group and nothing is settled.
    let r = rig();
    assert_eq!(r.world.ask(ASK).state, AskState::Open);
    assert_eq!(r.world.ask(ASK).cut.chat_jid, BULLION);
    assert_nothing_written(&r);
}

/// AT-FR-126-c: a 2nd settle on the same party/book makes a new ask; the first confirm is not reused.
#[test]
fn at_fr_126_c() {
    let r = rig_with(kg(60), cut_ask(kg(10), Some(SQOFF_MCX)));
    let (first, _) = r.settled();

    let mut ui = WriteCtx::new(Source::Wa, CUT_SENDER_X);
    ui.msg_id = Some("cut-msg-2".to_owned());
    let cut = QtyCut {
        qty: kg(5),
        sqoff_mcx_paise: SQOFF_MCX,
    };
    r.world.clear_writes();
    let second = run(r.svc.qty_cut(&ui, TRADE, None, cut)).unwrap();
    assert_ne!(second.id, ASK, "new ask id");
    assert_eq!(r.world.ask(second.id).state, AskState::Open);
    assert_eq!(r.world.ask(second.id).cut.trade_version, Version::new(4));
    assert_eq!(r.world.ask(second.id).cut.cut_sender, CUT_SENDER_X);
    // Until the new ask is answered: no settle writes at all.
    assert_zero_writes_since(&r);
    assert_eq!(r.world.tables().settlements.len(), 1);

    // Re-answering the first ask returns the first result; it never settles the 2nd cut.
    r.world.put_claim("answer-msg-2", 1, ClaimState::InProgress);
    match r.confirm("answer-msg-2", PREM_739).unwrap() {
        Confirmed::Stored(s, _) => assert_eq!(s.id, first.id),
        other => panic!("expected Stored, got {other:?}"),
    }
    assert_eq!(r.world.tables().settlements.len(), 1);

    // Only an answer to the new ask settles the 2nd cut.
    r.world.put_claim("answer-msg-3", 1, ClaimState::InProgress);
    let out = run(r
        .svc
        .confirm_in(&answer_ctx("answer-msg-3"), second.id, PREM_739.to_owned()))
    .unwrap();
    let Confirmed::Settled(s2, _) = out else {
        panic!("expected Settled, got {out:?}");
    };
    assert_ne!(s2.id, first.id);
    assert_eq!(s2.ask_id, second.id);
    assert_eq!(s2.qty, kg(5));
    assert_eq!(r.world.tables().settlements.len(), 2);
}

fn assert_zero_writes_since(r: &Rig) {
    for table in SETTLE_TABLES {
        assert_eq!(
            r.world.writes_to(table),
            0,
            "{table} written before the answer"
        );
    }
}

/// AT-FR-126-d: book 60, cut 35: settlement qty 35, P&L on 35 only, 25 stays open.
#[test]
fn at_fr_126_d() {
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    let (s, note) = r.settled();
    assert_eq!(s.qty, kg(35));
    assert_eq!(s.amount_rupee, 35_455, "35 x 1013, not 60 x 1013");
    assert_eq!(note.unwrap().qty, kg(35));
    assert_eq!(r.world.trade(TRADE).qty, kg(25), "remainder stays open");
}

/// AT-FR-126-e: cut > open, qty <= 0, or missing sq-off MCX: 0 writes.
#[test]
fn at_fr_126_e() {
    let cases = [
        ("cut > open", cut_ask(kg(70), Some(SQOFF_MCX))),
        ("qty = 0", cut_ask(Qty::from_e4(0), Some(SQOFF_MCX))),
        ("qty < 0", cut_ask(kg(-5), Some(SQOFF_MCX))),
        ("no sq-off MCX", cut_ask(kg(35), None)),
    ];
    for (name, ask) in cases {
        let r = rig_with(kg(60), ask);
        let err = r.confirm(KEY, PREM_739).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{name}");
        assert_nothing_written(&r);
        assert_eq!(r.world.trade(TRADE).qty, kg(60), "{name}: trade not cut");
        assert_eq!(r.world.ask(ASK).state, AskState::Open, "{name}");
    }
    // qty_cut refuses the same inputs before it opens an ask.
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    let ctx = WriteCtx::new(Source::Ui, "ui");
    for (qty, sqoff) in [
        (kg(70), SQOFF_MCX),
        (Qty::from_e4(0), SQOFF_MCX),
        (kg(-1), SQOFF_MCX),
        (kg(5), Money::from_paise(0)),
    ] {
        let cut = QtyCut {
            qty,
            sqoff_mcx_paise: sqoff,
        };
        let err = run(r.svc.qty_cut(&ctx, TRADE, None, cut)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }
    assert_nothing_written(&r);
}

/// Below the delivered quantity, M09 refuses with 2005 and the settle writes nothing.
#[test]
fn below_delivered_is_2005_with_zero_writes() {
    let mut r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    r.svc = {
        let world = r.world.clone();
        let mut values = HashMap::new();
        values.insert("default_issuer".to_owned(), "1".to_owned());
        Settle::new(
            SettlePorts {
                db: Arc::new(FakeDb {
                    world: world.clone(),
                }),
                settings: Arc::new(FakeSettings { values }),
                clock: Arc::new(TestClock {
                    now: UtcTime::from_unix_micros(NOV_10),
                }),
            },
            world.clone(),
            world.clone(),
            FakeCutter {
                world: world.clone(),
                delivered: kg(30),
            },
            test_hash as fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>,
            SettleConfig {
                bullion_jid: BULLION.to_owned(),
                delivery_jid: DELIVERY.to_owned(),
            },
        )
    };
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::ReleasedLocked);
    assert_nothing_written(&r);
    assert_eq!(r.world.ask(ASK).state, AskState::Open);
}

// ---------------------------------------------------------------- AT-FR-128

/// AT-FR-128-a: one LKS Delivery outbox row mentioning the cut sender X, never the confirmer Y.
#[test]
fn at_fr_128_a() {
    assert_ne!(CUT_SENDER_X, CONFIRMER_Y);
    let r = rig();
    let (s, note) = r.settled();
    let t = r.world.tables();
    assert_eq!(t.outbox.len(), 1);
    let post = &t.outbox[0];
    assert_eq!(post.chat_jid, DELIVERY, "target is LKS Delivery");
    assert_eq!(post.mentions, vec![CUT_SENDER_X.to_owned()]);
    assert!(!post.mentions.iter().any(|m| m == CONFIRMER_Y));
    assert_eq!(post.settlement, s.id);
    assert_eq!(post.note, note.map(|n| n.id));
}

/// AT-FR-128-b: no confirm / no settle: 0 posts, 0 writes.
#[test]
fn at_fr_128_b() {
    let r = rig();
    assert!(r.confirm(KEY, "null").is_err());
    assert_nothing_written(&r);
    assert_eq!(r.world.writes_to("outbox"), 0);

    // An EXPIRED ask settles nothing, so nothing is posted.
    let r = rig();
    lock(&r.world.state).committed.asks[0].state = AskState::Expired;
    assert!(r.confirm(KEY, PREM_739).is_err());
    assert_nothing_written(&r);
    assert_eq!(r.world.writes_to("outbox"), 0);
}

// ---------------------------------------------------------------- txn §5 rows

/// A 2nd member's answer or a replay after the settle returns the stored result: 1 settlement,
/// 1 note number, no new ask.
#[test]
fn replay_and_second_answer_return_stored_result() {
    let r = rig();
    let (s, note) = r.settled();
    let asks = r.world.tables().asks.len();
    r.world.clear_writes();
    r.world.put_claim("answer-msg-2", 1, ClaimState::InProgress);
    // A 2nd member's answer (new claim), then a replay of the first answer (its claim is DONE).
    for key in ["answer-msg-2", KEY] {
        match r.confirm(key, PREM_739).unwrap() {
            Confirmed::Stored(s2, n2) => {
                assert_eq!(s2, s, "{key}");
                assert_eq!(n2, note, "{key}");
            }
            other => panic!("{key}: expected Stored, got {other:?}"),
        }
    }
    let t = r.world.tables();
    assert_eq!(t.settlements.len(), 1);
    assert_eq!(t.numbers.len(), 1);
    assert_eq!(t.asks.len(), asks, "no new ask");
    assert_eq!(r.world.writes(), Vec::<&str>::new());
    // The port returns the same stored pair.
    r.world.put_claim("answer-msg-4", 1, ClaimState::InProgress);
    let (s3, n3) = run(SettleService::confirm(
        &r.svc,
        &answer_ctx("answer-msg-4"),
        ASK,
        PREM_739.to_owned(),
    ))
    .unwrap();
    assert_eq!((s3, n3), (s, note));
}

/// diff = 0: a settlement row, no note, no number.
#[test]
fn diff_zero_settles_without_note() {
    let r = rig();
    // 152000 + 1752 = 153752 = sell net.
    let (s, note) = match r.confirm(KEY, "175200").unwrap() {
        Confirmed::Settled(s, n) => (s, n),
        other => panic!("expected Settled, got {other:?}"),
    };
    assert_eq!(s.diff_per_kg, Money::from_paise(0));
    assert_eq!(s.amount_rupee, 0);
    assert!(note.is_none());
    let t = r.world.tables();
    assert_eq!(t.settlements.len(), 1);
    assert!(t.notes.is_empty());
    assert!(t.numbers.is_empty());
    assert_eq!(r.world.writes_to("series"), 0, "no number taken");
    let actions: Vec<&str> = t.events.iter().map(|e| e.event.action.as_str()).collect();
    assert_eq!(actions, ["settlement.settled"]);
    assert_eq!(t.outbox.len(), 1);
    assert_eq!(t.outbox[0].note, None);
}

/// A negative diff issues a CN (we pay).
#[test]
fn negative_diff_issues_cn() {
    let r = rig();
    // 152000 + 2752 = 154752: diff -1000/kg x 35 = -35,000.
    let (s, note) = match r.confirm(KEY, "275200").unwrap() {
        Confirmed::Settled(s, n) => (s, n),
        other => panic!("expected Settled, got {other:?}"),
    };
    assert_eq!(s.amount_rupee, -35_000);
    let note = note.unwrap();
    assert_eq!(note.kind, NoteKind::Cn);
    assert_eq!(note.direction, NoteDirection::Payable);
}

/// C-2: an F6 version mismatch rolls the settle back and opens a new ask; the old one EXPIRES.
#[test]
fn c2_version_mismatch_opens_new_ask() {
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    lock(&r.world.state)
        .committed
        .trades
        .get_mut(&TRADE)
        .unwrap()
        .version = Version::new(4);
    let new = match r.confirm(KEY, PREM_739).unwrap() {
        Confirmed::NewAsk(a) => a,
        other => panic!("expected NewAsk, got {other:?}"),
    };
    assert_ne!(new.id, ASK);
    assert_eq!(r.world.ask(ASK).state, AskState::Expired);
    let fresh = r.world.ask(new.id);
    assert_eq!(fresh.state, AskState::Open);
    assert_eq!(fresh.q_no, new.q_no);
    assert_eq!(fresh.cut.trade_version, Version::new(4));
    assert_eq!(fresh.cut.qty, kg(35));
    assert_eq!(fresh.cut.cut_sender, CUT_SENDER_X);
    assert_zero_writes(&r);
    assert_eq!(r.world.trade(TRADE).qty, kg(60), "no qty-down");
    assert_eq!(r.world.writes_to("allocation"), 0);

    // Through the port the new ask comes back as 2001 with its id.
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    lock(&r.world.state)
        .committed
        .trades
        .get_mut(&TRADE)
        .unwrap()
        .version = Version::new(4);
    let err = run(SettleService::confirm(
        &r.svc,
        &answer_ctx(KEY),
        ASK,
        PREM_739.to_owned(),
    ))
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let id = err.ask_id.unwrap();
    assert_ne!(id, ASK);
    assert_eq!(r.world.ask(id).state, AskState::Open);
}

/// C-2 CAS fail: 2010 and no new ask.
#[test]
fn c2_cas_fail_gives_2010_and_no_new_ask() {
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    {
        let mut st = lock(&r.world.state);
        st.committed.trades.get_mut(&TRADE).unwrap().version = Version::new(4);
        st.expire_misses = true;
    }
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::AskCasFailed);
    let t = r.world.tables();
    assert_eq!(t.asks.len(), 1, "no new ask");
    assert_eq!(r.world.ask(ASK).state, AskState::Open, "rolled back");
    assert_eq!(r.world.writes_to("series"), 0, "no q_no taken");
    assert_zero_writes(&r);
}

/// An answer to an EXPIRED ask writes nothing.
#[test]
fn expired_ask_answer_writes_nothing() {
    let r = rig();
    lock(&r.world.state).committed.asks[0].state = AskState::Expired;
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::AskCasFailed);
    assert_nothing_written(&r);
    assert_eq!(r.world.ask(ASK).state, AskState::Expired);
    assert_eq!(r.world.trade(TRADE).qty, kg(35));
}

/// A FAILED (or someone else's) claim: 2008, 0 writes, the ask stays OPEN.
#[test]
fn failed_claim_writes_nothing() {
    let r = rig();
    r.world.put_claim(KEY, 1, ClaimState::Failed);
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
    assert_nothing_written(&r);
    assert_eq!(r.world.ask(ASK).state, AskState::Open);

    // A DONE claim only ever returns a stored result; with none stored it writes nothing.
    let r = rig();
    r.world.put_claim(KEY, 1, ClaimState::Done);
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
    assert_nothing_written(&r);

    // No claim key on the answer: no fence, no settle.
    let r = rig();
    let ctx = WriteCtx::new(Source::Wa, CONFIRMER_Y);
    let err = run(r.svc.confirm_in(&ctx, ASK, PREM_739.to_owned())).unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_nothing_written(&r);
}

/// `settle_dup_key` conflict: 2009, rollback, no number; the ask stays OPEN.
#[test]
fn settle_dup_key_conflict_is_2009_no_number() {
    let r = rig();
    lock(&r.world.state).dup_key_taken = true;
    let err = r.confirm(KEY, PREM_739).unwrap_err();
    assert_eq!(err.code, ErrorCode::SettleDupHeld);
    let t = r.world.tables();
    assert!(t.settlements.is_empty());
    assert!(t.notes.is_empty());
    assert!(t.numbers.is_empty());
    assert!(t.outbox.is_empty());
    assert_eq!(r.world.writes_to("note_number"), 0);
    assert_eq!(r.world.ask(ASK).state, AskState::Open);
    assert_eq!(r.world.trade(TRADE).qty, kg(35), "qty-down rolled back");
}

/// Settlement reads go through the store.
#[test]
fn settlement_get_and_list() {
    let r = rig();
    let (s, _) = r.settled();
    assert_eq!(run(r.svc.settlement_get(s.id)).unwrap(), s);
    assert_eq!(run(r.svc.settlement_list()).unwrap(), vec![s]);
    let err = run(r.svc.settlement_get(SettlementId::new(1))).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

/// qty_cut opens only the `settle_prem` ask (FR-5): q_no from the Q series, no business write.
#[test]
fn qty_cut_opens_ask_only() {
    let r = rig_with(kg(60), cut_ask(kg(35), Some(SQOFF_MCX)));
    let mut ctx = WriteCtx::new(Source::Wa, CUT_SENDER_X);
    ctx.msg_id = Some("cut-msg-9".to_owned());
    let cut = QtyCut {
        qty: kg(20),
        sqoff_mcx_paise: SQOFF_MCX,
    };
    let a: AskRef = run(r.svc.qty_cut(&ctx, TRADE, Some(Version::new(3)), cut)).unwrap();
    assert_eq!(a.q_no, "Q-001");
    let rec = r.world.ask(a.id);
    assert_eq!(rec.cut.chat_jid, BULLION);
    assert_eq!(rec.cut.cut_msg_id.as_deref(), Some("cut-msg-9"));
    assert_eq!(rec.cut.qty, kg(20));
    assert_eq!(rec.cut.sqoff_mcx, Some(SQOFF_MCX));
    assert_eq!(rec.cut.sell_net, SELL_NET);
    assert_zero_writes(&r);
    assert_eq!(r.world.trade(TRADE).qty, kg(60));

    let err = run(r.svc.qty_cut(&ctx, TRADE, Some(Version::new(2)), cut)).unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
}
