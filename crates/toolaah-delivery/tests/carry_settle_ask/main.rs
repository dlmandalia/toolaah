//! U2.56 M18 `carry_settle_ask` tests: the SQL ask hook, the settle and carry picks, the F8 paths,
//! the filling-delivery expiry and the migration texts (FR-56, FR-158, FR-159, FR-162;
//! 04-lld/10-delta-v053-txn.md §2, §3, §8). Every test name starts with `carry_settle_ask_`, so
//! `cargo test -p toolaah-delivery -- carry_settle_ask` selects them all.
//!
//! The ports are fakes over one in-memory [`World`]: a transaction stages a copy, `commit` writes it
//! back, and dropping it rolls back. Every statement, port call and commit is recorded in order.
//! `pg` (feature `postgres`) runs the WA fence on a real schema.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod expiry;
mod hook;
mod migrations;
mod paths;
mod pg;
mod picks;
mod refusals;

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_delivery::carry_settle_ask::{
    ASK_ANSWER_CAS_SQL, ASK_INSERT_SQL, ASK_OPEN_EXISTS_SQL, ASK_OPEN_READ_SQL, ASK_OUTBOX_SQL,
    ASK_SERIES_BUMP_SQL, ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, CarrySettlePicks,
    EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL, MSG_CLAIM_FENCE_SQL, NOTE_OUTBOX_SQL, PENDING_READ_SQL,
    PickChannel, PickReq, SettleClient, SettleRates, ShortPickError, ShortSettleIssue,
    ShortSettleNote, ShortSettleNoteOutcome, StepMode, TRADE_LOCK_SQL,
};
use toolaah_delivery::extra_short::closed_short_stamp::SETTLE_CLOSED_SHORT_STAMP_SQL;
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, Ledger, Mono, NewEvent, Param, Side, Source, StoredResult,
    Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, CommodityId, EventSeq, Money, PartyId, Qty, TradeId};

/// Runs a future that never waits; every fake future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const T1: TradeId = TradeId::new(42);
pub const JID: &str = "120363000000000001@g.us";
pub const AT: UtcTime = UtcTime::from_unix_micros(1_764_000_000_000_000);
/// 0.2 kg pending short.
pub const PENDING: i64 = 2_000;
pub const DAY_RATE: Money = Money::from_paise(9_050_000);
pub const BOOKED_RATE: Money = Money::from_paise(9_000_000);

// Test-only statements the fake ports run through the caller's `Tx`, so they stage and roll back
// with it and appear in the recorded order.
pub const FAKE_FINISH: &str = "fake: Idem::finish";
pub const FAKE_APPEND: &str = "fake: Ledger::append";
pub const FAKE_SERIES: &str = "fake: note series upsert + lock";
pub const FAKE_NOTE: &str = "fake: note insert";
pub const FAKE_NOTE_NUMBER: &str = "fake: note_number insert";

