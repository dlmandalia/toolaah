//! CR-131 `SheetService` tests: the combined M27 `Sheet` impl behind `Arc<dyn Sheet>` delegates
//! each port method to its operation over the existing fakes, and returns the operation's result
//! unchanged (spec items 8a-8e). No database; the fakes are ready at once and run on `block_on`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the fakes returning it; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

#[allow(dead_code)]
#[path = "../mirror/fake.rs"]
mod mirror_fake;
#[allow(dead_code)]
#[path = "../rollback/fakes.rs"]
mod rollback_fakes;
#[allow(dead_code)]
#[path = "../shadow_diff/fakes.rs"]
mod shadow_fakes;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mirror_fake::{Kind, block_on, core, row};
use rollback_fakes::{Call, Calls, FakeCore};
use shadow_fakes::{FakeLog, FakeSystem, Step, TestClock};
use toolaah_ports::{Error, ErrorCode, IstDate, Sheet, Source, WriteCtx};
use toolaah_sheet::import::{
    HistoryImport, ImportRecord, ImportSide, ImportStore, OldExcessNote, SheetRow, SheetSource,
};
use toolaah_sheet::mirror::{Access, Mirror};
use toolaah_sheet::rollback::{Rollback, RollbackEvent};
use toolaah_sheet::service::SheetService;
use toolaah_sheet::shadow_diff::{self, ShadowDiff, ShadowRecord};
use toolaah_types::{Money, Qty};

/// Import source fake: a fixed row list or a fixed error.
struct FakeSource(Result<Vec<SheetRow>, Error>);

impl SheetSource for FakeSource {
    async fn rows(&self) -> Result<Vec<SheetRow>, Error> {
        self.0.clone()
    }
}

#[derive(Default)]
struct StoreState {
    staged: Vec<ImportRecord>,
    committed: Vec<ImportRecord>,
    commits: usize,
    rollbacks: usize,
    fail_commit: bool,
}

/// Import store fake: stages records, moves them to `committed` on commit. Clones share state.
#[derive(Clone, Default)]
struct FakeStore(Arc<Mutex<StoreState>>);

impl FakeStore {
    fn committed(&self) -> Vec<ImportRecord> {
        self.0.lock().unwrap().committed.clone()
    }

    fn commits(&self) -> usize {
        self.0.lock().unwrap().commits
    }

    fn rollbacks(&self) -> usize {
        self.0.lock().unwrap().rollbacks
    }
}

impl ImportStore for FakeStore {
    async fn write_records(&self, _ctx: &WriteCtx, batch: &[ImportRecord]) -> Result<(), Error> {
        self.0.lock().unwrap().staged.extend_from_slice(batch);
        Ok(())
    }

    async fn write_notes(&self, _ctx: &WriteCtx, _batch: &[OldExcessNote]) -> Result<(), Error> {
        Ok(())
    }

    async fn commit(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        let mut s = self.0.lock().unwrap();
        s.commits += 1;
        if s.fail_commit {
            return Err(Error::new(ErrorCode::RetryExhausted, "store down"));
        }
        let staged = std::mem::take(&mut s.staged);
        s.committed.extend(staged);
        Ok(())
    }

    fn rollback(&self) {
        let mut s = self.0.lock().unwrap();
        s.rollbacks += 1;
        s.staged.clear();
    }
}

/// What each fake does; `Cfg::default()` is the happy path.
#[derive(Clone, Default)]
struct Cfg {
    /// Fail the first mirror seam call of this kind.
    mirror_fail: Option<Kind>,
    /// Import source error instead of rows.
    source_fail: Option<Error>,
    store_fail_commit: bool,
    /// Shadow sheet rows; `None` uses [`shadow_rows`].
    shadow_rows: Option<Vec<shadow_diff::SheetRow>>,
    shadow_read_fail: bool,
    core_fail: bool,
    hand_over_fail: bool,
}

