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
    EXTRA_BILLED_ACTION, EXTRA_BILLED_KIND, ExtraBilledCtx, ExtraBilledError, ExtraBilledStore,
    InvoiceLineWritten, LineAmount, M3_MEMBER_UI_PATH, M3_MEMBER_WA_PATH, M3_UI_PATH, M3_WA_PATH,
    NetMembership, NewInvoiceLine, SettlementEventView, SettlementKind, StepMode, TradeLock,
    append_extra_billed, append_extra_billed_unless_new_member, format_rate_inr, fr55_extra_qty_e4,
    render_latest_extra_billed, write_invoice_line,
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

// CR-064 net-member gate (v061 M3): the handover txn that makes the trade a net member skips the
// per-trade EXTRA_BILLED event; older members and non-members keep CR-037 unchanged.

fn run_gated(
    db: &FakeDb,
    lock: TradeLock,
    membership: NetMembership,
    line: &InvoiceLineWritten,
) -> (Result<Option<EventSeq>, ExtraBilledError>, Box<dyn Tx>) {
    let (mut tx, committed) = db.begin();
    let out = block_on(append_extra_billed_unless_new_member(
        &db,
        &mut tx,
        lock,
        TRADE,
        membership,
        line,
        ctx(),
    ));
    assert!(
        !committed.load(Ordering::SeqCst),
        "the gate must not commit"
    );
    (out, tx)
}

#[test]
fn invoice_extra_billed_new_member_skips() {
    let db = FakeDb::default();
    let (out, tx) = run_gated(
        &db,
        TradeLock::ForUpdate,
        NetMembership::NewInThisTxn,
        &fixture_line(),
    );
    assert_eq!(out, Ok(None));
    assert_eq!(db.append_calls(), 0);
    assert!(db.log().is_empty(), "zero store calls");
    block_on(tx.commit()).unwrap();
    assert!(db.committed().is_empty(), "nothing committed");
}

#[test]
fn invoice_extra_billed_new_member_skips_before_other_checks() {
    let db = FakeDb {
        fail_append: Some(Error::new(ErrorCode::Deadline, "unused")),
        ..FakeDb::default()
    };
    let other = InvoiceLineWritten {
        trade_id: TRADE + 1,
        ..fixture_line()
    };
    for lock in [TradeLock::ForShare, TradeLock::ForUpdate] {
        let (out, _tx) = run_gated(&db, lock, NetMembership::NewInThisTxn, &other);
        assert_eq!(out, Ok(None));
    }
    assert_eq!(db.append_calls(), 0);
}

#[test]
fn invoice_extra_billed_gate_delegates_for_non_new_members() {
    let line = fixture_line();
    let plain = FakeDb::default();
    let (want, tx, _) = run(&plain, Arm::Ui, TradeLock::ForUpdate, &line);
    want.unwrap();
    block_on(tx.commit()).unwrap();
    let want_after = plain.committed_events()[0].after.clone();
    assert_eq!(want_after.as_deref(), Some(expected_after(&line).as_str()));

    for membership in [NetMembership::NotMember, NetMembership::OlderNet] {
        let db = FakeDb::default();
        let (out, tx) = run_gated(&db, TradeLock::ForUpdate, membership, &line);
        let seq = out
            .unwrap()
            .unwrap_or_else(|| panic!("no event for {membership:?}"));
        block_on(tx.commit()).unwrap();
        let evs = db.committed_events();
        assert_eq!(evs.len(), 1, "{membership:?}");
        assert_eq!(evs[0].after, want_after, "{membership:?}");
        assert_eq!(evs[0].action, EXTRA_BILLED_ACTION);
        assert_eq!(db.committed()[0], Row::Event(seq, evs[0].clone()));
        assert_eq!(db.append_calls(), 1);
    }
}

#[test]
fn invoice_extra_billed_gate_keeps_cr037_refusals() {
    for membership in [NetMembership::NotMember, NetMembership::OlderNet] {
        let db = FakeDb::default();
        let (out, _tx) = run_gated(&db, TradeLock::ForShare, membership, &fixture_line());
        assert_eq!(out, Err(ExtraBilledError::NeedsExclusiveTradeLock));
        let other = InvoiceLineWritten {
            trade_id: TRADE + 1,
            ..fixture_line()
        };
        let (out, _tx) = run_gated(&db, TradeLock::ForUpdate, membership, &other);
        assert!(
            matches!(out, Err(ExtraBilledError::TradeMismatch { .. })),
            "{out:?}"
        );
        assert_eq!(db.append_calls(), 0);
    }
}

#[test]
fn invoice_extra_billed_fr55_qty_goldens() {
    use NetMembership::{NewInThisTxn, NotMember, OlderNet};
    assert_eq!(
        fr55_extra_qty_e4(OlderNet, 1_5000, 10_0000, 9_0000),
        Ok(5000)
    );
    assert_eq!(
        fr55_extra_qty_e4(NotMember, 2_0000, 10_0000, 10_5000),
        Ok(2_0000)
    );
    assert_eq!(fr55_extra_qty_e4(OlderNet, 5000, 10_0000, 9_0000), Ok(0));
    assert_eq!(
        fr55_extra_qty_e4(NewInThisTxn, 1_5000, 10_0000, 9_0000),
        Ok(0)
    );
    assert_eq!(
        fr55_extra_qty_e4(NewInThisTxn, i64::MIN, i64::MIN, 1),
        Ok(0)
    );
}

