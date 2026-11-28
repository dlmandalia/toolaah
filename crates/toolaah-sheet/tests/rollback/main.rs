// U1.70 visible tests: M27 rollback drill to sheet-as-master, 0 lost events (FR-107, ADR-003).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the test-only `Sheet` impl; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod fakes;

use std::future::Future;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use fakes::{Call, Calls, FakeCore, FakeSheet};
use toolaah_ports::{Error, ErrorCode, Sheet, Source, WriteCtx};
use toolaah_sheet::rollback::{Rollback, RollbackEvent};

/// Std-only block-on (as in contracts/ports/tests/ports.rs); tokio is not a dependency.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

type Op = Rollback<FakeCore, FakeSheet>;

fn ctx() -> WriteCtx {
    let mut c = WriteCtx::new(Source::System, "ops");
    c.msg_id = Some("drill-1".to_string());
    c
}

fn ev(seq: i64) -> RollbackEvent {
    RollbackEvent {
        seq,
        cells: vec![format!("T-{seq}"), "Ramesh".to_string(), format!("{seq}.5")],
    }
}

fn evs(seqs: impl IntoIterator<Item = i64>) -> Vec<RollbackEvent> {
    seqs.into_iter().map(ev).collect()
}

/// Asserts a successful run: every call got `ctx`, the log ends with the one hand-over.
fn assert_ok_run(calls: &Calls, sheet: &FakeSheet, want: &WriteCtx) {
    let log = calls.all();
    assert!(log.iter().all(|c| c.ctx() == want), "same ctx everywhere");
    assert_eq!(
        log.last(),
        Some(&Call::HandOver(want.clone())),
        "hand-over last"
    );
    assert_eq!(calls.hand_over_calls(), 1);
    assert!(sheet.writable());
}

#[test]
fn rollback_at_fr_107_a_zero_lost_events() {
    let calls = Calls::default();
    let core: Vec<RollbackEvent> = evs(1..=20);
    // Sheet shows 1..=12 minus 5 and 9; 13..=20 are still in the outbox.
    let shown = evs((1..=12).filter(|s| *s != 5 && *s != 9));
    let sheet = FakeSheet::new(&calls, shown);
    let op = Rollback::new(FakeCore::new(&calls, core.clone()), sheet.clone());
    let c = ctx();

    assert_eq!(block_on(op.rollback(&c)), Ok(()));

    let rows = sheet.rows();
    for e in &core {
        assert_eq!(rows.get(&e.seq), Some(&e.cells), "seq {} lost", e.seq);
    }
    assert!(sheet.writable());
    assert_eq!(
        calls.pushes(),
        vec![vec![5, 9, 13, 14, 15, 16, 17, 18, 19, 20]]
    );
    assert_ok_run(&calls, &sheet, &c);
}

/// Test-only port adapter: `rollback` delegates to the unit; the rest belong to other units.
struct PortSheet(Op);

#[async_trait]
impl Sheet for PortSheet {
    async fn mirror(&self, _payload: String) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not this unit"))
    }

    async fn import(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not this unit"))
    }

    async fn shadow_diff(&self) -> Result<u32, Error> {
        Err(Error::new(ErrorCode::Internal, "not this unit"))
    }

    async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error> {
        self.0.rollback(ctx).await
    }
}

fn port(core: FakeCore, sheet: FakeSheet) -> PortSheet {
    PortSheet(Rollback::new(core, sheet))
}

#[test]
fn rollback_implements_port_against_mock() {
    let c = ctx();

    // Drill through the port: 2 and 4 missing, 99 is a sheet-only row.
    let calls = Calls::default();
    let mut shown = evs([1, 3]);
    let sheet_only = RollbackEvent {
        seq: 99,
        cells: vec!["hand-typed".to_string()],
    };
    shown.push(sheet_only.clone());
    let sheet = FakeSheet::new(&calls, shown);
    let p = port(FakeCore::new(&calls, evs(1..=4)), sheet.clone());
    let dyn_port: &dyn Sheet = &p;
    assert_eq!(block_on(dyn_port.rollback(&c)), Ok(()));
    assert_eq!(
        calls.all(),
        vec![
            Call::CoreEvents(c.clone()),
            Call::SheetSeqs(c.clone()),
            Call::Push(c.clone(), vec![2, 4]),
            Call::SheetSeqs(c.clone()),
            Call::HandOver(c.clone()),
        ]
    );
    let rows = sheet.rows();
    for e in evs(1..=4) {
        assert_eq!(rows.get(&e.seq), Some(&e.cells));
    }
    assert_eq!(
        rows.get(&99),
        Some(&sheet_only.cells),
        "sheet-only row untouched"
    );
    assert_ok_run(&calls, &sheet, &c);

    // Second run: nothing missing, no push, one hand-over.
    calls.clear();
    sheet.set_read_only();
    assert_eq!(block_on(dyn_port.rollback(&c)), Ok(()));
    assert!(calls.pushes().is_empty());
    assert_eq!(sheet.rows(), rows);
    assert_ok_run(&calls, &sheet, &c);

    // Empty core: no push, one hand-over.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, Vec::new());
    let p = port(FakeCore::new(&calls, Vec::new()), sheet.clone());
    let dyn_port: &dyn Sheet = &p;
    assert_eq!(block_on(dyn_port.rollback(&c)), Ok(()));
    assert!(calls.pushes().is_empty());
    assert!(sheet.rows().is_empty());
    assert_ok_run(&calls, &sheet, &c);

    // Empty core, sheet with its own rows: not a loss, left alone.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, vec![sheet_only.clone()]);
    let p = port(FakeCore::new(&calls, Vec::new()), sheet.clone());
    let dyn_port: &dyn Sheet = &p;
    assert_eq!(block_on(dyn_port.rollback(&c)), Ok(()));
    assert!(calls.pushes().is_empty());
    assert_eq!(sheet.rows().get(&99), Some(&sheet_only.cells));
    assert_ok_run(&calls, &sheet, &c);
}

