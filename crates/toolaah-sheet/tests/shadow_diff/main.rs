// U1.69 visible tests: M27 shadow diff with sheet reply time and error rate (FR-41, FR-98, GC-10).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the test-only `Sheet` impl; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod fakes;

use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use fakes::{FakeLog, FakeSheet, FakeSystem, Step, TestClock};
use toolaah_ports::{Error, ErrorCode, IstDate, Sheet, WriteCtx};
use toolaah_sheet::shadow_diff::{
    DiffRecord, Explanation, ExplanationKind, ShadowDiff, ShadowRecord, ShadowRun, SheetRow,
};
use toolaah_types::{Money, Qty};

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

type Op = ShadowDiff<FakeSheet, FakeSystem, FakeLog>;

fn op(sheet: FakeSheet, system: FakeSystem, log: FakeLog, clock: &TestClock) -> Op {
    ShadowDiff::new(sheet, system, log, Arc::new(clock.clone()))
}

fn row(n: u32, cells: &[&str]) -> SheetRow {
    SheetRow {
        row: n,
        cells: cells.iter().map(|c| c.to_string()).collect(),
    }
}

/// Sheet row for `rec` in the provisional layout.
fn row_of(n: u32, id: &str, rate: &str) -> SheetRow {
    row(n, &[id, "Ramesh", "Gold", "12.5", rate, "2026-11-28"])
}

fn rec(id: &str, rate_paise: i64) -> ShadowRecord {
    ShadowRecord {
        id: id.to_string(),
        party: "Ramesh".to_string(),
        commodity: "Gold".to_string(),
        qty: Qty::from_e4(125_000),
        rate: Money::from_paise(rate_paise),
        date: IstDate {
            year: 2026,
            month: 11,
            day: 28,
        },
    }
}

fn only_run(log: &FakeLog) -> ShadowRun {
    let runs = log.runs();
    assert_eq!(runs.len(), 1, "exactly one log write per run");
    runs.into_iter().next().unwrap()
}

#[test]
fn shadow_diff_at_fr_41_a_gc10_cases() {
    // (a) identical sides.
    let clock = TestClock::default();
    let log = FakeLog::default();
    let sheet = FakeSheet::new(clock.clone(), vec![row_of(2, "T-1", "7250.50")]);
    let o = op(
        sheet,
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );
    assert_eq!(block_on(o.shadow_diff()), Ok(0));
    let run = only_run(&log);
    assert!(run.diffs.is_empty());
    assert_eq!(run.measurement.unexplained, Some(0));

    // (b) rate differs, no logged edit.
    let log = FakeLog::default();
    let sheet = FakeSheet::new(clock.clone(), vec![row_of(2, "T-1", "7300")]);
    let o = op(
        sheet,
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );
    assert_eq!(block_on(o.shadow_diff()), Ok(1));
    let run = only_run(&log);
    assert_eq!(
        run.diffs,
        vec![DiffRecord {
            id: "T-1".to_string(),
            field: "rate".to_string(),
            db: "7250.50".to_string(),
            sheet: "7300.00".to_string(),
            reason: "unexplained".to_string(),
            explained: false,
        }]
    );
    assert_eq!(run.measurement.unexplained, Some(1));

    // (c) same with a ruling.
    let log = FakeLog::default();
    let sheet = FakeSheet::new(clock.clone(), vec![row_of(2, "T-1", "7300")]);
    let system = FakeSystem::new(vec![rec("T-1", 725_050)]).explain(
        "T-1",
        "rate",
        Explanation {
            kind: ExplanationKind::Ruling,
            note: "rate fixed by Dipen 28-11".to_string(),
        },
    );
    let o = op(sheet, system, log.clone(), &clock);
    assert_eq!(block_on(o.shadow_diff()), Ok(1));
    let run = only_run(&log);
    assert_eq!(run.diffs.len(), 1);
    let d = &run.diffs[0];
    assert_eq!(d.field, "rate");
    assert!(d.explained);
    assert!(
        d.reason.contains("rate fixed by Dipen 28-11"),
        "{}",
        d.reason
    );
    assert!(d.reason.contains("ruling"), "{}", d.reason);
    assert_eq!(run.measurement.unexplained, Some(0));
}

