#![cfg(feature = "postgres")]
//! CR-131 `PgCoreEvents` against the `compose.test.yml` `db` profile (`TOOLAAH_TEST_DB_URL`,
//! password via `PGPASSWORD`). Each test gets its own schema with `0010_event_ledger.sql` applied
//! and drops it at the end. With the variable unset every test prints
//! `SKIP pg: TOOLAAH_TEST_DB_URL unset` and returns. Test names carry the spec item (9a-9e).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the fakes returning it; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod harness;
#[allow(dead_code)]
#[path = "../mirror/fake.rs"]
mod mirror_fake;
#[allow(dead_code)]
#[path = "../rollback/fakes.rs"]
mod rollback_fakes;
#[allow(dead_code)]
#[path = "../shadow_diff/fakes.rs"]
mod shadow_fakes;

use std::sync::Arc;

use harness::{NewEvent, test_db};
use rollback_fakes::{Call, Calls};
use shadow_fakes::{FakeLog, FakeSystem, TestClock};
use toolaah_ports::{Error, Sheet, Source, WriteCtx};
use toolaah_sheet::import::{
    HistoryImport, ImportRecord, ImportStore, OldExcessNote, SheetRow, SheetSource,
};
use toolaah_sheet::mirror::Mirror;
use toolaah_sheet::pg::PgCoreEvents;
use toolaah_sheet::rollback::{CoreEvents, Rollback, RollbackEvent};
use toolaah_sheet::service::SheetService;
use toolaah_sheet::shadow_diff::ShadowDiff;

fn ctx() -> WriteCtx {
    let mut c = WriteCtx::new(Source::System, "ops");
    c.msg_id = Some("cr131-pg".to_string());
    c
}