/// Runs a failing drill and checks the shared error rules; returns the error and the call log.
fn failing(core: FakeCore, sheet: &FakeSheet, calls: &Calls) -> (Error, Vec<Call>) {
    let op = Rollback::new(core, sheet.clone());
    let err = block_on(op.rollback(&ctx())).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(sheet.hand_overs(), 0, "no hand-over took effect");
    assert!(!sheet.writable(), "sheet still read-only");
    assert!(!err.detail.contains("Ramesh"), "detail never echoes cells");
    (err, calls.all())
}

#[test]
fn rollback_errors_typed_zero_writes() {
    let c = ctx();

    // Core listing fails: nothing else is called.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, evs([1]));
    let (_, log) = failing(FakeCore::new(&calls, evs(1..=3)).failing(), &sheet, &calls);
    assert_eq!(log, vec![Call::CoreEvents(c.clone())]);

    // First sheet listing fails: no push, no hand-over.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, evs([1])).fail_seqs(0);
    let (_, log) = failing(FakeCore::new(&calls, evs(1..=3)), &sheet, &calls);
    assert_eq!(
        log,
        vec![Call::CoreEvents(c.clone()), Call::SheetSeqs(c.clone())]
    );

    // A push fails (the second of three batches): no further call.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, Vec::new()).fail_push(1);
    let (_, log) = failing(FakeCore::new(&calls, evs(1..=1001)), &sheet, &calls);
    assert_eq!(calls.push_sizes(), vec![500, 500]);
    assert!(matches!(log.last(), Some(Call::Push(..))));
    assert_eq!(calls.hand_over_calls(), 0);

    // Second sheet listing fails: no hand-over.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, evs([1])).fail_seqs(1);
    let (_, log) = failing(FakeCore::new(&calls, evs(1..=3)), &sheet, &calls);
    assert_eq!(log.last(), Some(&Call::SheetSeqs(c.clone())));
    assert_eq!(calls.hand_over_calls(), 0);

    // Hand-over itself fails: it was the last call and took no effect.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, evs([1])).fail_hand_over();
    let (_, log) = failing(FakeCore::new(&calls, evs(1..=3)), &sheet, &calls);
    assert_eq!(log.last(), Some(&Call::HandOver(c.clone())));
    assert_eq!(calls.hand_over_calls(), 1);

    // Events still missing after the push: no hand-over, detail names count and lowest seq.
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, evs([1])).drop_seq(3);
    let (err, log) = failing(FakeCore::new(&calls, evs(1..=4)), &sheet, &calls);
    assert!(err.detail.contains("missing"), "detail: {}", err.detail);
    assert!(err.detail.contains("1 event"), "detail: {}", err.detail);
    assert!(
        err.detail.contains("lowest seq 3"),
        "detail: {}",
        err.detail
    );
    assert_eq!(log.last(), Some(&Call::SheetSeqs(c.clone())));
    assert_eq!(calls.hand_over_calls(), 0);
}

#[test]
fn rollback_batches_at_most_500_rows() {
    let calls = Calls::default();
    let sheet = FakeSheet::new(&calls, Vec::new());
    // Core order shuffled: pushes must still go out in ascending seq order.
    let mut core = evs(1..=1001);
    core.reverse();
    let op = Rollback::new(FakeCore::new(&calls, core), sheet.clone());
    let c = ctx();

    assert_eq!(block_on(op.rollback(&c)), Ok(()));

    assert_eq!(calls.push_sizes(), vec![500, 500, 1]);
    let pushed: Vec<i64> = calls.pushes().concat();
    assert_eq!(pushed, (1..=1001).collect::<Vec<i64>>());
    assert_eq!(sheet.rows().len(), 1001);
    assert_ok_run(&calls, &sheet, &c);
}
