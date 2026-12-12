//! U2.27 lock-order test (04-lld/05-delta-v027-txn.md §1, §2, §4): the confirm, C-2 new-ask, note
//! edit and note cancel paths, recorded through a fake store, pass the canonical-order checker;
//! hand-built broken variants fail it.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, Notes, NumberRef, SeriesRow};
use toolaah_notes::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, Confirmed, CutAsk, Cutter, DeliveryPost, Hash32,
    Head, LOCK_ORDER, LockKind, LockStep, Settle, SettleConfig, SettlePorts, SettleStore, TradeRow,
    check_lock_order, check_new_ask_order,
};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NewEvent, Note, NoteDirection, NoteFilter, NoteId,
    NoteKind, NoteStatus, Setting, Settings, Settlement, SettlementId, Source, Tx, UtcTime,
    WriteCtx,
};
use toolaah_types::{AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version};

use LockKind::{ForUpdate, Insert, Share, Update};

// ---------------------------------------------------------------- recording fake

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

const CLAIM: i64 = 1;
const TRADE: TradeId = TradeId::new(100);
const ALLOCS: [i64; 2] = [201, 202];
const NOTE_SERIES: i64 = 300;
const Q_SERIES: i64 = 301;
const SETTLEMENT: i64 = 400;
const OLD_NOTE: i64 = 500;
const NEW_NOTE: i64 = 501;
const OLD_NUMBER: i64 = 600;
const NEW_NUMBER: i64 = 601;
const ASK: AskId = AskId::new(700);
const NEW_ASK: i64 = 701;
const HEAD: i64 = 1;

/// Lock acquisitions per transaction, in call order; `Db::tx` starts a new one.
#[derive(Default)]
struct Trace {
    txns: Vec<Vec<LockStep>>,
    /// `trade.version` the fake returns under the trade lock; 3 matches the ask (no C-2).
    trade_version: i32,
}

fn lock(t: &Mutex<Trace>) -> MutexGuard<'_, Trace> {
    t.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
struct Recorder {
    trace: Arc<Mutex<Trace>>,
}

impl Recorder {
    fn with_version(v: i32) -> Recorder {
        let r = Recorder::default();
        lock(&r.trace).trade_version = v;
        r
    }

    fn step(&self, table: &'static str, id: i64, kind: LockKind) {
        let mut t = lock(&self.trace);
        if t.txns.is_empty() {
            t.txns.push(Vec::new());
        }
        if let Some(last) = t.txns.last_mut() {
            last.push(LockStep::new(table, id, kind));
        }
    }

    fn txns(&self) -> Vec<Vec<LockStep>> {
        lock(&self.trace).txns.clone()
    }
}

fn ask() -> CutAsk {
    CutAsk {
        trade: TRADE,
        trade_version: Version::new(3),
        party: PartyId::new(9),
        booking_serial: 42,
        qty: Qty::from_e4(350_000),
        sell_net: Money::from_paise(15_375_200),
        sqoff_mcx: Some(Money::from_paise(15_200_000)),
        cut_msg_id: Some("cut-msg".to_owned()),
        cut_sender: "x@s.whatsapp.net".to_owned(),
        chat_jid: "bullion@g.us".to_owned(),
    }
}

impl SettleStore for Recorder {
    async fn ask_get(&self, _ask: AskId) -> Result<Option<CutAsk>, Error> {
        Ok(Some(ask()))
    }

    async fn trade_get(&self, _trade: TradeId) -> Result<Option<TradeRow>, Error> {
        Err(Error::new(ErrorCode::Internal, "not on these paths"))
    }

    async fn settlement_get(&self, _id: SettlementId) -> Result<Option<Settlement>, Error> {
        Ok(None)
    }

    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error> {
        Ok(Vec::new())
    }

