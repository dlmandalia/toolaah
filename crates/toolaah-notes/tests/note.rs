//! U2.26 M38 NoteService tests (AT-FR-127-a..f, AT-FR-129-a, AT-FR-137 issuer rule) over an
//! in-memory `NoteStore` that keeps the 0200_note.sql rules and rolls back on `Tx` drop.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::note::{
    DEFAULT_NUMBER_FORMAT, IssueRequest, Issued, LockedNote, NoteRecord, NoteStore, Notes,
    NumberRef, SeriesRow, fy_label, render, resolve_issuer,
};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NoteDirection, NoteFilter, NoteId, NoteKind,
    NoteService, NoteStatus, Setting, Settings, SettlementId, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{IssuerId, Money, PartyId, Qty, TradeId, Version};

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

/// One `series` row (sql/0004 + 0200).
#[derive(Clone, Debug, PartialEq, Eq)]
struct SeriesRec {
    id: i64,
    issuer: i64,
    kind: String,
    fy: String,
    next_no: i32,
    version: i32,
}

/// One `note_number` row (sql/0200).
#[derive(Clone, Debug, PartialEq, Eq)]
struct NumRec {
    series_id: i64,
    n: i32,
    rev: i16,
    state: &'static str,
    note_id: NoteId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tables {
    series: Vec<SeriesRec>,
    notes: Vec<NoteRecord>,
    numbers: Vec<NumRec>,
    next_id: i64,
}

impl Tables {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }
}

#[derive(Default)]
struct State {
    committed: Tables,
    /// Copy of `committed` the open transaction writes; `None` outside a transaction.
    staged: Option<Tables>,
    /// Statement log, in call order (not rolled back).
    ops: Vec<String>,
    /// `trade -> invoice issuer` (D-631).
    invoices: HashMap<TradeId, IssuerId>,
    commits: u32,
}

impl State {
    fn work(&mut self) -> &mut Tables {
        let committed = &self.committed;
        self.staged.get_or_insert_with(|| committed.clone())
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn kind_str(k: NoteKind) -> &'static str {
    match k {
        NoteKind::Cn => "CN",
        NoteKind::Dn => "DN",
    }
}

#[derive(Clone, Default)]
struct FakeStore {
    state: Arc<Mutex<State>>,
}

impl FakeStore {
    fn tx(&self) -> Box<dyn Tx> {
        Box::new(FakeTx {
            state: self.state.clone(),
        })
    }

    fn tables(&self) -> Tables {
        lock(&self.state).committed.clone()
    }

    fn ops(&self) -> Vec<String> {
        lock(&self.state).ops.clone()
    }

    fn clear_ops(&self) {
        lock(&self.state).ops.clear();
    }

    fn invoice(&self, trade: TradeId, issuer: IssuerId) {
        lock(&self.state).invoices.insert(trade, issuer);
    }

    /// Adds a committed non-note series row, e.g. `DO` or `PROFORMA`.
    fn other_series(&self, issuer: i64, kind: &str, fy: &str, next_no: i32) {
        let mut st = lock(&self.state);
        let id = st.committed.id();
        st.committed.series.push(SeriesRec {
            id,
            issuer,
            kind: kind.to_owned(),
            fy: fy.to_owned(),
            next_no,
            version: 1,
        });
    }

    fn series(&self, issuer: i64, kind: &str, fy: &str) -> Option<SeriesRec> {
        self.tables()
            .series
            .into_iter()
            .find(|s| s.issuer == issuer && s.kind == kind && s.fy == fy)
    }

    fn note(&self, id: NoteId) -> NoteRecord {
        self.tables()
            .notes
            .into_iter()
            .find(|r| r.note.id == id)
            .unwrap()
    }