/// One recorded call, in order.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)] // `Append` keeps the whole event for the assertions.
pub enum Call {
    Begin,
    Sql(&'static str, Vec<Param>),
    Commit,
    Claim(String),
    Note { stamped: bool, pending: i64 },
    Append(NewEvent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRow {
    pub id: i64,
    pub trade_id: i64,
    pub state: &'static str,
    pub q_no: String,
    pub short_qty_e4: i64,
    pub answer: Option<String>,
}

/// Committed (or, inside a transaction, staged) database state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub series_exists: bool,
    pub next_no: i64,
    pub trade_version: i64,
    pub pending: i64,
    pub stamped: bool,
    pub attempt_id: i64,
    pub asks: Vec<AskRow>,
    pub outbox: Vec<String>,
    pub events: Vec<(String, String)>,
    pub notes: u32,
    pub done: HashMap<String, String>,
}

impl World {
    /// Trade `T1` (version 1) with `PENDING` short and one OPEN ask, id 1.
    pub fn with_open_ask() -> World {
        let mut w = World {
            series_exists: true,
            next_no: 2,
            trade_version: 1,
            pending: PENDING,
            attempt_id: 1,
            ..World::default()
        };
        w.asks.push(AskRow {
            id: 1,
            trade_id: T1.get(),
            state: "OPEN",
            q_no: "Q-001".into(),
            short_qty_e4: PENDING,
            answer: None,
        });
        w
    }
}

/// Shared fake state: the committed world, the call log and forced statement results.
#[derive(Default)]
pub struct Shared {
    pub world: World,
    pub log: Vec<Call>,
    /// Forced row counts / values for the next run of a statement.
    pub force: HashMap<&'static str, VecDeque<Forced>>,
}

#[derive(Clone, Debug)]
pub enum Forced {
    Rows(u64),
    Value(Option<i64>),
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<Shared>>);

impl Fake {
    pub fn new(world: World) -> Fake {
        Fake(Arc::new(Mutex::new(Shared {
            world,
            ..Shared::default()
        })))
    }

    pub fn world(&self) -> World {
        self.0.lock().unwrap().world.clone()
    }

    pub fn log(&self) -> Vec<Call> {
        self.0.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.0.lock().unwrap().log.clear();
    }

    pub fn force(&self, sql: &'static str, f: Forced) {
        self.0
            .lock()
            .unwrap()
            .force
            .entry(sql)
            .or_default()
            .push_back(f);
    }

    fn take_forced(&self, sql: &'static str) -> Option<Forced> {
        self.0
            .lock()
            .unwrap()
            .force
            .get_mut(sql)
            .and_then(VecDeque::pop_front)
    }

    fn push(&self, c: Call) {
        self.0.lock().unwrap().log.push(c);
    }

    pub fn tx_box(&self) -> Box<dyn Tx> {
        self.push(Call::Begin);
        Box::new(FakeTx {
            fake: self.clone(),
            staged: self.world(),
        })
    }

    pub fn picks(&self, outcome: NoteMode) -> CarrySettlePicks {
        CarrySettlePicks::new(
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(FakeNote {
                fake: self.clone(),
                mode: outcome,
            }),
        )
    }

    /// The SQL texts run, in order, without params.
    pub fn sqls(&self) -> Vec<&'static str> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Sql(s, _) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn commits(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Commit).count()
    }

    pub fn begins(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Begin).count()
    }

