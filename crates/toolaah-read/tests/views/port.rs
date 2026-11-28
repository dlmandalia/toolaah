//! `ReadViews` as `Arc<dyn Read>`: pending filter, keyset paging, empty store, forwarding to the provider.

use std::sync::Arc;

use toolaah_ports::{MockRead, PageReq, Read};
use toolaah_read::views::{MemStore, ReadViews, Side, TradeRecord};

use crate::{block_on, day, make_page, provider_unused, trade};

fn trade_ids(items: &[String]) -> Vec<i64> {
    items
        .iter()
        .map(|item| {
            let rest = item
                .strip_prefix(r#"{"trade_id":"#)
                .expect("trade_id first");
            rest[..rest.find(',').expect("comma")].parse().expect("id")
        })
        .collect()
}

fn walk_pending(read: &Arc<dyn Read>, limit: u16) -> (Vec<usize>, Vec<i64>) {
    let mut sizes = Vec::new();
    let mut ids = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = block_on(read.pending(req.clone())).expect("page");
        sizes.push(page.items.len());
        ids.extend(trade_ids(&page.items));
        match page.next_cursor {
            Some(cursor) => req.cursor = Some(cursor),
            None => return (sizes, ids),
        }
    }
}

fn many(n: i64) -> Vec<TradeRecord> {
    // Ids 1..=n, given out of order; every third trade is fully delivered and every fifth is void.
    let mut out: Vec<TradeRecord> = (1..=n)
        .rev()
        .map(|id| {
            let mut t = trade(id, Side::Buy, id % 7, 10_000, day(2026, 10, 1));
            if id % 3 == 0 {
                t.delivered_qty = 10_000;
            }
            if id % 5 == 0 {
                t.void = true;
            }
            t
        })
        .collect();
    out.rotate_left(17);
    out
}

#[test]
fn views_implements_port_against_mock() {
    // Pending filter: only non-void trades with pending > 0, by trade_id.
    let mut delivered = trade(2, Side::Sell, 1, 5_000, day(2026, 10, 2));
    delivered.delivered_qty = 5_000;
    let mut over = trade(5, Side::Sell, 1, 5_000, day(2026, 10, 2));
    over.delivered_qty = 6_000;
    let mut void = trade(4, Side::Buy, 1, 5_000, day(2026, 10, 2));
    void.void = true;
    let mut part = trade(3, Side::Buy, 2, 5_000, day(2026, 10, 2));
    part.delivered_qty = 1_000;
    let open = trade(1, Side::Buy, 2, 5_000, day(2026, 10, 1));
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(
        MemStore::new(vec![delivered, over, void, part, open]),
        provider_unused(),
    ));
    let (sizes, ids) = walk_pending(&read, 200);
    assert_eq!((sizes, ids), (vec![2], vec![1, 3]));

    // 450 pending rows at limit 200 come back as 200, 200, 50, each once and in order.
    let records: Vec<TradeRecord> = (1..=450)
        .rev()
        .map(|id| trade(id, Side::Sell, id % 3, 1, day(2026, 10, 1)))
        .collect();
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(records), provider_unused()));
    let first = block_on(read.pending(PageReq::new(200))).expect("first");
    assert_eq!(first.items.len(), 200);
    assert!(first.next_cursor.is_some());
    let (sizes, ids) = walk_pending(&read, 200);
    assert_eq!(sizes, vec![200, 200, 50]);
    assert_eq!(ids, (1..=450).collect::<Vec<i64>>());

    // A mixed store walked in small pages returns exactly the pending set, no overlap, no gap.
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(many(100)), provider_unused()));
    let expected: Vec<i64> = (1..=100).filter(|id| id % 3 != 0 && id % 5 != 0).collect();
    let (sizes, ids) = walk_pending(&read, 7);
    assert_eq!(ids, expected);
    assert_eq!(*sizes.last().expect("last"), expected.len() % 7);

    // Exactly `limit` rows: one page, last page has no cursor.
    let records: Vec<TradeRecord> = (1..=200)
        .map(|id| trade(id, Side::Buy, 1, 1, day(2026, 10, 1)))
        .collect();
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(records), provider_unused()));
    let page = block_on(read.pending(PageReq::new(200))).expect("page");
    assert_eq!(page.items.len(), 200);
    assert_eq!(page.next_cursor, None);

    // Dashboard paging walks every (period, counterparty) group once, in order.
    let records: Vec<TradeRecord> = (1..=30)
        .map(|id| trade(id, Side::Buy, id % 5, 1, day(2026, 1 + (id % 3) as u8, 1)))
        .collect();
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(records), provider_unused()));
    let mut req = PageReq::new(4);
    let mut keys = Vec::new();
    loop {
        let page = block_on(read.dashboard(req.clone())).expect("dashboard");
        assert!(page.items.len() <= 4);
        for item in &page.items {
            let cp: i64 = item[r#"{"counterparty_id":"#.len()..item.find(',').expect(",")]
                .parse()
                .expect("cp");
            let at = item.find(r#""period":""#).expect("period") + r#""period":""#.len();
            keys.push((item[at..at + 7].to_string(), cp));
        }
        match page.next_cursor {
            Some(cursor) => req.cursor = Some(cursor),
            None => break,
        }
    }
    let mut expected: Vec<(String, i64)> = Vec::new();
    for month in ["2026-01", "2026-02", "2026-03"] {
        for cp in 0..5 {
            expected.push((month.to_string(), cp));
        }
    }
    assert_eq!(keys, expected);

    // Empty store: no items, no cursor.
    let read: Arc<dyn Read> =
        Arc::new(ReadViews::new(MemStore::new(Vec::new()), provider_unused()));
    assert_eq!(
        block_on(read.pending(PageReq::new(200))).expect("empty"),
        page_of(&[])
    );
    assert_eq!(
        block_on(read.dashboard(PageReq::new(1))).expect("empty"),
        page_of(&[])
    );

    // status and events reach the provider unchanged.
    let mut provider = MockRead::new();
    provider.expect_dashboard().never();
    provider.expect_pending().never();
    provider
        .expect_status()
        .withf(|req| req.limit == 9 && req.cursor.as_deref() == Some("s1"))
        .times(1)
        .returning(|_| Ok(make_page(&[r#"{"s":1}"#], Some("s2"))));
    provider
        .expect_events()
        .withf(|t, id, req| t.as_deref() == Some("trade") && *id == Some(42) && req.limit == 3)
        .times(1)
        .returning(|_, _, _| Ok(make_page(&[r#"{"e":1}"#], None)));
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(Vec::new()), provider));
    let mut req = PageReq::new(9);
    req.cursor = Some("s1".into());
    assert_eq!(
        block_on(read.status(req)).expect("status"),
        make_page(&[r#"{"s":1}"#], Some("s2"))
    );
    assert_eq!(
        block_on(read.events(Some("trade".into()), Some(42), PageReq::new(3))).expect("events"),
        make_page(&[r#"{"e":1}"#], None)
    );
}

fn page_of(items: &[&str]) -> toolaah_ports::Page {
    make_page(items, None)
}