/// Every fake handle, for checks after a call.
struct Handles {
    mirror: mirror_fake::FakeSheet,
    store: FakeStore,
    log: FakeLog,
    calls: Calls,
    master: rollback_fakes::FakeSheet,
}

type Service = SheetService<
    mirror_fake::FakeSheet,
    FakeSource,
    FakeStore,
    shadow_fakes::FakeSheet,
    FakeSystem,
    FakeLog,
    FakeCore,
    rollback_fakes::FakeSheet,
>;

fn ctx() -> WriteCtx {
    let mut c = WriteCtx::new(Source::System, "ops");
    c.msg_id = Some("cr131-1".to_string());
    c
}

const PAYLOAD: &str = r#"{"tab":"stock","rows":[{"id":"S-1","cells":["bar","999.9"]},{"id":"S-2","cells":["coin","1"]}]}"#;

fn booking(i: usize) -> SheetRow {
    SheetRow {
        row_key: format!("Trades!{i}"),
        booking_ref: format!("B{i}"),
        legal_entity: "LE-A".into(),
        party: "P1".into(),
        commodity: "GOLD".into(),
        side: "buy".into(),
        qty: "1".into(),
        rate: "100".into(),
        date: "2024-01-15".into(),
        old_excess: String::new(),
    }
}

fn booking_record(i: usize) -> ImportRecord {
    ImportRecord {
        row_key: format!("Trades!{i}"),
        booking_ref: format!("B{i}"),
        legal_entity: "LE-A".into(),
        party: "P1".into(),
        commodity: "GOLD".into(),
        side: ImportSide::Buy,
        qty: Qty::from_e4(10_000),
        rate: Money::from_paise(10_000),
        trade_day: IstDate {
            year: 2024,
            month: 1,
            day: 15,
        },
    }
}

fn shadow_row(n: u32, cells: &[&str]) -> shadow_diff::SheetRow {
    shadow_diff::SheetRow {
        row: n,
        cells: cells.iter().map(|c| c.to_string()).collect(),
    }
}

/// T-1 matches, T-2 differs in qty, T-3 is only on the sheet: two diffs.
fn shadow_rows() -> Vec<shadow_diff::SheetRow> {
    vec![
        shadow_row(
            2,
            &["T-1", "Ramesh", "Gold", "12.5", "7250.50", "2026-11-28"],
        ),
        shadow_row(
            3,
            &["T-2", "Ramesh", "Gold", "12.4", "7250.50", "2026-11-28"],
        ),
        shadow_row(4, &["T-3", "Ramesh", "Gold", "1", "100", "2026-11-28"]),
    ]
}

fn shadow_record(id: &str) -> ShadowRecord {
    ShadowRecord {
        id: id.to_string(),
        party: "Ramesh".to_string(),
        commodity: "Gold".to_string(),
        qty: Qty::from_e4(125_000),
        rate: Money::from_paise(725_050),
        date: IstDate {
            year: 2026,
            month: 11,
            day: 28,
        },
    }
}

fn ev(seq: i64) -> RollbackEvent {
    RollbackEvent {
        seq,
        cells: vec![format!("T-{seq}"), "Ramesh".to_string()],
    }
}

/// The four bare operations over one set of fakes, and the fake handles.
struct Ops {
    mirror: Mirror<mirror_fake::FakeSheet>,
    import: HistoryImport<FakeSource, FakeStore>,
    shadow: ShadowDiff<shadow_fakes::FakeSheet, FakeSystem, FakeLog>,
    rollback: Rollback<FakeCore, rollback_fakes::FakeSheet>,
    handles: Handles,
}