    pub fn appends(&self) -> Vec<NewEvent> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Append(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    pub fn note_calls(&self) -> usize {
        self.log()
            .iter()
            .filter(|c| matches!(c, Call::Note { .. }))
            .count()
    }
}

/// Maps a recorded statement to its `lock_order.txt` slot; unlocked reads map to `None`.
pub fn slot(sql: &str) -> Option<(&'static str, StepMode)> {
    Some(match sql {
        s if s == MSG_CLAIM_FENCE_SQL => ("msg_claim", StepMode::ForUpdate),
        s if s == TRADE_LOCK_SQL => ("trade", StepMode::ForUpdate),
        s if s == SETTLE_CLOSED_SHORT_STAMP_SQL => ("trade", StepMode::Update),
        s if s == ASK_SERIES_UPSERT_SQL => ("series", StepMode::Insert),
        s if s == ASK_SERIES_LOCK_SQL || s == FAKE_SERIES => ("series", StepMode::ForUpdate),
        s if s == ASK_SERIES_BUMP_SQL => ("series", StepMode::Update),
        s if s == FAKE_NOTE => ("note", StepMode::Insert),
        s if s == FAKE_NOTE_NUMBER => ("note_number", StepMode::Insert),
        s if s == ASK_INSERT_SQL => ("ask", StepMode::Insert),
        s if s == ASK_ANSWER_CAS_SQL || s == EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL => {
            ("ask", StepMode::Update)
        }
        s if s == ASK_OUTBOX_SQL || s == NOTE_OUTBOX_SQL => ("outbox", StepMode::Insert),
        s if s == FAKE_APPEND => ("ledger_head", StepMode::Append),
        _ => return None,
    })
}

/// The recorded slot sequence with consecutive repeats folded (several outbox rows or appends).
pub fn slot_path(fake: &Fake) -> Vec<(&'static str, StepMode)> {
    let mut out: Vec<(&'static str, StepMode)> = Vec::new();
    for s in fake.sqls() {
        if let Some(step) = slot(s)
            && out.last() != Some(&step)
        {
            out.push(step);
        }
    }
    out
}

fn text(p: &Param) -> String {
    match p {
        Param::Text(t) => t.to_string(),
        Param::I64(i) => i.to_string(),
        Param::Bool(b) => b.to_string(),
    }
}

fn int(p: Option<&Param>) -> i64 {
    match p {
        Some(Param::I64(i)) => *i,
        Some(Param::Text(t)) => t.parse().unwrap_or(-1),
        _ => -1,
    }
}

pub struct FakeTx {
    fake: Fake,
    staged: World,
}

impl FakeTx {
    fn run(&mut self, sql: &'static str, p: &[Param]) -> (u64, Option<i64>) {
        let w = &mut self.staged;
        match sql {
            s if s == ASK_SERIES_UPSERT_SQL => {
                if w.series_exists {
                    (0, None)
                } else {
                    w.series_exists = true;
                    w.next_no = 1;
                    (1, None)
                }
            }
            s if s == ASK_SERIES_LOCK_SQL => (1, w.series_exists.then_some(w.next_no)),
            s if s == ASK_SERIES_BUMP_SQL => {
                w.next_no += 1;
                (1, None)
            }
            s if s == ASK_OPEN_EXISTS_SQL => {
                let t = int(p.first());
                let id = w
                    .asks
                    .iter()
                    .find(|a| a.trade_id == t && a.state == "OPEN")
                    .map(|a| a.id);
                (u64::from(id.is_some()), id)
            }
            s if s == ASK_INSERT_SQL => {
                let t = int(p.get(2));
                if w.asks.iter().any(|a| a.trade_id == t && a.state == "OPEN") {
                    return (0, None);
                }
                let id = i64::try_from(w.asks.len()).unwrap() + 1;
                w.asks.push(AskRow {
                    id,
                    trade_id: t,
                    state: "OPEN",
                    q_no: p.first().map(text).unwrap_or_default(),
                    short_qty_e4: int(p.get(3)),
                    answer: None,
                });
                (1, None)
            }
            s if s == ASK_OUTBOX_SQL || s == NOTE_OUTBOX_SQL => {
                w.outbox
                    .push(p.iter().map(text).collect::<Vec<_>>().join("|"));
                (1, None)
            }
            s if s == MSG_CLAIM_FENCE_SQL => (1, Some(w.attempt_id)),
            s if s == TRADE_LOCK_SQL => (1, Some(w.trade_version)),
            s if s == ASK_OPEN_READ_SQL => {
                let (id, t) = (int(p.first()), int(p.get(1)));
                let hit = w
                    .asks
                    .iter()
                    .any(|a| a.id == id && a.trade_id == t && a.state == "OPEN");
                (u64::from(hit), hit.then_some(id))
            }
            s if s == PENDING_READ_SQL => (1, Some(w.pending)),
            s if s == SETTLE_CLOSED_SHORT_STAMP_SQL => {
                if w.stamped {
                    (0, None)
                } else {
                    w.stamped = true;
                    w.pending = 0;
                    w.trade_version += 1;
                    (1, None)
                }
            }
            s if s == ASK_ANSWER_CAS_SQL => {
                let id = int(p.first());
                match w.asks.iter_mut().find(|a| a.id == id && a.state == "OPEN") {
                    Some(a) => {
                        a.state = "ANSWERED";
                        a.answer = p.get(1).map(text);
                        (1, None)
                    }
                    None => (0, None),
                }
            }
            s if s == EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL => {
                let t = int(p.first());
                let mut n = 0;
                for a in w
                    .asks
                    .iter_mut()
                    .filter(|a| a.trade_id == t && a.state == "OPEN")
                {
                    a.state = "EXPIRED";
                    n += 1;
                }
                (n, None)
            }
            s if s == FAKE_FINISH => {
                w.done.insert(text(&p[0]), text(&p[1]));
                (1, None)
            }
            s if s == FAKE_APPEND => {
                w.events.push((text(&p[0]), text(&p[1])));
                (1, None)
            }
            s if s == FAKE_NOTE => {
                w.notes += 1;
                (1, None)
            }
            s if s == FAKE_SERIES || s == FAKE_NOTE_NUMBER => (1, None),
            other => panic!("unexpected SQL: {other}"),
        }
    }

    fn step(&mut self, sql: &'static str, p: &[Param]) -> (u64, Option<i64>) {
        self.fake.push(Call::Sql(sql, p.to_vec()));
        let out = self.run(sql, p);
        match self.fake.take_forced(sql) {
            Some(Forced::Rows(n)) => (n, out.1),
            Some(Forced::Value(v)) => (out.0, v),
            None => out,
        }
    }
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut s = self.fake.0.lock().unwrap();
        s.log.push(Call::Commit);
        s.world = self.staged;
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        Ok(self.step(sql, params).0)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        Ok(self.step(sql, params).1)
    }
}

#[async_trait]
impl Db for Fake {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(self.tx_box())
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Idem for Fake {
    async fn claim(&self, key: &str, _t0: Mono) -> Result<Claim, Error> {
        self.push(Call::Claim(key.to_owned()));
        let w = self.world();
        Ok(match w.done.get(key) {
            Some(r) => Claim::Done(stored_200(r)),
            None => Claim::InProgress {
                lease: Mono::from_duration(std::time::Duration::from_secs(60)),
                attempt_id: i32::try_from(w.attempt_id).unwrap(),
            },
        })
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        assert_eq!(result.http_status, Some(200));
        assert_eq!(i64::from(attempt_id), self.world().attempt_id);
        tx.execute(
            FAKE_FINISH,
            &[
                Param::Text(key.to_owned().into()),
                Param::Text(result.result.unwrap_or_default().into()),
            ],
        )
        .await
        .map(|_| ())
    }

    async fn cas_takeover(&self, _key: &str) -> Result<Option<i32>, Error> {
        unreachable!("not used by the picks")
    }

    async fn sweep(&self) -> Result<u32, Error> {
        unreachable!("not used by the picks")
    }

    fn dup_key(
        &self,
        _party_id: PartyId,
        _commodity_id: CommodityId,
        _qty: Qty,
        _premium_paise: Option<Money>,
        _trade_day: toolaah_ports::IstDate,
    ) -> [u8; 32] {
        unreachable!("not used by the picks")
    }

    async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
        unreachable!("not used by the picks")
    }
}

#[async_trait]
impl Ledger for Fake {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        self.push(Call::Append(event.clone()));
        tx.execute(
            FAKE_APPEND,
            &[
                Param::Text(event.action.clone().into()),
                Param::Text(event.after.clone().unwrap_or_default().into()),
            ],
        )
        .await?;
        Ok(EventSeq::new(1))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        unreachable!("the picks never reverse")
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        unreachable!("not used by the picks")
    }
}

