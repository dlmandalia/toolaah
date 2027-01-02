//! Typed errors with zero store calls; store errors pass through; the store seam has no write path.

use std::sync::Arc;

use toolaah_ports::{Error, ErrorCode, PageReq, Read};
use toolaah_read::views::{MemStore, ReadViews};

use crate::{CountingStore, block_on, fixture, provider_unused};

fn with_cursor(limit: u16, cursor: &str) -> PageReq {
    let mut req = PageReq::new(limit);
    req.cursor = Some(cursor.into());
    req
}

#[test]
fn views_errors_typed_zero_writes() {
    let store = Arc::new(CountingStore::new(MemStore::new(fixture())));
    let views = ReadViews::new(Arc::clone(&store), provider_unused());
    let read: &dyn Read = &views;

    // A real cursor of each view, taken from a first page of one row.
    let dash_cursor = block_on(read.dashboard(PageReq::new(1)))
        .expect("dashboard")
        .next_cursor
        .expect("dashboard cursor");
    let pend_cursor = block_on(read.pending(PageReq::new(1)))
        .expect("pending")
        .next_cursor
        .expect("pending cursor");
    assert_ne!(dash_cursor, pend_cursor);
    let before = store.calls();
    // dashboard_rows once; the pending first page reads attention (CR-224), then pending_rows.
    assert_eq!(before, 3);

    let bad: Vec<(&str, PageReq)> = vec![
        ("limit 0", PageReq::new(0)),
        ("limit 201", PageReq::new(201)),
        ("limit max", PageReq::new(u16::MAX)),
        ("garbage", with_cursor(10, "garbage")),
        ("empty", with_cursor(10, "")),
        // CR-224 non-canonical attention cursors and the status summary cursor.
        ("a:", with_cursor(10, "a:")),
        ("a:x", with_cursor(10, "a:x")),
        ("a:d:", with_cursor(10, "a:d:")),
        ("a:d:007", with_cursor(10, "a:d:007")),
        ("a:d:-0", with_cursor(10, "a:d:-0")),
        ("a:r:1", with_cursor(10, "a:r:1")),
        ("p:o:1", with_cursor(10, "p:o:1")),
        ("o:1", with_cursor(10, "o:1")),
    ];
    for (what, req) in &bad {
        let err = block_on(read.dashboard(req.clone())).expect_err(what);
        assert_eq!(err.code, ErrorCode::Validation, "dashboard {what}");
        let err = block_on(read.pending(req.clone())).expect_err(what);
        assert_eq!(err.code, ErrorCode::Validation, "pending {what}");
    }
    // A cursor from the other view is refused.
    let err = block_on(read.dashboard(with_cursor(10, &pend_cursor))).expect_err("wrong view");
    assert_eq!(err.code, ErrorCode::Validation);
    let err = block_on(read.pending(with_cursor(10, &dash_cursor))).expect_err("wrong view");
    assert_eq!(err.code, ErrorCode::Validation);
    // No validation failure reached the store.
    assert_eq!(store.calls(), before);

    // A store error comes back with its code unchanged.
    let mut failing = CountingStore::new(MemStore::new(fixture()));
    failing.fail = Some(Error::new(ErrorCode::Busy, "permit full"));
    let failing = Arc::new(failing);
    let views = ReadViews::new(Arc::clone(&failing), provider_unused());
    let err = block_on(views.dashboard(PageReq::new(10))).expect_err("busy");
    assert_eq!(err, Error::new(ErrorCode::Busy, "permit full"));
    let err = block_on(views.pending(with_cursor(10, &pend_cursor))).expect_err("busy");
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(failing.calls(), 2);

    // Zero writes: ReadStore (src/views/store.rs) has only dashboard_rows, pending_rows and
    // attention, all reads, and ReadViews holds nothing else that can write. CountingStore implements the whole
    // trait above, so a write method added later would fail to compile here.
}