/// Builds the four operations over fresh fakes configured by `cfg`.
fn ops(cfg: &Cfg) -> Ops {
    let mirror = mirror_fake::FakeSheet::with_access(&[(core(), Access::Edit)]);
    if let Some(kind) = cfg.mirror_fail {
        mirror.fail_on(kind, 0);
    }

    let source = match &cfg.source_fail {
        Some(e) => FakeSource(Err(e.clone())),
        None => FakeSource(Ok(vec![booking(0), booking(1)])),
    };
    let store = FakeStore::default();
    store.0.lock().unwrap().fail_commit = cfg.store_fail_commit;

    let clock = TestClock::default();
    let rows = cfg.shadow_rows.clone().unwrap_or_else(shadow_rows);
    let reader = shadow_fakes::FakeSheet::new(clock.clone(), rows).with_steps(vec![Step {
        took: Duration::from_millis(40),
        fail: cfg.shadow_read_fail,
    }]);
    let system = FakeSystem::new(vec![shadow_record("T-1"), shadow_record("T-2")]);
    let log = FakeLog::default();

    let calls = Calls::default();
    let mut core_fake = FakeCore::new(&calls, (1..=5).map(ev).collect());
    if cfg.core_fail {
        core_fake = core_fake.failing();
    }
    let mut master = rollback_fakes::FakeSheet::new(&calls, vec![ev(1), ev(3)]);
    if cfg.hand_over_fail {
        master = master.fail_hand_over();
    }

    let handles = Handles {
        mirror: mirror.clone(),
        store: store.clone(),
        log: log.clone(),
        calls,
        master: master.clone(),
    };
    Ops {
        mirror: Mirror::new(mirror, core()),
        import: HistoryImport::new(source, store),
        shadow: ShadowDiff::new(reader, system, log, Arc::new(clock)),
        rollback: Rollback::new(core_fake, master),
        handles,
    }
}

/// The service over fresh fakes, as the port object.
fn port(cfg: &Cfg) -> (Arc<dyn Sheet>, Handles) {
    let o = ops(cfg);
    let service: Service = SheetService::new(o.mirror, o.import, o.shadow, o.rollback);
    (Arc::new(service), o.handles)
}

/// (code, detail, fields) of an error, for exact comparison.
fn parts(e: &Error) -> (ErrorCode, String, Vec<String>) {
    (
        e.code,
        e.detail.to_string(),
        e.fields.iter().map(|f| format!("{f:?}")).collect(),
    )
}

#[test]
fn service_a_mirror_delegates_to_mirror() {
    let (sheet, h) = port(&Cfg::default());
    assert_eq!(block_on(sheet.mirror(PAYLOAD.to_string())), Ok(()));
    assert_eq!(
        h.mirror.rows("stock"),
        vec![row("S-1", &["bar", "999.9"]), row("S-2", &["coin", "1"])]
    );
    assert_eq!(h.mirror.writes(), vec![2]);

    let (sheet, h) = port(&Cfg::default());
    let e = block_on(sheet.mirror(r#"{"tab":"","rows":[]}"#.to_string())).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(
        h.mirror.calls().is_empty(),
        "invalid payload: zero sheet calls"
    );
}

#[test]
fn service_b_import_delegates_to_history_import() {
    let (sheet, h) = port(&Cfg::default());
    assert_eq!(block_on(sheet.import(&ctx())), Ok(()));
    assert_eq!(
        h.store.committed(),
        vec![booking_record(0), booking_record(1)]
    );
    assert_eq!(h.store.commits(), 1);

    let cfg = Cfg {
        source_fail: Some(Error::new(ErrorCode::Busy, "sheet api 503")),
        ..Cfg::default()
    };
    let (sheet, h) = port(&cfg);
    let e = block_on(sheet.import(&ctx())).unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(
        e.detail,
        "sheet import: source failed: BUSY (sheet api 503)"
    );
    assert_eq!(h.store.commits(), 0);
    assert!(h.store.committed().is_empty());
}

#[test]
fn service_c_shadow_diff_delegates_to_shadow_diff() {
    let (sheet, h) = port(&Cfg::default());
    assert_eq!(block_on(sheet.shadow_diff()), Ok(2));
    assert_eq!(h.log.calls(), 1);
    let runs = h.log.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].diffs.len(), 2);
    assert_eq!(runs[0].measurement.reply_ms, vec![40]);

    // A sheet that matches the system: zero diffs, still one logged run.
    let cfg = Cfg {
        shadow_rows: Some(vec![
            shadow_row(
                2,
                &["T-1", "Ramesh", "Gold", "12.5", "7250.50", "2026-11-28"],
            ),
            shadow_row(
                3,
                &["T-2", "Ramesh", "Gold", "12.5", "7250.50", "2026-11-28"],
            ),
        ]),
        ..Cfg::default()
    };
    let (sheet, h) = port(&cfg);
    assert_eq!(block_on(sheet.shadow_diff()), Ok(0));
    assert_eq!(h.log.calls(), 1);
    assert_eq!(h.log.runs().len(), 1);
}

