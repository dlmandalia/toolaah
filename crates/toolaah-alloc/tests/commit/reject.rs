//! AT-NFR-24-a: a second claim on a live bar is rejected; a REVERSED-only bar is free again.

use toolaah_ports::ErrorCode;
use toolaah_types::BarId;

use crate::support::{
    FakeDb, RUN_DATE, RowState, SILVER, SILVER_PACKAGE, ctx, plan, run, snapshot, trade,
};

#[tokio::test]
async fn commit_at_nfr_24_a() {
    let snap = snapshot(
        &[trade(11, 501)],
        &[(101, 300_351, SILVER, SILVER_PACKAGE)],
        &[],
    );

    // Bar 101 already has a COMMITTED row; the stale snapshot still offers it.
    let db = FakeDb::new(&snap);
    db.seed(101, 99, RowState::Committed);
    let before = db.committed();
    let conn = db.conn(snap.clone());
    let e = conn
        .committer(Ok(plan(&[(101, 11, false)])))
        .commit(&ctx(), run(1))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BarAllocated);
    assert_eq!(db.committed(), before, "no new row, entry or event");
    assert_eq!(db.held(), 0);

    // Bar 101's only row is REVERSED: the commit wins and adds a COMMITTED row.
    let db = FakeDb::new(&snap);
    db.seed(101, 99, RowState::Reversed);
    let conn = db.conn(snap);
    let out = conn
        .committer(Ok(plan(&[(101, 11, false)])))
        .commit(&ctx(), run(1))
        .await
        .unwrap();
    assert_eq!(out, plan(&[(101, 11, false)]));
    let committed = db.committed();
    assert_eq!(committed.live(101), 1);
    let row = committed.allocations.last().unwrap();
    assert_eq!(
        (row.bar_id, row.state, row.delivery_date),
        (BarId::new(101), RowState::Committed, RUN_DATE)
    );
    assert_eq!(committed.events.len(), 1);
    assert_eq!(committed.excess.len(), 1);
}

#[tokio::test]
async fn commit_pins_only_saves_empty_and_appends_event() {
    let snap = snapshot(&[trade(11, 501)], &[], &[(105, 11, SILVER, SILVER_PACKAGE)]);
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    let out = conn
        .committer(Ok(plan(&[(105, 11, true)])))
        .commit(&ctx(), run(1))
        .await
        .unwrap();
    assert_eq!(out, plan(&[(105, 11, true)]));
    let calls = conn.calls();
    assert_eq!(
        (calls.save, calls.post, calls.append, calls.commit),
        (1, 0, 1, 1)
    );
    let committed = db.committed();
    assert!(committed.allocations.is_empty(), "pins are not re-inserted");
    let event = committed.events.first().unwrap();
    assert_eq!(
        event.after.as_deref(),
        Some(
            r#"{"date":"2026-11-28","party":7,"peti":1,"lines":[{"bar_id":105,"trade_id":11,"alloc_id":null,"pinned":true}]}"#
        )
    );
}
