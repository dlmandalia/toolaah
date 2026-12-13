//! CR-133 `StatusProvider`: the `Read` provider `ReadViews` forwards `status` and `events` to.
//! `status` is the store's rows through `StatusReader`; `events`, `dashboard` and `pending` are
//! `INTERNAL` without a store read.

use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};
use toolaah_read::status_sse::StatusProvider;
use toolaah_read::views::{self, ReadViews};

use super::{MemStore, block_on, field, parse_flat_object, row};

fn code(r: Result<Page, Error>) -> ErrorCode {
    r.expect_err("an error").code
}

fn views_over(store: MemStore) -> ReadViews<views::MemStore, StatusProvider<MemStore>> {
    ReadViews::new(views::MemStore::new(vec![]), StatusProvider::new(store))
}

#[test]
fn status_provider_serves_store_rows_through_read_views() {
    let store = MemStore::new(vec![row(7, "T-7", 100, 40), row(9, "T-9", 50, 0)]);
    let read = views_over(store.clone());
    let page = block_on(read.status(PageReq::new(1))).unwrap();
    assert_eq!(page.items.len(), 1);
    let obj = parse_flat_object(&page.items[0]).expect("item is a JSON object");
    assert_eq!(field(&obj, "trade_id"), Some("7"));
    assert_eq!(field(&obj, "ref"), Some("T-7"));
    assert_eq!(field(&obj, "delivered_qty"), Some("40"));
    assert_eq!(field(&obj, "status"), Some("PART_DELIVERED"));
    assert_eq!(page.next_cursor.as_deref(), Some("p7"));

    let mut req = PageReq::new(200);
    req.cursor = page.next_cursor;
    let page = block_on(read.status(req)).unwrap();
    assert_eq!(page.items.len(), 1);
    let obj = parse_flat_object(&page.items[0]).expect("item is a JSON object");
    assert_eq!(field(&obj, "trade_id"), Some("9"));
    assert_eq!(field(&obj, "pending"), Some("50"));
    assert_eq!(page.next_cursor, None);
    assert_eq!(store.reads(), 2);
    assert_eq!(store.writes(), 0);
}

#[test]
fn status_provider_events_is_internal() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let provider = StatusProvider::new(store.clone());
    let err = block_on(provider.events(None, None, PageReq::new(10))).expect_err("an error");
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(err.detail, "events not served");
    assert_eq!(
        code(block_on(views_over(store.clone()).events(
            Some("trade".to_owned()),
            Some(1),
            PageReq::new(10)
        ))),
        ErrorCode::Internal
    );
    assert_eq!(store.reads(), 0, "events never reads the status store");
}

#[test]
fn status_provider_dashboard_and_pending_are_internal() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let provider = StatusProvider::new(store.clone());
    assert_eq!(
        code(block_on(provider.dashboard(PageReq::new(10)))),
        ErrorCode::Internal
    );
    assert_eq!(
        code(block_on(provider.pending(PageReq::new(10)))),
        ErrorCode::Internal
    );
    assert_eq!(store.reads(), 0);
}

#[test]
fn status_provider_limit_0_and_201_are_validation() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let read = views_over(store.clone());
    for limit in [0, 201] {
        assert_eq!(
            code(block_on(read.status(PageReq::new(limit)))),
            ErrorCode::Validation,
            "limit {limit}"
        );
    }
    assert_eq!(store.reads(), 0, "rejected before any read");
}
