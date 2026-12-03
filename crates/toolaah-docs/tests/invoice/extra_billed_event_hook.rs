//! CR-037 FR-162 `EXTRA_BILLED` event hook tests (04-lld/10-delta-v053-txn.md §4 M3, §6;
//! 04-lld/11-delta-v057-data.md §4 G7 fixture rate 1,52,000 / inv 83).
//!
//! The test plays the delivery caller for M3 steps 0-4 and calls the hook for step 5. The fakes
//! live here: a std-only `block_on`, a `StubTx` with a commit flag, and a recording store whose
//! writes are staged per txn and become visible only when that txn commits.

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_docs::invoice::{
    EXTRA_BILLED_ACTION, ExtraBilledCtx, ExtraBilledError, ExtraBilledStore, InvoiceLineWritten,
    M3_UI_PATH, M3_WA_PATH, SettlementEventView, SettlementKind, StepMode, TradeLock,
    append_extra_billed, format_rate_inr, render_latest_extra_billed,
};
use toolaah_ports::{Error, ErrorCode, NewEvent, Source, Tx, UtcTime};
use toolaah_types::{EventSeq, Version};

const TRADE: i64 = 41;
const FIXTURE_RATE: i64 = 15_200_000;
const FIXTURE_INVOICE: i64 = 83;
const FIXTURE_LINE: i64 = 9_001;

/// Drives a future to completion on the current thread with a no-op waker.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// One row the fake holds: an invoice line or an appended event.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Event` holds a `NewEvent` by value.
enum Row {
    Line(InvoiceLineWritten),
    Event(EventSeq, NewEvent),
}

#[derive(Default)]
struct State {
    staged: Vec<Row>,
    committed: Vec<Row>,
    log: Vec<(&'static str, StepMode)>,
    append_calls: usize,
    next_seq: i64,
}

/// In-memory db: one open txn at a time, writes staged until commit, dropped on rollback.
#[derive(Default)]
struct FakeDb {
    state: Arc<Mutex<State>>,
    fail_append: Option<Error>,
}

/// Stub `Tx`: commit moves staged rows to committed; dropping without commit discards them.
struct StubTx {
    state: Arc<Mutex<State>>,
    committed: Arc<AtomicBool>,
}

#[async_trait]
impl Tx for StubTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut s = self.state.lock().unwrap();
        let staged = std::mem::take(&mut s.staged);
        s.committed.extend(staged);
        drop(s);
        self.committed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl Drop for StubTx {
    fn drop(&mut self) {
        if !self.committed.load(Ordering::SeqCst) {
            self.state.lock().unwrap().staged.clear();
        }
    }
}

impl FakeDb {
    fn begin(&self) -> (Box<dyn Tx>, Arc<AtomicBool>) {
        let committed = Arc::new(AtomicBool::new(false));
        let tx: Box<dyn Tx> = Box::new(StubTx {
            state: Arc::clone(&self.state),
            committed: Arc::clone(&committed),
        });
        (tx, committed)
    }

    fn step(&self, table: &'static str, mode: StepMode) {
        self.state.lock().unwrap().log.push((table, mode));
    }

    fn stage_line(&self, line: &InvoiceLineWritten) {
        self.step("invoice", StepMode::Insert);
        self.state.lock().unwrap().staged.push(Row::Line(*line));
    }

    fn log(&self) -> Vec<(&'static str, StepMode)> {
        self.state.lock().unwrap().log.clone()
    }

    fn append_calls(&self) -> usize {
        self.state.lock().unwrap().append_calls
    }

    fn staged(&self) -> Vec<Row> {
        self.state.lock().unwrap().staged.clone()
    }

    fn committed(&self) -> Vec<Row> {
        self.state.lock().unwrap().committed.clone()
    }

    fn committed_events(&self) -> Vec<NewEvent> {
        events(&self.committed())
    }

    fn committed_lines(&self) -> Vec<InvoiceLineWritten> {
        self.committed()
            .into_iter()
            .filter_map(|r| match r {
                Row::Line(l) => Some(l),
                Row::Event(..) => None,
            })
            .collect()
    }
}

fn events(rows: &[Row]) -> Vec<NewEvent> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Event(_, e) => Some(e.clone()),
            Row::Line(_) => None,
        })
        .collect()
}

impl ExtraBilledStore for &FakeDb {
    async fn append_event(
        &self,
        _tx: &mut Box<dyn Tx>,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        let mut s = self.state.lock().unwrap();
        s.append_calls += 1;
        s.log.push(("ledger_head", StepMode::Append));
        if let Some(e) = &self.fail_append {
            return Err(e.clone());
        }
        s.next_seq += 1;
        let seq = EventSeq::new(s.next_seq);
        s.staged.push(Row::Event(seq, event));
        Ok(seq)
    }
}