/// Seq 1 and 3 with every nullable column NULL; seq 2 with all four set (reverses seq 1).
fn events() -> [NewEvent<'static>; 3] {
    [
        NewEvent {
            seq: 3,
            at: "2026-12-12 23:59:59.5+05:30",
            actor: "core",
            source: "system",
            action: "stock.adjust",
            object_type: "stock",
            object_id: "7",
            version: 3,
            msg_id: None,
            reverses_seq: None,
            before: None,
            after: None,
        },
        NewEvent {
            seq: 1,
            at: "2026-12-13 10:15:30.123456+05:30",
            actor: "919800000001",
            source: "wa",
            action: "trade.create",
            object_type: "trade",
            object_id: "41",
            version: 1,
            msg_id: None,
            reverses_seq: None,
            before: None,
            after: None,
        },
        NewEvent {
            seq: 2,
            at: "2026-12-13T00:00:00Z",
            actor: "ops",
            source: "ui",
            action: "trade.reverse",
            object_type: "trade",
            object_id: "41",
            version: 2,
            msg_id: Some("wamid-2"),
            reverses_seq: Some(1),
            before: Some(r#"{"qty":5}"#),
            after: Some(r#"{"qty":0}"#),
        },
    ]
}

fn cells(c: &[&str]) -> Vec<String> {
    c.iter().map(|s| s.to_string()).collect()
}

/// The three rows of [`events`] as the store must return them.
fn expected() -> Vec<RollbackEvent> {
    vec![
        RollbackEvent {
            seq: 1,
            cells: cells(&[
                "1",
                "2026-12-13T04:45:30.123456Z",
                "919800000001",
                "wa",
                "trade.create",
                "trade",
                "41",
                "1",
                "",
                "",
                "",
                "",
            ]),
        },
        RollbackEvent {
            seq: 2,
            cells: cells(&[
                "2",
                "2026-12-13T00:00:00.000000Z",
                "ops",
                "ui",
                "trade.reverse",
                "trade",
                "41",
                "2",
                "wamid-2",
                "1",
                r#"{"qty": 5}"#,
                r#"{"qty": 0}"#,
            ]),
        },
        RollbackEvent {
            seq: 3,
            cells: cells(&[
                "3",
                "2026-12-12T18:29:59.500000Z",
                "core",
                "system",
                "stock.adjust",
                "stock",
                "7",
                "3",
                "",
                "",
                "",
                "",
            ]),
        },
    ]
}

#[tokio::test]
async fn t9a_empty_event_table_is_empty_list() {
    let Some(db) = test_db("empty").await else {
        return;
    };
    let store = PgCoreEvents::new(db.pool.clone());
    assert_eq!(store.events(&ctx()).await, Ok(vec![]));
    db.drop_schema().await;
}

#[tokio::test]
async fn t9b_rows_in_seq_order_with_exact_cells_in_utc() {
    let Some(db) = test_db("cells").await else {
        return;
    };
    for e in &events() {
        db.insert_event(e).await;
    }

    let ist = db.pool_in_zone("Asia/Kolkata").await;
    let zone: String = sqlx::query_scalar("SHOW TimeZone")
        .fetch_one(&ist)
        .await
        .unwrap();
    assert_eq!(zone, "Asia/Kolkata");
    let local: String = sqlx::query_scalar("SELECT at::text FROM event WHERE seq = 1")
        .fetch_one(&ist)
        .await
        .unwrap();
    assert_eq!(
        local, "2026-12-13 10:15:30.123456+05:30",
        "session is in IST"
    );

    let got = PgCoreEvents::new(ist.clone()).events(&ctx()).await.unwrap();
    assert_eq!(got, expected());
    assert!(got.iter().all(|e| e.cells.len() == 12));
    ist.close().await;

    let got = PgCoreEvents::new(db.pool.clone()).events(&ctx()).await;
    assert_eq!(got, Ok(expected()), "same cells in a UTC session");
    db.drop_schema().await;
}

#[tokio::test]
async fn t9c_events_writes_nothing() {
    let Some(db) = test_db("nowrite").await else {
        return;
    };
    for e in &events() {
        db.insert_event(e).await;
    }
    let count = db.event_count().await;
    let head = db.ledger_head().await;
    assert_eq!(count, 3);
    assert_eq!(head.len(), 1);

    let store = PgCoreEvents::new(db.pool.clone());
    assert_eq!(store.events(&ctx()).await.unwrap().len(), 3);
    assert_eq!(store.events(&ctx()).await.unwrap().len(), 3);

    assert_eq!(db.event_count().await, count);
    assert_eq!(db.ledger_head().await, head);
    db.drop_schema().await;
}

#[tokio::test]
async fn t9d_closed_pool_is_fixed_seam_error() {
    let Some(db) = test_db("closed").await else {
        return;
    };
    let closed = db.pool_in_zone("UTC").await;
    closed.close().await;
    let e = PgCoreEvents::new(closed).events(&ctx()).await.unwrap_err();
    assert!(
        e.detail == "db: query failed" || e.detail == "db: pool timed out",
        "fixed detail, got {:?}",
        e.detail
    );
    assert!(!e.detail.contains(&db.url));
    assert!(!e.detail.contains(&db.schema));
    db.drop_schema().await;
}

/// Import source with no rows.
struct NoRows;

impl SheetSource for NoRows {
    async fn rows(&self) -> Result<Vec<SheetRow>, Error> {
        Ok(Vec::new())
    }
}

/// Import store that is never reached (no rows means no store call).
struct NoStore;

impl ImportStore for NoStore {
    async fn write_records(&self, _ctx: &WriteCtx, _batch: &[ImportRecord]) -> Result<(), Error> {
        Ok(())
    }

    async fn write_notes(&self, _ctx: &WriteCtx, _batch: &[OldExcessNote]) -> Result<(), Error> {
        Ok(())
    }

    async fn commit(&self, _ctx: &WriteCtx) -> Result<(), Error> {
        Ok(())
    }

    fn rollback(&self) {}
}

#[tokio::test]
async fn t9e_service_rollback_over_pg_core_events() {
    let Some(db) = test_db("service").await else {
        return;
    };
    for e in &events() {
        db.insert_event(e).await;
    }

    let calls = Calls::default();
    // The sheet already shows seq 2; 1 and 3 are missing and get pushed.
    let master = rollback_fakes::FakeSheet::new(
        &calls,
        vec![RollbackEvent {
            seq: 2,
            cells: expected()[1].cells.clone(),
        }],
    );
    let clock = TestClock::default();
    let service = SheetService::new(
        Mirror::new(mirror_fake::FakeSheet::default(), mirror_fake::core()),
        HistoryImport::new(NoRows, NoStore),
        ShadowDiff::new(
            shadow_fakes::FakeSheet::new(clock.clone(), Vec::new()),
            FakeSystem::default(),
            FakeLog::default(),
            Arc::new(clock),
        ),
        Rollback::new(PgCoreEvents::new(db.pool.clone()), master.clone()),
    );
    let sheet: Arc<dyn Sheet> = Arc::new(service);

    let c = ctx();
    assert_eq!(sheet.rollback(&c).await, Ok(()));

    let rows = master.rows();
    for e in expected() {
        assert_eq!(rows.get(&e.seq), Some(&e.cells), "seq {} lost", e.seq);
    }
    assert_eq!(calls.pushes(), vec![vec![1, 3]]);
    assert_eq!(master.hand_overs(), 1);
    assert_eq!(calls.hand_over_calls(), 1);
    assert_eq!(calls.all().last(), Some(&Call::HandOver(c)));
    db.drop_schema().await;
}