#[test]
fn shadow_diff_at_fr_98_a_reply_time_error_rate() {
    let clock = TestClock::default();
    let log = FakeLog::default();
    let ms = Duration::from_millis;
    let sheet = FakeSheet::new(clock.clone(), vec![row_of(2, "T-1", "7250.50")]).with_steps(vec![
        Step {
            took: ms(250),
            fail: false,
        },
        Step {
            took: ms(1200),
            fail: true,
        },
        Step {
            took: ms(40),
            fail: false,
        },
    ]);
    let o = op(
        sheet,
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );

    assert_eq!(block_on(o.shadow_diff()), Ok(0));
    let err = block_on(o.shadow_diff()).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(block_on(o.shadow_diff()), Ok(0));

    let runs = log.runs();
    assert_eq!(runs.len(), 3);
    let m: Vec<_> = runs.iter().map(|r| &r.measurement).collect();
    assert_eq!(
        m.iter().map(|m| m.sheet_calls).collect::<Vec<_>>(),
        [1, 1, 1]
    );
    assert_eq!(
        m.iter().map(|m| m.sheet_failures).collect::<Vec<_>>(),
        [0, 1, 0]
    );
    assert_eq!(m[0].reply_ms, [250]);
    assert_eq!(m[1].reply_ms, [1200]);
    assert_eq!(m[2].reply_ms, [40]);
    assert!(runs[1].diffs.is_empty());
    assert_eq!(m[1].unexplained, None);
    assert_eq!(m[0].unexplained, Some(0));
    assert_eq!(m[2].unexplained, Some(0));
}

/// Test-only port adapter: `shadow_diff` delegates to the unit; the rest belong to other units.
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
        self.0.shadow_diff().await
    }

    async fn rollback(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not this unit"))
    }
}