#[derive(Clone, Copy)]
enum Arm {
    Wa,
    Ui,
}

fn fixture_line() -> InvoiceLineWritten {
    InvoiceLineWritten {
        trade_id: TRADE,
        invoice_id: FIXTURE_INVOICE,
        invoice_line_id: FIXTURE_LINE,
        rate_paise: FIXTURE_RATE,
    }
}

fn ctx() -> ExtraBilledCtx {
    ExtraBilledCtx {
        at: UtcTime::from_unix_micros(1_764_806_400_000_000),
        actor: "wa:+919800000001".to_owned(),
        source: Source::Wa,
        version: Version::new(3),
        msg_id: Some("wamid.CR037".to_owned()),
    }
}

/// The caller's M3 steps 0-4, written out here independently of the hook's declared path.
fn caller_steps(db: &FakeDb, arm: Arm, lock: TradeLock, line: &InvoiceLineWritten) {
    if matches!(arm, Arm::Wa) {
        db.step("msg_claim", StepMode::ForUpdate);
    }
    match lock {
        TradeLock::ForUpdate => db.step("trade", StepMode::ForUpdate),
        TradeLock::ForShare => db.step("trade", StepMode::ForShare),
    }
    db.step("receipt", StepMode::Insert);
    db.step("bar", StepMode::Update);
    db.step("allocation", StepMode::Insert);
    db.step("doc", StepMode::Insert);
    db.step("doc_version", StepMode::Insert);
    db.stage_line(line);
    db.step("ask", StepMode::Insert);
    db.step("outbox", StepMode::Insert);
}

/// Steps 0-4 then the hook (step 5) in one txn; the txn is returned open.
fn run(
    db: &FakeDb,
    arm: Arm,
    lock: TradeLock,
    line: &InvoiceLineWritten,
) -> (
    Result<EventSeq, ExtraBilledError>,
    Box<dyn Tx>,
    Arc<AtomicBool>,
) {
    let (mut tx, committed) = db.begin();
    caller_steps(db, arm, lock, line);
    let out = block_on(append_extra_billed(&db, &mut tx, lock, TRADE, line, ctx()));
    assert!(
        !committed.load(Ordering::SeqCst),
        "the hook must not commit"
    );
    (out, tx, committed)
}

fn expected_after(line: &InvoiceLineWritten) -> String {
    format!(
        "{{\"kind\":\"EXTRA_BILLED\",\"rate_paise\":{},\"invoice_id\":{},\"invoice_line_id\":{}}}",
        line.rate_paise, line.invoice_id, line.invoice_line_id
    )
}

#[test]
fn invoice_extra_billed_same_txn() {
    let db = FakeDb::default();
    let line = fixture_line();
    let (out, tx, committed) = run(&db, Arm::Wa, TradeLock::ForUpdate, &line);
    let seq = out.unwrap();
    assert!(db.committed().is_empty(), "nothing visible before commit");
    block_on(tx.commit()).unwrap();
    assert!(committed.load(Ordering::SeqCst));

    assert_eq!(db.committed_lines(), vec![line]);
    let evs = db.committed_events();
    assert_eq!(evs.len(), 1, "exactly one EXTRA_BILLED event");
    let ev = &evs[0];
    assert_eq!(
        ev.after.as_deref(),
        Some(
            "{\"kind\":\"EXTRA_BILLED\",\"rate_paise\":15200000,\"invoice_id\":83,\"invoice_line_id\":9001}"
        )
    );
    assert_eq!(ev.after.as_deref(), Some(expected_after(&line).as_str()));
    assert_eq!(ev.action, EXTRA_BILLED_ACTION);
    assert_eq!(ev.action, "extra_short_settlement");
    assert_eq!(ev.object_type, "trade");
    assert_eq!(ev.object_id, line.trade_id.to_string());
    assert_eq!(ev.before, None);
    let c = ctx();
    assert_eq!(ev.at, c.at);
    assert_eq!(ev.actor, c.actor);
    assert_eq!(ev.source, c.source);
    assert_eq!(ev.version, c.version);
    assert_eq!(ev.msg_id, c.msg_id);
    assert_eq!(db.committed()[1], Row::Event(seq, ev.clone()));
    assert_eq!(db.append_calls(), 1);

    // A second line in a later txn carries its own ids and rate, not the first line's.
    let second = InvoiceLineWritten {
        trade_id: TRADE,
        invoice_id: 84,
        invoice_line_id: 9_002,
        rate_paise: 15_200_050,
    };
    let (out, tx, _) = run(&db, Arm::Ui, TradeLock::ForUpdate, &second);
    out.unwrap();
    block_on(tx.commit()).unwrap();
    let evs = db.committed_events();
    assert_eq!(evs.len(), 2);
    assert_eq!(
        evs[1].after.as_deref(),
        Some(
            "{\"kind\":\"EXTRA_BILLED\",\"rate_paise\":15200050,\"invoice_id\":84,\"invoice_line_id\":9002}"
        )
    );
}