#[test]
fn invoice_extra_billed_fr55_qty_overflow() {
    use NetMembership::{NotMember, OlderNet};
    // qty - delivered_before overflows.
    assert_eq!(
        fr55_extra_qty_e4(OlderNet, 1, i64::MIN, 1),
        Err(ExtraBilledError::QtyOverflow)
    );
    assert_eq!(
        fr55_extra_qty_e4(NotMember, 1, i64::MAX, -1),
        Err(ExtraBilledError::QtyOverflow)
    );
    // added - open overflows.
    assert_eq!(
        fr55_extra_qty_e4(NotMember, i64::MIN, 1, 0),
        Err(ExtraBilledError::QtyOverflow)
    );
}

#[test]
fn invoice_extra_billed_later_over_delivery_older_net_member() {
    // An SP/CF member of an older net: 10 kg booked, 9 kg delivered before, 1.5 kg added now.
    let membership = NetMembership::OlderNet;
    let extra_e4 = fr55_extra_qty_e4(membership, 1_5000, 10_0000, 9_0000).unwrap();
    assert_eq!(extra_e4, 5000);

    let lines = crate::support::FakeStore::default();
    let db = FakeDb::default();
    let (mut tx, _) = db.begin();
    // The caller's per-trade FR-55 amount: 0.5 kg at Rs 1,52,000/kg.
    let amount = extra_e4 * FIXTURE_RATE / 10_000;
    let line_id = block_on(write_invoice_line(
        &lines,
        &mut tx,
        &NewInvoiceLine {
            invoice_id: FIXTURE_INVOICE,
            trade_id: Some(TRADE),
            net_id: None,
            rate_paise: FIXTURE_RATE,
            amount: LineAmount::Paise(amount),
        },
    ))
    .unwrap();
    let written = InvoiceLineWritten {
        trade_id: TRADE,
        invoice_id: FIXTURE_INVOICE,
        invoice_line_id: line_id,
        rate_paise: FIXTURE_RATE,
    };
    let seq = block_on(append_extra_billed_unless_new_member(
        &&db,
        &mut tx,
        TradeLock::ForUpdate,
        TRADE,
        membership,
        &written,
        ctx(),
    ))
    .unwrap();
    assert!(seq.is_some());
    block_on(tx.commit()).unwrap();

    let stored = lines.lines();
    assert_eq!(stored.len(), 1, "exactly one FR-55 line");
    assert_eq!(stored[0].0, line_id);
    assert_eq!(stored[0].1.trade_id, Some(TRADE));
    assert_eq!(stored[0].1.net_id, None);
    assert_eq!(stored[0].1.amount_p, 7_600_000);
    let evs = db.committed_events();
    assert_eq!(evs.len(), 1, "exactly one EXTRA_BILLED event");
    assert_eq!(
        evs[0].after.as_deref(),
        Some(expected_after(&written).as_str())
    );
    assert!(
        evs[0]
            .after
            .as_deref()
            .unwrap()
            .contains(&format!("\"kind\":\"{EXTRA_BILLED_KIND}\""))
    );
}

/// `M3_*_PATH` with `delivery_net` FOR UPDATE then `excess_entry` INSERT after `allocation`.
fn with_member_slots(path: &[(&'static str, StepMode)]) -> Vec<(&'static str, StepMode)> {
    let mut out = Vec::new();
    for step in path {
        out.push(*step);
        if *step == ("allocation", StepMode::Insert) {
            out.push(("delivery_net", StepMode::ForUpdate));
            out.push(("excess_entry", StepMode::Insert));
        }
    }
    out
}

#[test]
fn invoice_extra_billed_lock_order_member_paths() {
    let slots = crate::lint::lock_order();
    for (name, arm, base) in [
        ("WA", M3_MEMBER_WA_PATH, M3_WA_PATH),
        ("UI", M3_MEMBER_UI_PATH, M3_UI_PATH),
    ] {
        assert_eq!(
            arm.to_vec(),
            with_member_slots(base),
            "M3 member {name} arm"
        );
        let mut last = 0;
        for (slot, _) in arm {
            let idx = slots
                .iter()
                .position(|s| s == slot)
                .unwrap_or_else(|| panic!("lock_order.txt has no slot `{slot}` (member {name})"));
            assert!(
                idx >= last,
                "M3 member {name} arm: `{slot}` is out of lock order"
            );
            last = idx;
        }
        let at = |t: &str| arm.iter().position(|(s, _)| *s == t).unwrap();
        assert!(at("delivery_net") < at("excess_entry"), "member {name}");
        assert_eq!(
            arm.iter().filter(|(s, _)| *s == "trade").count(),
            1,
            "member {name}: one trade step"
        );
    }
    assert_eq!(M3_MEMBER_UI_PATH, &M3_MEMBER_WA_PATH[1..]);
}