#[test]
fn shadow_diff_implements_port_against_mock() {
    let clock = TestClock::default();
    let log = FakeLog::default();
    // Sheet rows out of id order: T-3 differs in party and qty (explained by a logged edit on qty),
    // T-4 is only in the sheet, T-2 is only in the system, T-1 matches.
    let sheet = FakeSheet::new(
        clock.clone(),
        vec![
            row(2, &["T-4", "Ramesh", "Gold", "1", "100", "2026-11-28"]),
            row(
                3,
                &["T-3", "Suresh", "Gold", "12.4", "7250.5", "2026-11-28"],
            ),
            row_of(4, "T-1", "7250.50"),
        ],
    );
    let system = FakeSystem::new(vec![
        rec("T-3", 725_050),
        rec("T-2", 725_050),
        rec("T-1", 725_050),
    ])
    .explain(
        "T-3",
        "qty",
        Explanation {
            kind: ExplanationKind::LoggedEdit,
            note: "qty corrected in system".to_string(),
        },
    );
    let port = PortSheet(op(sheet, system, log.clone(), &clock));
    let dyn_port: &dyn Sheet = &port;

    assert_eq!(block_on(dyn_port.shadow_diff()), Ok(4));
    let run = only_run(&log);
    let got: Vec<(&str, &str, &str, &str, bool)> = run
        .diffs
        .iter()
        .map(|d| {
            (
                d.id.as_str(),
                d.field.as_str(),
                d.db.as_str(),
                d.sheet.as_str(),
                d.explained,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("T-2", "record", "T-2", "-", false),
            ("T-3", "party", "Ramesh", "Suresh", false),
            ("T-3", "qty", "12.5000", "12.4000", true),
            ("T-4", "record", "-", "T-4", false),
        ]
    );
    assert!(run.diffs[2].reason.contains("logged edit"));
    assert!(run.diffs[2].reason.contains("qty corrected in system"));
    assert_eq!(run.diffs[0].reason, "unexplained");
    assert_eq!(run.measurement.unexplained, Some(3));
}

/// Asserts the code and that the log holds no diff record.
fn assert_err_no_diffs(err: &Error, code: ErrorCode, log: &FakeLog, case: &str) {
    assert_eq!(err.code, code, "{case}: {err}");
    for r in log.runs() {
        assert!(r.diffs.is_empty(), "{case}: diffs logged on Err");
        assert_eq!(r.measurement.unexplained, None, "{case}");
    }
}

#[test]
fn shadow_diff_errors_typed_zero_writes() {
    let good = || row_of(3, "T-1", "7250.50");
    let bad_rows: Vec<(&str, Vec<SheetRow>, &str)> = vec![
        (
            "cell count",
            vec![row(3, &["T-1", "Ramesh", "Gold", "1", "100"])],
            "row[3]",
        ),
        (
            "empty id",
            vec![row(3, &["", "Ramesh", "Gold", "1", "100", "2026-11-28"])],
            "row[3].id",
        ),
        (
            "duplicate id",
            vec![row_of(2, "T-1", "7250.50"), good()],
            "row[3].id",
        ),
        (
            "5-dp qty",
            vec![row(
                3,
                &["T-1", "Ramesh", "Gold", "1.00001", "100", "2026-11-28"],
            )],
            "row[3].qty",
        ),
        (
            "3-dp rate",
            vec![row(
                3,
                &["T-1", "Ramesh", "Gold", "1", "100.005", "2026-11-28"],
            )],
            "row[3].rate",
        ),
        (
            "invalid date",
            vec![row(3, &["T-1", "Ramesh", "Gold", "1", "100", "2026-02-30"])],
            "row[3].date",
        ),
    ];
    for (case, rows, path) in bad_rows {
        let clock = TestClock::default();
        let log = FakeLog::default();
        let o = op(
            FakeSheet::new(clock.clone(), rows),
            FakeSystem::new(vec![rec("T-1", 725_050)]),
            log.clone(),
            &clock,
        );
        let err = block_on(o.shadow_diff()).unwrap_err();
        assert_err_no_diffs(&err, ErrorCode::Validation, &log, case);
        assert!(!err.fields.is_empty(), "{case}: no FieldErr");
        assert!(
            err.fields.iter().any(|f| f.path.starts_with(path)),
            "{case}: {:?}",
            err.fields
        );
        assert!(err.detail.contains("row 3"), "{case}: {}", err.detail);
        assert!(
            !err.detail.contains("Ramesh"),
            "{case}: detail echoes a cell"
        );
        assert_eq!(log.runs().len(), 1, "{case}: measurement logged");
    }

    // Seam failures.
    let clock = TestClock::default();
    let rows = || vec![row_of(2, "T-1", "7300")];

    let log = FakeLog::default();
    let sheet = FakeSheet::new(clock.clone(), rows()).with_steps(vec![Step {
        took: Duration::ZERO,
        fail: true,
    }]);
    let o = op(
        sheet,
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );
    let err = block_on(o.shadow_diff()).unwrap_err();
    assert_err_no_diffs(&err, ErrorCode::Internal, &log, "sheet read");

    let log = FakeLog::default();
    let mut system = FakeSystem::new(vec![rec("T-1", 725_050)]);
    system.fail_records = true;
    let o = op(
        FakeSheet::new(clock.clone(), rows()),
        system,
        log.clone(),
        &clock,
    );
    let err = block_on(o.shadow_diff()).unwrap_err();
    assert_err_no_diffs(&err, ErrorCode::Internal, &log, "records");

    let log = FakeLog::default();
    let mut system = FakeSystem::new(vec![rec("T-1", 725_050)]);
    system.fail_explanation = true;
    let o = op(
        FakeSheet::new(clock.clone(), rows()),
        system,
        log.clone(),
        &clock,
    );
    let err = block_on(o.shadow_diff()).unwrap_err();
    assert_err_no_diffs(&err, ErrorCode::Internal, &log, "explanation");

    // Log failure: Internal, one call, no retry, nothing stored.
    let log = FakeLog::failing();
    let o = op(
        FakeSheet::new(clock.clone(), rows()),
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );
    let err = block_on(o.shadow_diff()).unwrap_err();
    assert_err_no_diffs(&err, ErrorCode::Internal, &log, "log record");
    assert_eq!(log.calls(), 1);
    assert!(log.runs().is_empty());
}

#[test]
fn shadow_diff_runs_are_stateless() {
    let clock = TestClock::default();
    let log = FakeLog::default();
    let sheet = FakeSheet::new(
        clock.clone(),
        vec![row_of(2, "T-1", "7300"), row_of(3, "T-9", "1")],
    );
    let o = op(
        sheet,
        FakeSystem::new(vec![rec("T-1", 725_050)]),
        log.clone(),
        &clock,
    );
    let first = block_on(o.shadow_diff());
    let second = block_on(o.shadow_diff());
    assert_eq!(first, Ok(2));
    assert_eq!(first, second);
    let runs = log.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].diffs, runs[1].diffs);
    assert_eq!(runs[0].diffs.len(), 2);
}