    fn numbers_of(&self, series_id: i64, n: i32) -> Vec<NumRec> {
        self.tables()
            .numbers
            .into_iter()
            .filter(|r| r.series_id == series_id && r.n == n)
            .collect()
    }
}

impl NoteStore for FakeStore {
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        let mut st = lock(&self.state);
        st.ops.push("invoice_issuer".to_owned());
        Ok(st.invoices.get(&trade).copied())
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
        st.ops.push(format!("series_lock {}", kind_str(kind)));
        let t = st.work();
        let k = kind_str(kind);
        let found = t
            .series
            .iter()
            .find(|s| s.issuer == issuer.get() && s.kind == k && s.fy == fy)
            .map(|s| SeriesRow {
                id: s.id,
                next_no: s.next_no,
            });
        if let Some(row) = found {
            return Ok(row);
        }
        let id = t.id();
        t.series.push(SeriesRec {
            id,
            issuer: issuer.get(),
            kind: k.to_owned(),
            fy: fy.to_owned(),
            next_no: seed_next,
            version: 1,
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
        st.ops.push("series_advance".to_owned());
        let t = st.work();
        match t
            .series
            .iter_mut()
            .find(|s| s.id == series_id && s.next_no == n)
        {
            Some(s) => {
                s.next_no = n + 1;
                s.version += 1;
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
        let status = match record.note.status {
            NoteStatus::Issued => "ISSUED",
            NoteStatus::Superseded => "SUPERSEDED",
            NoteStatus::Cancelled => "CANCELLED",
        };
        st.ops.push(format!("note_insert {status}"));
        let t = st.work();
        let n = &record.note;
        // Partial UNIQUE (settlement_id) WHERE status = 'ISSUED' (not deferrable); NULLs are
        // distinct, so two `None` rows never collide (CR-043).
        if n.status == NoteStatus::Issued
            && n.settlement_id.is_some()
            && t.notes.iter().any(|r| {
                r.note.settlement_id == n.settlement_id && r.note.status == NoteStatus::Issued
            })
        {
            return Err(Error::new(ErrorCode::Internal, "note_settlement_issued_uq"));
        }
        // UNIQUE (supersedes_note_id).
        if n.supersedes.is_some() && t.notes.iter().any(|r| r.note.supersedes == n.supersedes) {
            return Err(Error::new(
                ErrorCode::Internal,
                "note_supersedes_note_id_key",
            ));
        }
        let id = NoteId::new(t.id());
        let mut row = record.clone();
        row.note.id = id;
        row.note.version = Version::INITIAL;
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
        st.ops.push("number_insert".to_owned());
        let t = st.work();
        if t.numbers
            .iter()
            .any(|r| r.series_id == number.series_id && r.n == number.n && r.rev == number.rev)
        {
            return Err(Error::new(ErrorCode::SeriesConflict, "note_number unique"));
        }
        t.numbers.push(NumRec {
            series_id: number.series_id,
            n: number.n,
            rev: number.rev,
            state: "ISSUED",
            note_id: note,
        });
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        let mut st = lock(&self.state);
        st.ops.push("note_lock".to_owned());
        let t = st.work();
        Ok(t.notes
            .iter()
            .find(|r| r.note.id == id)
            .map(|r| LockedNote {
                record: r.clone(),
                number: t
                    .numbers
                    .iter()
                    .find(|x| x.note_id == id)
                    .map(|x| NumberRef {
                        series_id: x.series_id,
                        n: x.n,
                        rev: x.rev,
                    }),
            }))
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, id: NoteId) -> Result<u64, Error> {
        let mut st = lock(&self.state);
        st.ops.push("note_supersede".to_owned());
        let t = st.work();
        match t
            .notes
            .iter_mut()
            .find(|r| r.note.id == id && r.note.status == NoteStatus::Issued)
        {
            Some(r) => {
                r.note.status = NoteStatus::Superseded;
                r.note.version = Version::new(r.note.version.get() + 1);
                Ok(1)
            }
            None => Ok(0),
        }
    }

    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, series_id: i64, n: i32) -> Result<i16, Error> {
        let mut st = lock(&self.state);
        st.ops.push("max_rev".to_owned());
        let t = st.work();
        Ok(t.numbers
            .iter()
            .filter(|r| r.series_id == series_id && r.n == n)
            .map(|r| r.rev)
            .max()
            .unwrap_or(0))
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, series_id: i64, n: i32) -> Result<u64, Error> {
        let mut st = lock(&self.state);
        st.ops.push("burn".to_owned());
        let t = st.work();
        let mut count = 0;
        for r in t
            .numbers
            .iter_mut()
            .filter(|r| r.series_id == series_id && r.n == n)
        {
            r.state = "BURNED";
            count += 1;
        }
        Ok(count)
    }

    async fn note_get(&self, id: NoteId) -> Result<Option<NoteRecord>, Error> {
        Ok(self.tables().notes.into_iter().find(|r| r.note.id == id))
    }

    async fn note_list(&self, filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        Ok(self
            .tables()
            .notes
            .into_iter()
            .filter(|r| filter.kind.is_none_or(|k| k == r.note.kind))
            .filter(|r| filter.issuer.is_none_or(|i| i == r.note.issuer))
            .filter(|r| filter.fy.as_ref().is_none_or(|f| *f == r.note.fy))
            .collect())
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
        st.commits += 1;
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        lock(&self.state).staged = None;
    }
}

struct FakeDb {
    store: FakeStore,
}

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(self.store.tx())
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Settings snapshot; a missing key is `NOT_FOUND`; `set` is counted and refused.
#[derive(Default)]
struct FakeSettings {
    values: Mutex<HashMap<String, String>>,
    sets: Mutex<u32>,
}

impl FakeSettings {
    fn put(&self, key: &str, value: &str) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), value.to_owned());
    }

    fn remove(&self, key: &str) {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }

    fn sets(&self) -> u32 {
        *self.sets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
        *self.sets.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Err(Error::new(
            ErrorCode::Internal,
            "NoteService must not write settings",
        ))
    }
}

/// Wall clock moved by `set`/`advance` (`toolaah_clock::FakeClock` is not a dev-dep of this crate).
struct TestClock {
    now: Mutex<UtcTime>,
}

impl TestClock {
    fn at(micros: i64) -> TestClock {
        TestClock {
            now: Mutex::new(UtcTime::from_unix_micros(micros)),
        }
    }

    fn advance(&self, d: Duration) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        *now = now.checked_add(d).unwrap();
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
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

// ---------------------------------------------------------------- rig

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;
/// 2027-03-31 23:30 IST.
const MAR_31_LATE: i64 = 1_806_516_000_000_000;

const DEFAULT_ISSUER: i64 = 1;
const ISSUER_X: i64 = 7;
/// Booking with an invoice from issuer X.
const INVOICED: TradeId = TradeId::new(100);
/// Future sale: no invoice yet.
const FUTURE: TradeId = TradeId::new(200);

struct Rig {
    store: FakeStore,
    settings: Arc<FakeSettings>,
    clock: Arc<TestClock>,
    svc: Notes<FakeStore>,
    next_settlement: Mutex<i64>,
}

fn rig_at(micros: i64) -> Rig {
    let store = FakeStore::default();
    store.invoice(INVOICED, IssuerId::new(ISSUER_X));
    let settings = Arc::new(FakeSettings::default());
    settings.put("default_issuer", &DEFAULT_ISSUER.to_string());
    let clock = Arc::new(TestClock::at(micros));
    let db = Arc::new(FakeDb {
        store: store.clone(),
    });
    let svc = Notes::new(db, settings.clone(), clock.clone(), store.clone());
    Rig {
        store,
        settings,
        clock,
        svc,
        next_settlement: Mutex::new(0),
    }
}

fn rig() -> Rig {
    rig_at(NOV_10)
}

/// AT-FR-127-a golden inputs: 35 kg, booked 153752, sq-off 152739, diff 1013 rupees/kg.
fn golden(trade: TradeId, settlement: i64, amount_paise: i64) -> IssueRequest {
    IssueRequest {
        settlement_id: Some(SettlementId::new(settlement)),
        trade,
        party: PartyId::new(11),
        booking_serial: 42,
        reason: Some("qty cut".to_owned()),
        qty: Qty::from_e4(350_000),
        booked_mcx: Money::from_paise(15_375_200),
        sqoff_mcx: Money::from_paise(15_273_900),
        diff_per_kg: Money::from_paise(101_300),
        amount: Money::from_paise(amount_paise),
        source: Source::Wa,
    }
}

impl Rig {
    fn settlement(&self) -> i64 {
        let mut s = self.next_settlement.lock().unwrap();
        *s += 1;
        *s
    }