#[test]
fn service_d_rollback_delegates_to_rollback() {
    let (sheet, h) = port(&Cfg::default());
    assert_eq!(block_on(sheet.rollback(&ctx())), Ok(()));
    let rows = h.master.rows();
    for seq in 1..=5 {
        assert_eq!(rows.get(&seq), Some(&ev(seq).cells), "seq {seq} lost");
    }
    assert_eq!(h.calls.pushes(), vec![vec![2, 4, 5]]);
    assert_eq!(h.master.hand_overs(), 1);
    assert!(h.master.writable());
    assert_eq!(h.calls.all().last(), Some(&Call::HandOver(ctx())));

    let cfg = Cfg {
        core_fail: true,
        ..Cfg::default()
    };
    let (sheet, h) = port(&cfg);
    let e = block_on(sheet.rollback(&ctx())).unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(e.detail, "core event list failed");
    assert!(h.calls.pushes().is_empty(), "no push");
    assert_eq!(h.calls.hand_over_calls(), 0, "no hand-over");
    assert!(!h.master.writable());
}

#[test]
fn service_e_port_errors_equal_operation_errors() {
    let bad_row = Cfg {
        shadow_rows: Some(vec![shadow_row(
            7,
            &["T-1", "Ramesh", "Gold", "x", "1", "2026-11-28"],
        )]),
        ..Cfg::default()
    };
    let cases = [
        Cfg {
            mirror_fail: Some(Kind::ListAccess),
            ..Cfg::default()
        },
        Cfg {
            mirror_fail: Some(Kind::Write),
            ..Cfg::default()
        },
        Cfg {
            source_fail: Some(Error::new(ErrorCode::Busy, "sheet api 503")),
            ..Cfg::default()
        },
        Cfg {
            store_fail_commit: true,
            ..Cfg::default()
        },
        Cfg {
            shadow_read_fail: true,
            ..Cfg::default()
        },
        bad_row,
        Cfg {
            core_fail: true,
            ..Cfg::default()
        },
        Cfg {
            hand_over_fail: true,
            ..Cfg::default()
        },
    ];
    let mut compared = 0;
    for cfg in &cases {
        let c = ctx();
        let o = ops(cfg);
        let bare = [
            block_on(o.mirror.mirror(PAYLOAD.to_string())).err(),
            block_on(o.mirror.mirror("not json".to_string())).err(),
            block_on(o.import.import(&c)).err(),
            block_on(o.shadow.shadow_diff()).err(),
            block_on(o.rollback.rollback(&c)).err(),
        ];
        let (sheet, h) = port(cfg);
        let through = [
            block_on(sheet.mirror(PAYLOAD.to_string())).err(),
            block_on(sheet.mirror("not json".to_string())).err(),
            block_on(sheet.import(&c)).err(),
            block_on(sheet.shadow_diff()).err(),
            block_on(sheet.rollback(&c)).err(),
        ];
        for (b, t) in bare.iter().zip(&through) {
            assert_eq!(b.as_ref().map(parts), t.as_ref().map(parts));
            compared += usize::from(b.is_some());
        }
        if cfg.store_fail_commit {
            assert_eq!(h.store.rollbacks(), 1, "store rolled back through the port");
        }
    }
    // Every case fails one operation, and the invalid payload fails every time.
    assert_eq!(compared, cases.len() * 2);
}