    async fn claim_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _key: &str,
    ) -> Result<Option<ClaimRow>, Error> {
        self.step("msg_claim", CLAIM, ForUpdate);
        Ok(Some(ClaimRow {
            attempt_id: 1,
            state: ClaimState::InProgress,
        }))
    }

    async fn trade_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        self.step("trade", TRADE.get(), ForUpdate);
        Ok(Some(TradeRow {
            version: Version::new(lock(&self.trace).trade_version),
            qty: Qty::from_e4(600_000),
            party: PartyId::new(9),
            booking_serial: 42,
            sell_net: Money::from_paise(15_375_200),
        }))
    }

    /// Plain SELECT, no lock.
    async fn stored(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ask: AskId,
    ) -> Result<Option<(Settlement, Option<Note>)>, Error> {
        Ok(None)
    }

    /// Plain SELECT, no lock.
    async fn ask_state(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ask: AskId,
    ) -> Result<Option<AskState>, Error> {
        Ok(Some(AskState::Open))
    }

    async fn settlement_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _settlement: &Settlement,
    ) -> Result<SettlementId, Error> {
        self.step("settlement", SETTLEMENT, Insert);
        Ok(SettlementId::new(SETTLEMENT))
    }

    async fn ask_answer(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        self.step("ask", ask.get(), Update);
        Ok(1)
    }

    async fn claim_done(
        &self,
        _tx: &mut Box<dyn Tx>,
        _key: &str,
        _attempt_id: i32,
        _settlement: SettlementId,
    ) -> Result<u64, Error> {
        self.step("msg_claim", CLAIM, Update);
        Ok(1)
    }

    async fn head_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<Head, Error> {
        self.step("ledger_head", HEAD, ForUpdate);
        Ok(Head {
            seq: EventSeq::new(0),
            hash: [0; 32],
        })
    }

    /// RT2: the `event` table is not in the lock list and the outbox insert takes no row lock
    /// that orders against it (txn §1, §3).
    async fn head_write(
        &self,
        _tx: &mut Box<dyn Tx>,
        _events: &[ChainedEvent],
        _post: &DeliveryPost,
    ) -> Result<(), Error> {
        Ok(())
    }

    async fn ask_series_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<SeriesRow, Error> {
        self.step("series", Q_SERIES, ForUpdate);
        Ok(SeriesRow {
            id: Q_SERIES,
            next_no: 12,
        })
    }

    async fn ask_expire(&self, _tx: &mut Box<dyn Tx>, ask: AskId) -> Result<u64, Error> {
        self.step("ask", ask.get(), Update);
        Ok(1)
    }

    async fn ask_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _q_no: &str,
        _ask: &CutAsk,
    ) -> Result<AskId, Error> {
        self.step("ask", NEW_ASK, Insert);
        Ok(AskId::new(NEW_ASK))
    }
}

impl Cutter for Recorder {
    /// M09 `cut_qty`: allocation rows `ORDER BY id FOR UPDATE`, then the trade qty update.
    async fn cut(&self, _tx: &mut Box<dyn Tx>, trade: TradeId, _qty: Qty) -> Result<Qty, Error> {
        for id in ALLOCS {
            self.step("allocation", id, ForUpdate);
        }
        for id in ALLOCS {
            self.step("allocation", id, Update);
        }
        self.step("trade", trade.get(), Update);
        Ok(Qty::from_e4(250_000))
    }
}

fn issued_note() -> NoteRecord {
    NoteRecord {
        note: Note {
            id: NoteId::new(OLD_NOTE),
            issuer: IssuerId::new(1),
            fy: "26-27".to_owned(),
            settlement_id: Some(SettlementId::new(SETTLEMENT)),
            version: Version::INITIAL,
            supersedes: None,
            reverses: None,
            note_date: IstDate::from_utc(UtcTime::from_unix_micros(NOV_10)),
            kind: NoteKind::Dn,
            party: PartyId::new(9),
            booking_serial: 42,
            reason: None,
            qty: Qty::from_e4(350_000),
            booked_mcx: Money::from_paise(15_375_200),
            sqoff_mcx: Money::from_paise(15_273_900),
            diff_per_kg: Money::from_paise(101_300),
            amount_rupee: 35_455,
            direction: NoteDirection::Receivable,
            source: Source::Wa,
            note_number: Some("DN/26-27/1".to_owned()),
            status: NoteStatus::Issued,
        },
        round_off: Money::from_paise(0),
    }
}

impl NoteStore for Recorder {
    /// Plain SELECT, no lock.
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
        _issuer: IssuerId,
        _kind: NoteKind,
        _fy: &str,
        _seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        self.step("series", NOTE_SERIES, ForUpdate);
        Ok(SeriesRow {
            id: NOTE_SERIES,
            next_no: 1,
        })
    }

    async fn series_advance(
        &self,
        _tx: &mut Box<dyn Tx>,
        series_id: i64,
        _n: i32,
    ) -> Result<(), Error> {
        self.step("series", series_id, Update);
        Ok(())
    }

    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        self.step("note", NEW_NOTE, Insert);
        Ok(NoteId::new(NEW_NOTE))
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _number: NumberRef,
        _note: NoteId,
    ) -> Result<(), Error> {
        self.step("note_number", NEW_NUMBER, Insert);
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        self.step("note", id.get(), ForUpdate);
        Ok(Some(LockedNote {
            record: issued_note(),
            number: Some(NumberRef {
                series_id: NOTE_SERIES,
                n: 1,
                rev: 0,
            }),
        }))
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, id: NoteId) -> Result<u64, Error> {
        self.step("note", id.get(), Update);
        Ok(1)
    }

    /// Plain SELECT under the note lock.
    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<i16, Error> {
        Ok(0)
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<u64, Error> {
        self.step("note_number", OLD_NUMBER, Update);
        Ok(1)
    }

    async fn note_get(&self, _id: NoteId) -> Result<Option<NoteRecord>, Error> {
        Ok(None)
    }

    async fn note_list(&self, _filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        Ok(Vec::new())
    }
}

