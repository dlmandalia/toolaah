//! CR-133 `StatusProvider`: the `Read` provider `ReadViews` forwards `status` and `events` to.
//! `status` is the store's rows through `StatusReader`, `events` the event store's rows (CR-153);
//! `dashboard` and `pending` are `INTERNAL` without a store read.

use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};
use toolaah_read::status_sse::StatusProvider;
use toolaah_read::views::{self, ReadViews};

use super::{
    EMPTY_SUMMARY_ITEMS, MemEvents, MemStore, block_on, event, field, parse_flat_object, row,
};

fn code(r: Result<Page, Error>) -> ErrorCode {
    r.expect_err("an error").code
}

fn views_over(store: MemStore) -> ReadViews<views::MemStore, StatusProvider<MemStore, MemEvents>> {
    ReadViews::new(
        views::MemStore::new(vec![]),
        StatusProvider::new(store, MemEvents::default()),
    )
}

#[test]
fn status_provider_serves_store_rows_through_read_views() {
    let store = MemStore::new(vec![row(7, "T-7", 100, 40), row(9, "T-9", 50, 0)]);
    let read = views_over(store.clone());
    // The CR-224 summary items, then the first row.
    let page = block_on(read.status(PageReq::new(4))).unwrap();
    assert_eq!(page.items.len(), 4);
    assert_eq!(page.items[..3], EMPTY_SUMMARY_ITEMS);
    let obj = parse_flat_object(&page.items[3]).expect("item is a JSON object");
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
    // First page: the summary and one positions read; the `p7` page reads positions only.
    assert_eq!(store.reads(), 3);
    assert_eq!(store.summaries(), 1);
    assert_eq!(store.writes(), 0);
}

#[test]
fn status_provider_events_reads_the_event_store_through_read_views() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let events = MemEvents::new(vec![event(4, "trade", "1", "trade.created")]);
    let read = ReadViews::new(
        views::MemStore::new(vec![]),
        StatusProvider::new(store.clone(), events.clone()),
    );
    let page = block_on(read.events(Some("trade".to_owned()), Some(1), PageReq::new(10))).unwrap();
    assert_eq!(page.items.len(), 1, "{:?}", page.items);
    assert!(
        page.items[0].starts_with(r#"{"seq":4,"#),
        "{}",
        page.items[0]
    );
    assert_eq!(events.calls().len(), 1);
    assert_eq!(store.reads(), 0, "events never reads the status store");
}

#[test]
fn status_provider_dashboard_and_pending_are_internal() {
    let store = MemStore::new(vec![row(1, "R", 1, 0)]);
    let provider = StatusProvider::new(store.clone(), MemEvents::default());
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