#[test]
fn invoice_extra_billed_rollback_on_store_error() {
    let err = Error::new(ErrorCode::Deadline, "head CTE lock timeout");
    let db = FakeDb {
        fail_append: Some(err.clone()),
        ..FakeDb::default()
    };
    let line = fixture_line();
    let (out, tx, committed) = run(&db, Arm::Wa, TradeLock::ForUpdate, &line);
    match out {
        Err(ExtraBilledError::Store(e)) => assert_eq!(e, err),
        other => panic!("want Store(..), got {other:?}"),
    }
    assert_eq!(db.append_calls(), 1, "no retry");
    assert!(events(&db.staged()).is_empty());
    drop(tx);
    assert!(!committed.load(Ordering::SeqCst));
    assert!(db.staged().is_empty());
    assert!(db.committed_lines().is_empty(), "no line after rollback");
    assert!(db.committed_events().is_empty(), "no event after rollback");
}

#[test]
fn invoice_extra_billed_rollback_after_success() {
    let db = FakeDb::default();
    let line = fixture_line();
    let (out, tx, committed) = run(&db, Arm::Wa, TradeLock::ForUpdate, &line);
    out.unwrap();
    assert_eq!(events(&db.staged()).len(), 1);
    drop(tx);
    assert!(!committed.load(Ordering::SeqCst));
    assert!(db.staged().is_empty());
    assert!(db.committed_lines().is_empty(), "no line after rollback");
    assert!(db.committed_events().is_empty(), "no event after rollback");
}

#[test]
fn invoice_extra_billed_share_lock_refused() {
    let db = FakeDb::default();
    let line = fixture_line();
    let (out, tx, committed) = run(&db, Arm::Wa, TradeLock::ForShare, &line);
    assert!(
        matches!(out, Err(ExtraBilledError::NeedsExclusiveTradeLock)),
        "got {out:?}"
    );
    assert_eq!(db.append_calls(), 0);
    assert!(events(&db.staged()).is_empty(), "no event staged");

    let log = db.log();
    let trades: Vec<_> = log.iter().filter(|(t, _)| *t == "trade").collect();
    assert_eq!(
        trades,
        vec![&("trade", StepMode::ForShare)],
        "no second trade step"
    );
    assert!(
        !log.iter()
            .any(|(t, m)| *t == "trade" && *m == StepMode::ForUpdate),
        "no ForShare -> ForUpdate change"
    );
    assert_eq!(
        log.last(),
        Some(&("outbox", StepMode::Insert)),
        "hook wrote nothing"
    );
    drop(tx);
    assert!(!committed.load(Ordering::SeqCst));
    assert!(db.committed().is_empty());
}

#[test]
fn invoice_extra_billed_trade_mismatch_refused() {
    let db = FakeDb::default();
    let line = InvoiceLineWritten {
        trade_id: TRADE + 1,
        ..fixture_line()
    };
    let (out, _tx, _) = run(&db, Arm::Wa, TradeLock::ForUpdate, &line);
    match out {
        Err(ExtraBilledError::TradeMismatch {
            locked_trade_id,
            line_trade_id,
        }) => assert_eq!((locked_trade_id, line_trade_id), (TRADE, TRADE + 1)),
        other => panic!("want TradeMismatch, got {other:?}"),
    }
    assert_eq!(db.append_calls(), 0);
    assert!(events(&db.staged()).is_empty(), "no event staged");
}

#[test]
fn invoice_extra_billed_share_lock_checked_before_trade_mismatch() {
    let db = FakeDb::default();
    let line = InvoiceLineWritten {
        trade_id: TRADE + 1,
        ..fixture_line()
    };
    let (out, _tx, _) = run(&db, Arm::Ui, TradeLock::ForShare, &line);
    assert!(matches!(
        out,
        Err(ExtraBilledError::NeedsExclusiveTradeLock)
    ));
    assert_eq!(db.append_calls(), 0);
}

#[test]
fn invoice_extra_billed_m3_path_wa_arm() {
    let db = FakeDb::default();
    let (out, tx, _) = run(&db, Arm::Wa, TradeLock::ForUpdate, &fixture_line());
    out.unwrap();
    block_on(tx.commit()).unwrap();
    let log = db.log();
    assert_eq!(log, M3_WA_PATH.to_vec());
    let trades: Vec<_> = log.iter().filter(|(t, _)| *t == "trade").collect();
    assert_eq!(
        trades,
        vec![&("trade", StepMode::ForUpdate)],
        "exactly one trade step"
    );
    assert_eq!(log.last(), Some(&("ledger_head", StepMode::Append)));
}

