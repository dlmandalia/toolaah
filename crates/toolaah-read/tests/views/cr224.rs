//! CR-224 `pending` attention items over `MemStore`: `rate_pending`, then `delivery_ready` by trade
//! id, then the `v_pending` rows; every walk at a small limit equals the limit-200 walk.

use std::sync::Arc;

use toolaah_ports::{PageReq, Read};
use toolaah_read::views::{MemStore, ReadViews, Side, TradeRecord};

use crate::{block_on, day, provider_unused, trade};

fn walk(read: &Arc<dyn Read>, limit: u16) -> Vec<String> {
    let mut items = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = block_on(read.pending(req.clone())).expect("page");
        assert!(page.items.len() <= usize::from(limit));
        assert!(page.next_cursor.is_none() || page.items.len() == usize::from(limit));
        items.extend(page.items);
        match page.next_cursor {
            Some(cursor) => req.cursor = Some(cursor),
            None => return items,
        }
    }
}

/// Sells 3 (ready, 3.0000 kg left to allocate), 5 (void), 6 (fully delivered), 8 (ready, gold) and
/// 9 (fully allocated); buy 4 (unallocated, but a buy). Trades 3 and 4 await a rate; 5 is void.
fn records() -> Vec<TradeRecord> {
    let mut t3 = trade(3, Side::Sell, 1, 50_000, day(2026, 12, 1));
    t3.allocated_qty = 20_000;
    t3.open_unpriced = true;
    t3.party_name = "Acme \"Bullion\"".into();
    let mut t4 = trade(4, Side::Buy, 2, 10_000, day(2026, 12, 1));
    t4.allocated_qty = 0;
    t4.open_unpriced = true;
    let mut t5 = trade(5, Side::Sell, 1, 10_000, day(2026, 12, 1));
    t5.allocated_qty = 0;
    t5.open_unpriced = true;
    t5.void = true;
    let mut t6 = trade(6, Side::Sell, 1, 10_000, day(2026, 12, 1));
    t6.allocated_qty = 0;
    t6.delivered_qty = 10_000;
    let mut t8 = trade(8, Side::Sell, 2, 12_500, day(2026, 12, 2));
    t8.allocated_qty = 0;
    t8.commodity_id = 2;
    t8.commodity_code = "gold".into();
    t8.unit_code = "g".into();
    let t9 = trade(9, Side::Sell, 2, 7_000, day(2026, 12, 2));
    vec![t9, t8, t6, t5, t4, t3]
}

fn row_ids(items: &[String]) -> Vec<i64> {
    items
        .iter()
        .filter_map(|i| i.strip_prefix(r#"{"trade_id":"#))
        .map(|rest| rest[..rest.find(',').expect(",")].parse().expect("id"))
        .collect()
}

#[test]
fn views_cr224_attention_items_then_rows() {
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(records()), provider_unused()));
    let all = walk(&read, 200);
    assert_eq!(
        all[..3],
        [
            r#"{"kind":"rate_pending","booking_count":2}"#.to_owned(),
            r#"{"kind":"delivery_ready","delivery_ref":"T-3","party_name":"Acme \"Bullion\"","detail":"3.0000 kg silver"}"#.to_owned(),
            r#"{"kind":"delivery_ready","delivery_ref":"T-8","party_name":"P-2","detail":"1.2500 g gold"}"#.to_owned(),
        ]
    );
    // MemStore holds no old-sheet excess notes: no stock_import item. Then the v_pending rows.
    assert!(all.iter().all(|i| !i.contains("stock_import")));
    assert_eq!(row_ids(&all[3..]), vec![3, 4, 8, 9]);
    assert_eq!(all.len(), 7);
    for limit in [1, 2, 3, 4, 7] {
        assert_eq!(walk(&read, limit), all, "limit {limit}");
    }

    let first = block_on(read.pending(PageReq::new(1))).expect("first");
    assert_eq!(first.next_cursor.as_deref(), Some("a:r"));
    let mut req = PageReq::new(1);
    req.cursor = first.next_cursor;
    let second = block_on(read.pending(req)).expect("second");
    assert_eq!(second.next_cursor.as_deref(), Some("a:d:3"));
    let mut req = PageReq::new(2);
    req.cursor = Some("a:d:3".into());
    let third = block_on(read.pending(req)).expect("third");
    assert_eq!(third.items[1], pending_row_text(&all, 3));
    assert_eq!(third.next_cursor.as_deref(), Some("p:3"));
}

fn pending_row_text(all: &[String], id: i64) -> String {
    all.iter()
        .find(|i| i.starts_with(&format!(r#"{{"trade_id":{id},"#)))
        .expect("row")
        .clone()
}

#[test]
fn views_cr224_no_attention_item_when_nothing_pending() {
    // Only fully allocated, priced trades: no rate_pending and no delivery_ready item.
    let records = vec![
        trade(1, Side::Sell, 1, 10_000, day(2026, 12, 1)),
        trade(2, Side::Buy, 1, 10_000, day(2026, 12, 1)),
    ];
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(records), provider_unused()));
    let page = block_on(read.pending(PageReq::new(200))).expect("page");
    assert_eq!(row_ids(&page.items), vec![1, 2]);
    assert_eq!(page.items.len(), 2);
    assert!(page.items.iter().all(|i| !i.contains(r#""kind""#)));
}

#[test]
fn views_cr224_attention_only_last_page_has_no_cursor() {
    let mut t1 = trade(1, Side::Sell, 1, 10_000, day(2026, 12, 1));
    t1.open_unpriced = true;
    t1.delivered_qty = 10_000;
    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(vec![t1]), provider_unused()));
    let page = block_on(read.pending(PageReq::new(1))).expect("page");
    assert_eq!(
        page.items,
        vec![r#"{"kind":"rate_pending","booking_count":1}"#.to_owned()]
    );
    assert_eq!(page.next_cursor, None, "nothing follows the rate item");
}