struct NoopTx;

#[async_trait]
impl Tx for NoopTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }
}

struct RecDb {
    rec: Recorder,
}

#[async_trait]
impl Db for RecDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        lock(&self.rec.trace).txns.push(Vec::new());
        Ok(Box::new(NoopTx))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

struct FakeSettings;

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

/// 2026-11-10 11:30 IST.
const NOV_10: i64 = 1_794_290_400_000_000;

struct TestClock;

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

fn zero_hash(_prev: &Hash32, _seq: EventSeq, _event: &NewEvent) -> Result<Hash32, Error> {
    Ok([0; 32])
}

fn ports(rec: &Recorder) -> SettlePorts {
    SettlePorts {
        db: Arc::new(RecDb { rec: rec.clone() }),
        settings: Arc::new(FakeSettings),
        clock: Arc::new(TestClock),
    }
}

/// Runs one confirm through `Settle` and returns the recorded transactions.
fn record_confirm(trade_version: i32) -> (Confirmed, Vec<Vec<LockStep>>) {
    let rec = Recorder::with_version(trade_version);
    let svc = Settle::new(
        ports(&rec),
        rec.clone(),
        rec.clone(),
        rec.clone(),
        zero_hash as fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>,
        SettleConfig {
            bullion_jid: "bullion@g.us".to_owned(),
            delivery_jid: "delivery@g.us".to_owned(),
        },
    );
    let mut ctx = WriteCtx::new(Source::Wa, "y@s.whatsapp.net");
    ctx.msg_id = Some("answer".to_owned());
    let out = run(svc.confirm_in(&ctx, ASK, "73900".to_owned())).unwrap();
    (out, rec.txns())
}

/// Runs U2.26 `edit_in` / `cancel_in` inside the txn §2 edit/cancel frame: fence and
/// `settlement FOR SHARE` before, claim DONE and the head after (U2.26 runs no fence or head).
fn record_note_path(cancel: bool) -> Vec<LockStep> {
    let rec = Recorder::default();
    let notes = Notes::new(
        Arc::new(RecDb { rec: rec.clone() }),
        Arc::new(FakeSettings),
        Arc::new(TestClock),
        rec.clone(),
    );
    let mut tx: Box<dyn Tx> = run(RecDb { rec: rec.clone() }.tx()).unwrap();
    rec.step("msg_claim", CLAIM, ForUpdate);
    rec.step("settlement", SETTLEMENT, Share);
    let id = NoteId::new(OLD_NOTE);
    if cancel {
        run(notes.cancel_in(&mut tx, id, Version::INITIAL)).unwrap();
    } else {
        run(notes.edit_in(&mut tx, id, Version::INITIAL, None)).unwrap();
    }
    rec.step("msg_claim", CLAIM, Update);
    rec.step("ledger_head", HEAD, ForUpdate);
    let txns = rec.txns();
    assert_eq!(txns.len(), 1);
    txns.into_iter().next().unwrap()
}

fn tables(steps: &[LockStep]) -> Vec<&'static str> {
    steps.iter().map(|s| s.table).collect()
}

// ---------------------------------------------------------------- tests