#[test]
fn invoice_extra_billed_m3_path_ui_arm() {
    let db = FakeDb::default();
    let (out, tx, _) = run(&db, Arm::Ui, TradeLock::ForUpdate, &fixture_line());
    out.unwrap();
    block_on(tx.commit()).unwrap();
    assert_eq!(db.log(), M3_UI_PATH.to_vec());
    assert_eq!(
        M3_UI_PATH,
        &M3_WA_PATH[1..],
        "UI arm = WA arm without step 0"
    );
    assert_eq!(M3_WA_PATH[0], ("msg_claim", StepMode::ForUpdate));
}

#[test]
fn invoice_extra_billed_lock_order() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql/lock_order.txt");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let slots: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    for (name, arm) in [("WA", M3_WA_PATH), ("UI", M3_UI_PATH)] {
        let mut last = 0;
        for (slot, _) in arm {
            let idx = slots.iter().position(|s| s == slot).unwrap_or_else(|| {
                panic!("lock_order.txt has no slot `{slot}` (M3 {name} arm); see evidence/CR-037/defects.md")
            });
            assert!(idx >= last, "M3 {name} arm: `{slot}` is out of lock order");
            last = idx;
        }
    }
}

fn view(
    seq: i64,
    kind: SettlementKind,
    rate: Option<i64>,
    inv: Option<&str>,
) -> SettlementEventView {
    SettlementEventView {
        seq,
        kind,
        rate_paise: rate,
        invoice_no: inv.map(str::to_owned),
    }
}

#[test]
fn invoice_extra_billed_render_fixture() {
    let evs = [view(
        7,
        SettlementKind::ExtraBilled,
        Some(FIXTURE_RATE),
        Some("83"),
    )];
    assert_eq!(
        render_latest_extra_billed(&evs).unwrap().as_deref(),
        Some("Extra billed @1,52,000 inv 83")
    );
}

#[test]
fn invoice_extra_billed_render_max_seq_wins() {
    let evs = [
        view(
            12,
            SettlementKind::ExtraBilled,
            Some(15_300_000),
            Some("85"),
        ),
        view(
            30,
            SettlementKind::ExtraBilled,
            Some(FIXTURE_RATE),
            Some("83"),
        ),
        view(4, SettlementKind::ShortCarryFwd, None, None),
    ];
    assert_eq!(
        render_latest_extra_billed(&evs).unwrap().as_deref(),
        Some("Extra billed @1,52,000 inv 83")
    );
}

#[test]
fn invoice_extra_billed_render_other_kind_or_empty_is_none() {
    let evs = [
        view(
            3,
            SettlementKind::ExtraBilled,
            Some(FIXTURE_RATE),
            Some("83"),
        ),
        view(9, SettlementKind::ShortCarryFwd, None, None),
    ];
    assert_eq!(render_latest_extra_billed(&evs).unwrap(), None);
    let evs = [
        view(9, SettlementKind::ShortPriceDiff, None, None),
        view(
            3,
            SettlementKind::ExtraBilled,
            Some(FIXTURE_RATE),
            Some("83"),
        ),
    ];
    assert_eq!(render_latest_extra_billed(&evs).unwrap(), None);
    assert_eq!(render_latest_extra_billed(&[]).unwrap(), None);
}

#[test]
fn invoice_extra_billed_render_malformed_is_err() {
    let evs = [view(
        5,
        SettlementKind::ExtraBilled,
        Some(FIXTURE_RATE),
        None,
    )];
    assert!(
        render_latest_extra_billed(&evs).is_err(),
        "no invoice number"
    );
    let evs = [view(5, SettlementKind::ExtraBilled, None, Some("83"))];
    assert!(render_latest_extra_billed(&evs).is_err(), "no rate");
    let evs = [view(5, SettlementKind::ExtraBilled, Some(-1), Some("83"))];
    assert!(render_latest_extra_billed(&evs).is_err(), "negative rate");
}

#[test]
fn invoice_extra_billed_render_format_rate_inr() {
    for (paise, want) in [
        (15_200_000, "1,52,000"),
        (99_900, "999"),
        (100_000, "1,000"),
        (1_000_000_000, "1,00,00,000"),
        (15_200_050, "1,52,000.50"),
        (0, "0"),
        (5, "0.05"),
        (12_345_678_901, "12,34,56,789.01"),
    ] {
        assert_eq!(format_rate_inr(paise).unwrap(), want, "{paise} paise");
    }
    assert!(format_rate_inr(-1).is_err());
    assert!(format_rate_inr(i64::MIN).is_err());
    assert_eq!(
        format_rate_inr(i64::MAX).unwrap(),
        "92,23,37,20,36,85,47,758.07"
    );
}