/// What the fake U2.57 note seam returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteMode {
    Issued,
    ZeroDiff,
    NotStamped,
}

pub struct FakeNote {
    fake: Fake,
    mode: NoteMode,
}

#[async_trait]
impl ShortSettleNote for FakeNote {
    async fn issue(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &ShortSettleIssue,
    ) -> Result<ShortSettleNoteOutcome, Error> {
        self.fake.push(Call::Note {
            stamped: req.stamped,
            pending: req.pending.e4(),
        });
        assert_eq!(req.rates, rates());
        assert_eq!(req.client, client());
        Ok(match self.mode {
            NoteMode::NotStamped => ShortSettleNoteOutcome::NotStamped,
            NoteMode::ZeroDiff => ShortSettleNoteOutcome::ZeroDiff {
                sign_rule: "deliverer_pays",
            },
            NoteMode::Issued => {
                tx.execute(FAKE_SERIES, &[]).await?;
                tx.execute(FAKE_NOTE, &[]).await?;
                tx.execute(FAKE_NOTE_NUMBER, &[]).await?;
                let mut ev = NewEvent::new(
                    AT,
                    "ui",
                    Source::Ui,
                    "note.issue",
                    "note",
                    "9",
                    toolaah_types::Version::INITIAL,
                );
                ev.after = Some(r#"{"note_number":"CN-1"}"#.into());
                ShortSettleNoteOutcome::Issued {
                    sign_rule: "client_pays",
                    events: vec![ev],
                    outbox: vec![("render".into(), r#"{"note_id":9}"#.into())],
                }
            }
        })
    }
}

pub fn rates() -> SettleRates {
    SettleRates {
        day_rate: DAY_RATE,
        booked_rate: BOOKED_RATE,
        rate_basis: Qty::from_e4(10_000),
    }
}

pub fn client() -> SettleClient {
    SettleClient {
        side: Side::Buy,
        party: PartyId::new(5),
        booking_serial: 17,
    }
}

pub fn req(key: &str, channel: PickChannel) -> PickReq {
    req_for(key, channel, AskId::new(1))
}

pub fn req_for(key: &str, channel: PickChannel, ask: AskId) -> PickReq {
    let ctx = match channel {
        PickChannel::Wa => {
            let mut c = WriteCtx::new(Source::Wa, "919800000002");
            c.msg_id = Some(format!("wamid.{key}"));
            c
        }
        PickChannel::Ui => WriteCtx::new(Source::Ui, "ui"),
    };
    PickReq {
        trade_id: T1,
        ask_id: ask,
        key: key.to_owned(),
        ctx,
        channel,
        at: AT,
        t0: Mono::from_duration(std::time::Duration::ZERO),
    }
}

/// `StoredResult` is `#[non_exhaustive]`: the 200 result with `body`.
pub fn stored_200(body: &str) -> StoredResult {
    let mut r = StoredResult::default();
    r.http_status = Some(200);
    r.result = Some(body.to_owned());
    r
}

/// Asserts `e` is the 2030 refusal.
pub fn assert_refused(r: Result<StoredResult, ShortPickError>) {
    match r {
        Err(e @ ShortPickError::Refused) => {
            assert_eq!(ShortPickError::CODE, 2030);
            assert_eq!(ShortPickError::NAME, "SHORT_PICK_REFUSED");
            assert_eq!(ShortPickError::HTTP_STATUS, 409);
            assert_eq!(e.code(), 2030);
            assert_eq!(e.name(), "SHORT_PICK_REFUSED");
        }
        other => panic!("expected 2030 SHORT_PICK_REFUSED, got {other:?}"),
    }
}

/// Asserts the refusal left the committed world as it was, with no commit and no append.
pub fn assert_zero_writes(fake: &Fake, before: &World) {
    assert_eq!(&fake.world(), before, "a refusal commits nothing");
    assert_eq!(fake.commits(), 0, "no commit on a refusal");
    assert!(fake.appends().is_empty(), "no append on a refusal");
}

pub fn port_err(r: Result<StoredResult, ShortPickError>) -> ErrorCode {
    match r {
        Err(ShortPickError::Port(e)) => e.code,
        other => panic!("expected a port error, got {other:?}"),
    }
}