/// The confirm, C-2 new-ask, note edit and note cancel paths all keep the canonical order;
/// broken variants of each fail.
#[test]
fn lock_order_confirm_edit_cancel() {
    // (a) confirm: one txn, recorded through `Settle::confirm_in`.
    let (out, txns) = record_confirm(3);
    assert!(matches!(out, Confirmed::Settled(..)), "{out:?}");
    assert_eq!(txns.len(), 1, "one confirm txn");
    let confirm = &txns[0];
    check_lock_order(confirm).unwrap();
    assert_eq!(
        tables(confirm),
        [
            "msg_claim",
            "trade",
            "allocation",
            "allocation",
            "allocation",
            "allocation",
            "trade",
            "series",
            "settlement",
            "series",
            "series",
            "note",
            "note_number",
            "ask",
            "msg_claim",
            "ledger_head",
        ]
    );

    // (b) C-2: the F6 mismatch rolls the settle back, then the new-ask txn runs alone.
    let (out, txns) = record_confirm(4);
    assert!(matches!(out, Confirmed::NewAsk(_)), "{out:?}");
    assert_eq!(txns.len(), 2, "settle txn, then the C-2 txn");
    assert_eq!(tables(&txns[0]), ["msg_claim", "trade"]);
    let c2 = &txns[1];
    check_new_ask_order(c2).unwrap();
    assert_eq!(
        c2,
        &[
            LockStep::new("msg_claim", CLAIM, ForUpdate),
            LockStep::new("series", Q_SERIES, ForUpdate),
            LockStep::new("ask", ASK.get(), Update),
            LockStep::new("ask", NEW_ASK, Insert),
            LockStep::new("series", Q_SERIES, Update),
        ]
    );

    // (c) U2.26 edit and (d) U2.26 cancel.
    let edit = record_note_path(false);
    check_lock_order(&edit).unwrap();
    assert_eq!(
        tables(&edit),
        [
            "msg_claim",
            "settlement",
            "note",
            "note",
            "note",
            "note_number",
            "msg_claim",
            "ledger_head",
        ]
    );
    let cancel = record_note_path(true);
    check_lock_order(&cancel).unwrap();
    assert_eq!(
        tables(&cancel),
        [
            "msg_claim",
            "settlement",
            "note",
            "note",
            "note",
            "note_number",
            "msg_claim",
            "ledger_head",
        ]
    );

    // Broken: C-2 locks the ask before the series.
    let ask_first = [
        LockStep::new("msg_claim", CLAIM, ForUpdate),
        LockStep::new("ask", ASK.get(), Update),
        LockStep::new("series", Q_SERIES, ForUpdate),
        LockStep::new("ask", NEW_ASK, Insert),
    ];
    assert!(check_lock_order(&ask_first).is_err());
    assert!(check_new_ask_order(&ask_first).is_err());

    // Broken: C-2 leaves the old ask OPEN (no EXPIRED CAS) and inserts the new ask.
    let old_left_open = [
        LockStep::new("msg_claim", CLAIM, ForUpdate),
        LockStep::new("series", Q_SERIES, ForUpdate),
        LockStep::new("ask", NEW_ASK, Insert),
    ];
    assert!(check_new_ask_order(&old_left_open).is_err());

    // Broken: `ledger_head` is not last.
    let mut head_early = confirm.clone();
    let head = head_early.pop().unwrap();
    head_early.insert(head_early.len() - 2, head);
    assert!(check_lock_order(&head_early).is_err());

    // Broken: confirm locks `trade` after `allocation`.
    let mut trade_late = confirm.clone();
    trade_late.swap(1, 2);
    assert_eq!(
        tables(&trade_late)[..3],
        ["msg_claim", "allocation", "trade"]
    );
    assert!(check_lock_order(&trade_late).is_err());
}

/// Same-table rows must come in ascending id; re-taking a row already held is a no-op.
#[test]
fn same_table_rows_ascend_and_relock_is_noop() {
    let up = [
        LockStep::new("allocation", 1, ForUpdate),
        LockStep::new("allocation", 2, ForUpdate),
    ];
    check_lock_order(&up).unwrap();
    let down = [
        LockStep::new("allocation", 2, ForUpdate),
        LockStep::new("allocation", 1, ForUpdate),
    ];
    assert!(check_lock_order(&down).is_err());
    let relock = [
        LockStep::new("msg_claim", 1, ForUpdate),
        LockStep::new("series", 3, ForUpdate),
        LockStep::new("msg_claim", 1, Update),
    ];
    check_lock_order(&relock).unwrap();
    let unknown = [LockStep::new("event", 1, Insert)];
    assert!(check_lock_order(&unknown).is_err());
}

/// The canonical list keeps the W0 `contracts/sql/lock_order.txt` names in the same relative
/// order (no reversed pair).
#[test]
fn canonical_list_keeps_w0_order() {
    // Runtime path: a shared CARGO_TARGET_DIR can reuse a test binary built in another
    // worktree, so env!("CARGO_MANIFEST_DIR") may point at a stale directory (ADR-024 R9).
    let dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let path = dir.join("../../contracts/sql/lock_order.txt");
    let text = fs::read_to_string(&path).unwrap();
    let w0: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(w0.len() >= 10, "W0 list read from {}", path.display());
    let pos: HashMap<&str, usize> = LOCK_ORDER
        .iter()
        .enumerate()
        .map(|(i, t)| (*t, i))
        .collect();
    let ranks: Vec<usize> = w0
        .iter()
        .map(|t| {
            *pos.get(t)
                .unwrap_or_else(|| panic!("{t} missing from LOCK_ORDER"))
        })
        .collect();
    for (pair, r) in w0.windows(2).zip(ranks.windows(2)) {
        assert!(r[0] < r[1], "{} and {} are reversed", pair[0], pair[1]);
    }
    assert_eq!(LOCK_ORDER.first(), Some(&"msg_claim"));
    assert_eq!(LOCK_ORDER.last(), Some(&"ledger_head"));
    assert_eq!(LOCK_ORDER.len(), 26);
}