    fn try_issue(&self, trade: TradeId, amount_paise: i64) -> Result<Issued, Error> {
        let req = golden(trade, self.settlement(), amount_paise);
        let mut tx = self.store.tx();
        let out = run(self.svc.issue(&mut tx, &req))?;
        run(tx.commit())?;
        Ok(out)
    }

    /// Issues and commits a note; panics on "no note".
    fn issue(&self, trade: TradeId, amount_paise: i64) -> NoteRecord {
        match self.try_issue(trade, amount_paise).unwrap() {
            Issued::Note(r) => *r,
            Issued::NoNote => panic!("expected a note"),
        }
    }

    fn edit(
        &self,
        id: NoteId,
        expected: Version,
        reason: Option<&str>,
    ) -> Result<NoteRecord, Error> {
        let mut tx = self.store.tx();
        let out = run(self
            .svc
            .edit_in(&mut tx, id, expected, reason.map(str::to_owned)))?;
        run(tx.commit())?;
        Ok(out)
    }

    fn cancel(&self, id: NoteId, expected: Version) -> Result<NoteRecord, Error> {
        let mut tx = self.store.tx();
        let out = run(self.svc.cancel_in(&mut tx, id, expected))?;
        run(tx.commit())?;
        Ok(out)
    }
}

const DN_35455: i64 = 3_545_500;
const CN_35455: i64 = -3_545_500;

fn number(r: &NoteRecord) -> &str {
    r.note.note_number.as_deref().unwrap()
}

// ---------------------------------------------------------------- AT-FR-127-a / b

#[test]
fn at_fr_127_a_dn_all_14_fields_next_number() {
    let r = rig();
    let first = r.issue(FUTURE, DN_35455);
    let n = &first.note;
    assert_eq!(
        n.note_date,
        IstDate {
            year: 2026,
            month: 11,
            day: 10
        }
    );
    assert_eq!(n.kind, NoteKind::Dn);
    assert_eq!(n.party, PartyId::new(11));
    assert_eq!(n.booking_serial, 42);
    assert_eq!(n.reason.as_deref(), Some("qty cut"));
    assert_eq!(n.qty, Qty::from_e4(350_000));
    assert_eq!(n.booked_mcx, Money::from_paise(15_375_200));
    assert_eq!(n.sqoff_mcx, Money::from_paise(15_273_900));
    assert_eq!(n.diff_per_kg, Money::from_paise(101_300));
    assert_eq!(n.amount_rupee, 35_455);
    assert_eq!(n.direction, NoteDirection::Receivable);
    assert_eq!(n.source, Source::Wa);
    assert_eq!(number(&first), "DN/26-27/1");
    assert_eq!(n.status, NoteStatus::Issued);
    assert_eq!(n.issuer, IssuerId::new(DEFAULT_ISSUER));
    assert_eq!(n.fy, "26-27");
    assert_eq!(n.version, Version::INITIAL);
    assert_eq!(first, r.store.note(n.id), "returned row is the stored row");

    let second = r.issue(FUTURE, DN_35455);
    assert_eq!(
        number(&second),
        "DN/26-27/2",
        "next number in the DN series"
    );
    let s = r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap();
    assert_eq!(s.next_no, 3);
    let nums = r.store.numbers_of(s.id, 2);
    assert_eq!(nums.len(), 1);
    assert_eq!(
        (nums[0].rev, nums[0].state, nums[0].note_id),
        (0, "ISSUED", second.note.id)
    );
}

#[test]
fn at_fr_127_b_cn_numbered_from_cn_series() {
    let r = rig();
    r.issue(FUTURE, DN_35455);
    r.issue(FUTURE, DN_35455);
    let cn = r.issue(FUTURE, CN_35455);
    assert_eq!(cn.note.kind, NoteKind::Cn);
    assert_eq!(cn.note.direction, NoteDirection::Payable);
    assert_eq!(cn.note.amount_rupee, -35_455);
    assert_eq!(cn.note.status, NoteStatus::Issued);
    assert!(cn.note.reason.is_some() && cn.note.note_number.is_some());
    assert_eq!(number(&cn), "CN/26-27/1", "CN series, not DN 3");
    assert_eq!(
        r.store
            .series(DEFAULT_ISSUER, "DN", "26-27")
            .unwrap()
            .next_no,
        3
    );
    assert_eq!(
        r.store
            .series(DEFAULT_ISSUER, "CN", "26-27")
            .unwrap()
            .next_no,
        2
    );
}

// ---------------------------------------------------------------- AT-FR-127-c / AT-FR-129-a

fn assert_no_tax(rec: &NoteRecord) {
    let lines = rec.lines();
    assert_eq!(lines.len(), 16, "14 fields, round-off, total: {lines:?}");
    for (label, _) in &lines {
        let up = label.to_uppercase();
        assert!(
            !up.contains("GST") && !up.contains("TDS"),
            "tax line {label}"
        );
    }
    let total = lines.iter().find(|(l, _)| *l == "Total").unwrap();
    assert_eq!(total.1, "35455");
}

#[test]
fn at_fr_127_c_cn_and_dn_total_equals_amount() {
    let r = rig();
    for amount in [CN_35455, DN_35455] {
        let rec = r.issue(FUTURE, amount);
        assert_eq!(rec.total(), rec.note.amount_rupee);
        assert_eq!(rec.total().abs(), 35_455);
        assert_eq!(rec.round_off, Money::from_paise(0));
        assert_no_tax(&rec);
    }
}

#[test]
fn at_fr_129_a_no_gst_no_tds_line() {
    let r = rig();
    let dn = r.issue(INVOICED, DN_35455);
    let cn = r.issue(INVOICED, CN_35455);
    assert_no_tax(&dn);
    assert_no_tax(&cn);
    assert_eq!(dn.total(), 35_455);
    assert_eq!(cn.total(), -35_455);
    let src = include_str!("../src/note.rs");
    for banned in [concat!("toolaah", "_tax"), concat!("toolaah", "-tax")] {
        assert!(!src.contains(banned), "note.rs uses {banned}");
    }
}

// ---------------------------------------------------------------- AT-FR-127-d

#[test]
fn at_fr_127_d_i_cn_dn_independent_series() {
    let r = rig();
    let cn1 = r.issue(FUTURE, CN_35455);
    let dn1 = r.issue(FUTURE, DN_35455);
    let cn2 = r.issue(FUTURE, CN_35455);
    assert_eq!(number(&cn1), "CN/26-27/1");
    assert_eq!(number(&dn1), "DN/26-27/1");
    assert_eq!(number(&cn2), "CN/26-27/2");
    let cn = r.store.series(DEFAULT_ISSUER, "CN", "26-27").unwrap();
    let dn = r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap();
    assert_ne!(cn.id, dn.id);
    let t = r.store.tables();
    let by_note = |id: NoteId| {
        t.numbers
            .iter()
            .find(|x| x.note_id == id)
            .unwrap()
            .series_id
    };
    assert_eq!(by_note(cn1.note.id), cn.id);
    assert_eq!(by_note(cn2.note.id), cn.id);
    assert_eq!(by_note(dn1.note.id), dn.id);
}

#[test]
fn at_fr_127_d_ii_seed_77_gives_78() {
    let r = rig();
    r.settings.put(
        "notes.series_seed",
        r#"{"1": {"26-27": {"DN": 77}}, "7": {"26-27": {"CN": 5}}}"#,
    );
    assert_eq!(number(&r.issue(FUTURE, DN_35455)), "DN/26-27/78");
    assert_eq!(
        number(&r.issue(FUTURE, CN_35455)),
        "CN/26-27/1",
        "no CN seed"
    );
    assert_eq!(number(&r.issue(INVOICED, CN_35455)), "CN/26-27/6");
    // The seed applies only when the row is created.
    r.settings
        .put("notes.series_seed", r#"{"1": {"26-27": {"DN": 500}}}"#);
    assert_eq!(number(&r.issue(FUTURE, DN_35455)), "DN/26-27/79");
    assert_eq!(r.settings.sets(), 0, "NoteService writes no setting");
}

#[test]
fn at_fr_127_d_ii_bad_seed_is_validation() {
    let r = rig();
    r.settings
        .put("notes.series_seed", r#"{"1": {"26-27": {"DN": "x"}}}"#);
    let e = r.try_issue(FUTURE, DN_35455).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(r.store.tables().series.is_empty());
}

#[test]
fn at_fr_127_d_iii_fy_rollover_31_mar_1_apr() {
    let r = rig_at(MAR_31_LATE);
    let a = r.issue(FUTURE, DN_35455);
    assert_eq!(
        a.note.note_date,
        IstDate {
            year: 2027,
            month: 3,
            day: 31
        }
    );
    assert_eq!(a.note.fy, "26-27");
    assert_eq!(number(&a), "DN/26-27/1");
    assert_eq!(number(&r.issue(FUTURE, DN_35455)), "DN/26-27/2");
    r.clock.advance(Duration::from_secs(3_600));
    let b = r.issue(FUTURE, DN_35455);
    assert_eq!(
        b.note.note_date,
        IstDate {
            year: 2027,
            month: 4,
            day: 1
        }
    );
    assert_eq!(b.note.fy, "27-28");
    assert_eq!(number(&b), "DN/27-28/1", "new FY starts at 1");
    let old = r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap();
    let new = r.store.series(DEFAULT_ISSUER, "DN", "27-28").unwrap();
    assert_ne!(old.id, new.id);
    assert_eq!((old.next_no, new.next_no), (3, 2));
}

#[test]
fn at_fr_127_d_iii_fy_label_table() {
    let d = |year, month, day| IstDate { year, month, day };
    for (date, fy) in [
        (d(2026, 4, 1), "26-27"),
        (d(2026, 3, 31), "25-26"),
        (d(2027, 3, 31), "26-27"),
        (d(2027, 4, 1), "27-28"),
        (d(2026, 12, 31), "26-27"),
        (d(2027, 1, 1), "26-27"),
        (d(2099, 12, 31), "99-00"),
        (d(2100, 1, 1), "99-00"),
        (d(2009, 6, 1), "09-10"),
    ] {
        assert_eq!(fy_label(date), fy, "{date:?}");
    }
}

#[test]
fn at_fr_127_d_iv_two_issuers_independent() {
    let r = rig();
    let x1 = r.issue(INVOICED, DN_35455);
    let d1 = r.issue(FUTURE, DN_35455);
    let x2 = r.issue(INVOICED, DN_35455);
    let xc = r.issue(INVOICED, CN_35455);
    let d2 = r.issue(FUTURE, DN_35455);
    assert_eq!(x1.note.issuer, IssuerId::new(ISSUER_X));
    assert_eq!(d1.note.issuer, IssuerId::new(DEFAULT_ISSUER));
    assert_eq!(
        [&x1, &d1, &x2, &xc, &d2].map(number),
        [
            "DN/26-27/1",
            "DN/26-27/1",
            "DN/26-27/2",
            "CN/26-27/1",
            "DN/26-27/2"
        ]
    );
    assert_eq!(r.store.series(ISSUER_X, "DN", "26-27").unwrap().next_no, 3);
    assert_eq!(
        r.store
            .series(DEFAULT_ISSUER, "DN", "26-27")
            .unwrap()
            .next_no,
        3
    );
    assert_eq!(r.store.series(ISSUER_X, "CN", "26-27").unwrap().next_no, 2);
    assert!(r.store.series(DEFAULT_ISSUER, "CN", "26-27").is_none());
}

#[test]
fn at_fr_127_d_v_cancel_burns_never_reused() {
    let r = rig();
    r.issue(FUTURE, DN_35455);
    let two = r.issue(FUTURE, DN_35455);
    let two_r1 = r.edit(two.note.id, Version::INITIAL, None).unwrap();
    assert_eq!(number(&two_r1), "DN/26-27/2-R1");
    r.cancel(two_r1.note.id, Version::INITIAL).unwrap();
    let s = r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap();
    let nums = r.store.numbers_of(s.id, 2);
    assert_eq!(nums.len(), 2, "rev 0 and rev 1");
    assert!(nums.iter().all(|x| x.state == "BURNED"), "{nums:?}");
    let three = r.issue(FUTURE, DN_35455);
    assert_eq!(number(&three), "DN/26-27/3", "burned 2 is never reused");
    assert!(
        r.store
            .numbers_of(s.id, 1)
            .iter()
            .all(|x| x.state == "ISSUED")
    );
}

#[test]
fn at_fr_127_d_vi_custom_number_format() {
    let r = rig();
    r.settings
        .put("notes.number_format", r#""TB-{kind}-{fy}-{n}""#);
    let dn = r.issue(FUTURE, DN_35455);
    assert_eq!(number(&dn), "TB-DN-26-27-1");
    assert_eq!(
        r.store.note(dn.note.id).note.note_number.as_deref(),
        Some("TB-DN-26-27-1")
    );
    let r1 = r.edit(dn.note.id, Version::INITIAL, None).unwrap();
    assert_eq!(number(&r1), "TB-DN-26-27-1-R1");
    r.settings.remove("notes.number_format");
    assert_eq!(
        number(&r.issue(FUTURE, CN_35455)),
        "CN/26-27/1",
        "default format"
    );
}

#[test]
fn at_fr_127_d_vi_format_without_n_is_validation() {
    let r = rig();
    r.settings.put("notes.number_format", r#""{kind}/{fy}""#);
    let e = r.try_issue(FUTURE, DN_35455).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(r.store.tables().notes.is_empty());
}

#[test]
fn at_fr_127_d_vii_only_cn_dn_series_touched() {
    let r = rig();
    r.store.other_series(DEFAULT_ISSUER, "DO", "26-27", 40);
    r.store.other_series(DEFAULT_ISSUER, "PROFORMA", "26-27", 9);
    r.store.other_series(ISSUER_X, "DO", "26-27", 12);
    let before: Vec<SeriesRec> = r.store.tables().series;
    let a = r.issue(FUTURE, DN_35455);
    r.issue(INVOICED, CN_35455);
    r.edit(a.note.id, Version::INITIAL, None).unwrap();
    r.cancel(r.issue(FUTURE, CN_35455).note.id, Version::INITIAL)
        .unwrap();
    let after = r.store.tables().series;
    for s in &before {
        assert!(after.contains(s), "{s:?} changed");
    }
    for s in after.iter().filter(|s| !before.contains(s)) {
        assert!(s.kind == "CN" || s.kind == "DN", "{s:?}");
    }
    assert_eq!(number(&a), "DN/26-27/1", "DO next_no 40 is not used");
}

/// Series invariants as a table (proptest is not a dependency of this crate): per (issuer, kind)
/// numbers are 1..k in issue order, and cancels never let a number come back.
#[test]
fn at_fr_127_d_table_series_invariants() {
    // (trade, amount sign, cancel this note?)
    type Step = (TradeId, i64, bool);
    let cases: [&[Step]; 4] = [
        &[
            (FUTURE, 1, false),
            (FUTURE, -1, false),
            (FUTURE, 1, false),
            (FUTURE, -1, false),
        ],
        &[
            (INVOICED, 1, true),
            (INVOICED, 1, false),
            (FUTURE, 1, true),
            (FUTURE, 1, false),
        ],
        &[
            (FUTURE, -1, true),
            (FUTURE, -1, true),
            (FUTURE, -1, true),
            (FUTURE, -1, false),
        ],
        &[
            (INVOICED, -1, false),
            (FUTURE, 1, false),
            (INVOICED, 1, true),
            (INVOICED, -1, false),
            (FUTURE, 1, false),
        ],
    ];
    for steps in cases {
        let r = rig();
        let mut seen: HashMap<(IssuerId, NoteKind), Vec<String>> = HashMap::new();
        for (trade, sign, cancel) in steps {
            let rec = r.issue(*trade, sign * DN_35455);
            let key = (rec.note.issuer, rec.note.kind);
            let list = seen.entry(key).or_default();
            let want = format!("{}/26-27/{}", kind_str(rec.note.kind), list.len() + 1);
            assert_eq!(number(&rec), want, "{steps:?}");
            list.push(want);
            if *cancel {
                r.cancel(rec.note.id, Version::INITIAL).unwrap();
            }
        }
        // No issuer has one number on two ISSUED rows.
        let t = r.store.tables();
        let mut live: Vec<(IssuerId, &str)> = t
            .notes
            .iter()
            .filter(|n| n.note.status == NoteStatus::Issued)
            .filter_map(|n| Some((n.note.issuer, n.note.note_number.as_deref()?)))
            .collect();
        let count = live.len();
        live.sort_unstable();
        live.dedup();
        assert_eq!(live.len(), count, "{steps:?}");
    }
}

// ---------------------------------------------------------------- AT-FR-127-e / f

#[test]
fn at_fr_127_e_half_up_to_rupee_with_round_off() {
    let r = rig();
    for (paise, rupee, off, off_line) in [
        (1_049, 10, -49, "-0.49"),
        (1_050, 11, 50, "0.50"),
        (1_051, 11, 49, "0.49"),
    ] {
        let rec = r.issue(FUTURE, paise);
        assert_eq!(rec.note.amount_rupee, rupee, "{paise}");
        assert_eq!(rec.round_off, Money::from_paise(off), "{paise}");
        assert_eq!(rec.note.kind, NoteKind::Dn);
        let line = rec
            .lines()
            .into_iter()
            .find(|(l, _)| *l == "Round-off")
            .unwrap();
        assert_eq!(line.1, off_line);
        assert_eq!(rec.total(), rupee);
    }
}

#[test]
fn at_fr_127_f_minus_1000_50_is_minus_1001_cn() {
    let r = rig();
    let rec = r.issue(FUTURE, -100_050);
    assert_eq!(rec.note.amount_rupee, -1_001);
    assert_eq!(rec.round_off, Money::from_paise(-50));
    assert_eq!(rec.note.kind, NoteKind::Cn);
    assert_eq!(rec.note.direction, NoteDirection::Payable);
    assert_eq!(number(&rec), "CN/26-27/1");
    assert_eq!(rec.total(), -1_001);
}

// ---------------------------------------------------------------- edit

#[test]
fn edit_supersedes_first_then_issues_rn() {
    let r = rig();
    let v0 = r.issue(FUTURE, DN_35455);
    let s = r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap();
    r.store.clear_ops();
    let r1 = r
        .edit(v0.note.id, Version::INITIAL, Some("rate typo"))
        .unwrap();
    assert_eq!(
        r.store.ops(),
        [
            "note_lock",
            "max_rev",
            "note_supersede",
            "note_insert ISSUED",
            "number_insert"
        ],
        "supersede before insert; no series advance"
    );
    let old = r.store.note(v0.note.id);
    assert_eq!(old.note.status, NoteStatus::Superseded);
    assert_eq!(old.note.version, Version::new(2));
    assert_eq!(
        old.note.note_number, v0.note.note_number,
        "old row keeps its number"
    );
    assert_eq!(r1.note.status, NoteStatus::Issued);
    assert_eq!(r1.note.version, Version::INITIAL);
    assert_eq!(number(&r1), "DN/26-27/1-R1");
    assert_eq!(r1.note.supersedes, Some(v0.note.id));
    assert_eq!(r1.note.reverses, None);
    assert_eq!(r1.note.reason.as_deref(), Some("rate typo"));
    {
        let (a, b) = (&r1.note, &v0.note);
        assert_eq!(
            (
                a.kind,
                a.direction,
                a.amount_rupee,
                a.qty,
                a.diff_per_kg,
                a.booked_mcx,
                a.sqoff_mcx
            ),
            (
                b.kind,
                b.direction,
                b.amount_rupee,
                b.qty,
                b.diff_per_kg,
                b.booked_mcx,
                b.sqoff_mcx
            )
        );
        assert_eq!(
            (a.issuer, &a.fy, a.settlement_id, a.party),
            (b.issuer, &b.fy, b.settlement_id, b.party)
        );
    }
    assert_eq!(r1.round_off, v0.round_off);
    assert_eq!(r1, r.store.note(r1.note.id));

    let r2 = r.edit(r1.note.id, Version::INITIAL, None).unwrap();
    assert_eq!(number(&r2), "DN/26-27/1-R2");
    assert_eq!(
        r2.note.reason.as_deref(),
        Some("rate typo"),
        "None keeps the reason"
    );
    let nums = r.store.numbers_of(s.id, 1);
    assert_eq!(nums.iter().map(|x| x.rev).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(nums.iter().all(|x| x.state == "ISSUED"));
    assert_eq!(
        r.store.series(DEFAULT_ISSUER, "DN", "26-27").unwrap(),
        s,
        "next_no unchanged"
    );
}

#[test]
fn edit_stale_version_is_2001_and_changes_nothing() {
    let r = rig();
    let v0 = r.issue(FUTURE, DN_35455);
    let before = r.store.tables();
    let e = r.edit(v0.note.id, Version::new(2), None).unwrap_err();
    assert_eq!(e.code, ErrorCode::VersionStale);
    assert_eq!(e.code.num(), 2001);
    assert_eq!(r.store.tables(), before);
    // Editing the superseded row with its new version fails the ISSUED recheck.
    r.edit(v0.note.id, Version::INITIAL, None).unwrap();
    let before = r.store.tables();
    let e = r.edit(v0.note.id, Version::new(2), None).unwrap_err();
    assert_eq!(e.code, ErrorCode::VersionStale);
    assert_eq!(r.store.tables(), before);
}

#[test]
fn edit_unknown_note_is_not_found() {
    let r = rig();
    let e = r
        .edit(NoteId::new(999), Version::INITIAL, None)
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
}

// ---------------------------------------------------------------- cancel

#[test]
fn cancel_supersedes_then_reversal_then_burn() {
    let r = rig();
    let v0 = r.issue(FUTURE, CN_35455);
    r.store.clear_ops();
    let c = r.cancel(v0.note.id, Version::INITIAL).unwrap();
    assert_eq!(
        r.store.ops(),
        [
            "note_lock",
            "note_supersede",
            "note_insert CANCELLED",
            "burn"
        ]
    );
    assert_eq!(c.note.status, NoteStatus::Cancelled);
    assert_eq!(c.note.supersedes, Some(v0.note.id));
    assert_eq!(c.note.reverses, Some(v0.note.id));
    assert_eq!(c.note.note_number, None);
    assert_eq!(c.note.settlement_id, v0.note.settlement_id);
    let t = r.store.tables();
    assert!(
        !t.numbers.iter().any(|x| x.note_id == c.note.id),
        "CANCELLED row takes no number"
    );
    let old = r.store.note(v0.note.id);
    assert_eq!(
        (old.note.status, old.note.version),
        (NoteStatus::Superseded, Version::new(2))
    );
}

#[test]
fn cancel_twice_is_2001_with_no_new_rows() {
    let r = rig();
    let v0 = r.issue(FUTURE, DN_35455);
    let c = r.cancel(v0.note.id, Version::INITIAL).unwrap();
    let before = r.store.tables();
    for v in [Version::INITIAL, Version::new(2)] {
        let e = r.cancel(v0.note.id, v).unwrap_err();
        assert_eq!(e.code, ErrorCode::VersionStale);
    }
    let e = r.cancel(c.note.id, Version::INITIAL).unwrap_err();
    assert_eq!(
        e.code,
        ErrorCode::VersionStale,
        "the CANCELLED row is not ISSUED"
    );
    assert_eq!(r.store.tables(), before);
}

#[test]
fn cancel_then_edit_is_2001_with_no_new_rows() {
    let r = rig();
    let v0 = r.issue(FUTURE, DN_35455);
    let c = r.cancel(v0.note.id, Version::INITIAL).unwrap();
    let before = r.store.tables();
    for (id, v) in [(v0.note.id, Version::new(2)), (c.note.id, Version::INITIAL)] {
        let e = r.edit(id, v, Some("late")).unwrap_err();
        assert_eq!(e.code, ErrorCode::VersionStale);
    }
    assert_eq!(r.store.tables(), before);
}

#[test]
fn cancel_stale_version_is_2001() {
    let r = rig();
    let v0 = r.issue(FUTURE, DN_35455);
    let before = r.store.tables();
    let e = r.cancel(v0.note.id, Version::new(5)).unwrap_err();
    assert_eq!(e.code, ErrorCode::VersionStale);
    assert_eq!(r.store.tables(), before);
}

// ---------------------------------------------------------------- zero / rollback

#[test]
fn zero_amount_is_no_note_and_writes_nothing() {
    let r = rig();
    r.store.other_series(DEFAULT_ISSUER, "DO", "26-27", 3);
    let before = r.store.tables();
    let out = r.try_issue(FUTURE, 0).unwrap();
    assert_eq!(out, Issued::NoNote);
    assert!(
        r.store.ops().is_empty(),
        "no store call: {:?}",
        r.store.ops()
    );
    assert_eq!(r.store.tables(), before);
    // Zero also skips the issuer rule, so a missing default issuer does not matter.
    r.settings.remove("default_issuer");
    assert_eq!(r.try_issue(FUTURE, 0).unwrap(), Issued::NoNote);
}

#[test]
fn rollback_on_tx_drop_leaves_no_gap() {
    let r = rig();
    {
        let req = golden(FUTURE, 900, DN_35455);
        let mut tx = r.store.tx();
        let out = run(r.svc.issue(&mut tx, &req)).unwrap();
        let Issued::Note(rec) = out else {
            panic!("no note")
        };
        assert_eq!(number(&rec), "DN/26-27/1");
        // Dropped without commit.
    }
    assert!(r.store.series(DEFAULT_ISSUER, "DN", "26-27").is_none());
    assert!(r.store.tables().notes.is_empty());
    let rec = r.issue(FUTURE, DN_35455);
    assert_eq!(number(&rec), "DN/26-27/1", "same n, no gap");
    assert_eq!(
        r.store
            .series(DEFAULT_ISSUER, "DN", "26-27")
            .unwrap()
            .next_no,
        2
    );
}

#[test]
fn rollback_after_advance_keeps_next_no() {
    let r = rig();
    r.issue(FUTURE, DN_35455);
    {
        let req = golden(FUTURE, 901, DN_35455);
        let mut tx = r.store.tx();
        run(r.svc.issue(&mut tx, &req)).unwrap();
    }
    assert_eq!(
        r.store
            .series(DEFAULT_ISSUER, "DN", "26-27")
            .unwrap()
            .next_no,
        2
    );
    assert_eq!(number(&r.issue(FUTURE, DN_35455)), "DN/26-27/2");
}

// ---------------------------------------------------------------- issuer (D-631, AT-FR-137)

#[test]
fn issuer_invoice_issuer_x_series() {
    let r = rig();
    let rec = r.issue(INVOICED, CN_35455);
    assert_eq!(rec.note.issuer, IssuerId::new(ISSUER_X));
    assert!(r.store.series(ISSUER_X, "CN", "26-27").is_some());
    assert!(r.store.series(DEFAULT_ISSUER, "CN", "26-27").is_none());
    let mut tx = r.store.tx();
    let got = run(resolve_issuer(
        &r.store,
        &mut tx,
        r.settings.as_ref(),
        INVOICED,
    ))
    .unwrap();
    assert_eq!(got, IssuerId::new(ISSUER_X));
}

#[test]
fn issuer_no_invoice_uses_default_issuer() {
    let r = rig();
    r.settings.put("default_issuer", "3");
    let rec = r.issue(FUTURE, DN_35455);
    assert_eq!(rec.note.issuer, IssuerId::new(3));
    assert!(r.store.series(3, "DN", "26-27").is_some());
    r.settings.put("default_issuer", r#""4""#);
    let mut tx = r.store.tx();
    let got = run(resolve_issuer(
        &r.store,
        &mut tx,
        r.settings.as_ref(),
        FUTURE,
    ))
    .unwrap();
    assert_eq!(got, IssuerId::new(4), "a JSON string id also parses");
}

#[test]
fn issuer_missing_default_is_1001_no_write() {
    let r = rig();
    r.settings.remove("default_issuer");
    let e = r.try_issue(FUTURE, DN_35455).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.code.num(), 1001);
    assert_eq!(r.store.tables(), Tables::default());
    // An invoiced booking does not need the default.
    assert_eq!(
        r.issue(INVOICED, DN_35455).note.issuer,
        IssuerId::new(ISSUER_X)
    );
}

#[test]
fn issuer_unparsable_default_is_1001() {
    let r = rig();
    for bad in ["abc", r#""""#, "1.5", "-2", "0", "{}"] {
        r.settings.put("default_issuer", bad);
        let e = r.try_issue(FUTURE, DN_35455).unwrap_err();
        assert_eq!(e.code, ErrorCode::Validation, "{bad}");
    }
    assert_eq!(r.store.tables(), Tables::default());
}

// ---------------------------------------------------------------- port

#[test]
fn port_get_list_edit_cancel() {
    let r = rig();
    let dn = r.issue(FUTURE, DN_35455);
    let cn = r.issue(INVOICED, CN_35455);
    let port: &dyn NoteService = &r.svc;
    assert_eq!(run(port.get(dn.note.id)).unwrap(), dn.note);
    assert_eq!(
        run(port.get(NoteId::new(999))).unwrap_err().code,
        ErrorCode::NotFound
    );
    let f = NoteFilter {
        kind: Some(NoteKind::Cn),
        ..NoteFilter::default()
    };
    assert_eq!(run(port.list(f)).unwrap(), vec![cn.note.clone()]);
    let f = NoteFilter {
        issuer: Some(IssuerId::new(DEFAULT_ISSUER)),
        fy: Some("26-27".to_owned()),
        ..NoteFilter::default()
    };
    assert_eq!(run(port.list(f)).unwrap(), vec![dn.note.clone()]);

    let ctx = WriteCtx::new(Source::Ui, "ui");
    let commits = lock(&r.store.state).commits;
    let r1 = run(port.edit(&ctx, dn.note.id, Version::INITIAL, Some("fix".to_owned()))).unwrap();
    assert_eq!(r1.note_number.as_deref(), Some("DN/26-27/1-R1"));
    assert_eq!(r.store.note(r1.id).note, r1, "committed through Db");
    let c = run(port.cancel(&ctx, cn.note.id, Version::INITIAL)).unwrap();
    assert_eq!(c.status, NoteStatus::Cancelled);
    assert_eq!(lock(&r.store.state).commits, commits + 2);
    let e = run(port.cancel(&ctx, cn.note.id, Version::new(2))).unwrap_err();
    assert_eq!(e.code, ErrorCode::VersionStale);
    assert_eq!(
        lock(&r.store.state).commits,
        commits + 2,
        "failed cancel does not commit"
    );
}

#[test]
fn issue_system_source_is_validation() {
    let r = rig();
    let mut req = golden(FUTURE, 1, DN_35455);
    req.source = Source::System;
    let mut tx = r.store.tx();
    let e = run(r.svc.issue(&mut tx, &req)).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    drop(tx);
    assert!(r.store.ops().is_empty());
}

// ---------------------------------------------------------------- CR-043

impl Rig {
    /// Issues and commits `req` as given, keeping its `settlement_id`.
    fn issue_req(&self, req: &IssueRequest) -> Result<NoteRecord, Error> {
        let mut tx = self.store.tx();
        let out = run(self.svc.issue(&mut tx, req))?;
        run(tx.commit())?;
        match out {
            Issued::Note(r) => Ok(*r),
            Issued::NoNote => panic!("expected a note"),
        }
    }
}

#[test]
fn cr_043_two_null_settlement_issued_notes_both_insert() {
    let r = rig();
    let mut req = golden(FUTURE, 0, DN_35455);
    req.settlement_id = None;
    let a = r.issue_req(&req).unwrap();
    let b = r.issue_req(&req).unwrap();
    assert_eq!(a.note.status, NoteStatus::Issued);
    assert_eq!(b.note.status, NoteStatus::Issued);
    assert_ne!(a.note.id, b.note.id);
    assert_eq!(r.store.tables().notes.len(), 2);
}

#[test]
fn cr_043_duplicate_some_settlement_issued_is_rejected() {
    let r = rig();
    let req = golden(FUTURE, 5, DN_35455);
    r.issue_req(&req).unwrap();
    let e = r.issue_req(&req).unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(r.store.tables().notes.len(), 1);
}

#[test]
fn cr_043_settlement_id_copied_through() {
    let r = rig();
    for settlement_id in [None, Some(SettlementId::new(9))] {
        let mut req = golden(FUTURE, 0, CN_35455);
        req.settlement_id = settlement_id;
        let rec = r.issue_req(&req).unwrap();
        assert_eq!(rec.note.settlement_id, settlement_id);
        assert_eq!(r.store.note(rec.note.id).note.settlement_id, settlement_id);
    }
}

#[test]
fn cr_043_public_series_seam() {
    assert_eq!(
        render("{kind}/{fy}/{n}", NoteKind::Cn, "2026-27", 5),
        "CN/2026-27/5"
    );
    let r = rig();
    assert_eq!(
        r.svc
            .seed_next(IssuerId::new(DEFAULT_ISSUER), "26-27", NoteKind::Dn)
            .unwrap(),
        1
    );
    assert_eq!(r.svc.number_format().unwrap(), DEFAULT_NUMBER_FORMAT);
}
