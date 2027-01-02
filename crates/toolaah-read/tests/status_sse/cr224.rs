//! CR-224 status summary: gold and silver `position` and the `desk` lead every walk, with decimal
//! nominals and `remaining = sales + purchases`; `o:n` cursors; the summary is read only when a page
//! starts in it.

use toolaah_ports::{ErrorCode, PageReq};
use toolaah_read::status_sse::{CommodityPosition, DeskCounts, StatusReader, StatusSummary};

use super::{MemStore, block_on, row};

fn summary() -> StatusSummary {
    StatusSummary {
        gold: CommodityPosition {
            commodity_code: "gold".into(),
            unit_code: "g".into(),
            sales_pending: 14_000,
            purchases_pending: 10_000,
        },
        silver: CommodityPosition {
            commodity_code: "silver".into(),
            unit_code: "kg".into(),
            sales_pending: 1_200_000,
            purchases_pending: -1,
        },
        desk: DeskCounts {
            sales_count: 2,
            purchases_count: 1,
            awaiting_receipt_count: 3,
        },
    }
}

fn walk(reader: &StatusReader<MemStore>, limit: u16) -> (Vec<String>, Vec<Option<String>>) {
    let mut items = Vec::new();
    let mut cursors = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = block_on(reader.status(req.clone())).unwrap();
        assert!(page.items.len() <= usize::from(limit));
        items.extend(page.items);
        cursors.push(page.next_cursor.clone());
        match page.next_cursor {
            Some(c) => req.cursor = Some(c),
            None => return (items, cursors),
        }
    }
}

#[test]
fn status_sse_cr224_summary_items_lead() {
    let store =
        MemStore::new(vec![row(4, "T-4", 10, 0), row(9, "T-9", 20, 5)]).with_summary(summary());
    let reader = StatusReader::new(store.clone());
    let (all, _) = walk(&reader, 200);
    assert_eq!(
        all[..3],
        [
            r#"{"kind":"position","commodity_code":"gold","unit_code":"g","remaining_nominal":"2.4000","sales_nominal":"1.4000","purchases_nominal":"1.0000"}"#,
            r#"{"kind":"position","commodity_code":"silver","unit_code":"kg","remaining_nominal":"119.9999","sales_nominal":"120.0000","purchases_nominal":"-0.0001"}"#,
            r#"{"kind":"desk","awaiting_receipt_count":3,"sales_count":2,"purchases_count":1}"#,
        ]
    );
    assert!(all[3].starts_with(r#"{"trade_id":4,"#), "{}", all[3]);
    assert!(all[4].starts_with(r#"{"trade_id":9,"#), "{}", all[4]);
    assert_eq!(all.len(), 5);
    assert!(all.iter().all(|i| !i.contains("manual_receipts_paise")));

    for limit in [1, 2, 3, 4, 5] {
        assert_eq!(walk(&reader, limit).0, all, "limit {limit}");
    }
    let (_, cursors) = walk(&reader, 1);
    assert_eq!(
        cursors,
        vec![
            Some("o:1".to_owned()),
            Some("o:2".to_owned()),
            Some("o:3".to_owned()),
            Some("p4".to_owned()),
            None
        ]
    );
}

#[test]
fn status_sse_cr224_summary_read_only_where_a_page_starts_in_it() {
    let store = MemStore::new(vec![row(4, "T-4", 10, 0), row(9, "T-9", 20, 5)]);
    let reader = StatusReader::new(store.clone());
    // limit 2: pages start at the top, at o:2 and at p4; only the first two read the summary.
    let (items, cursors) = walk(&reader, 2);
    assert_eq!(items.len(), 5);
    assert_eq!(
        cursors,
        vec![Some("o:2".to_owned()), Some("p4".to_owned()), None]
    );
    assert_eq!(store.summaries(), 2);

    // Exactly the summary: no cursor, and no positions page is left.
    let empty = MemStore::new(Vec::new());
    let page = block_on(StatusReader::new(empty.clone()).status(PageReq::new(3))).unwrap();
    assert_eq!(page.items.len(), 3);
    assert_eq!(page.next_cursor, None);
    let mut req = PageReq::new(200);
    req.cursor = Some("o:3".into());
    let page = block_on(StatusReader::new(empty.clone()).status(req)).unwrap();
    assert!(page.items.is_empty());
    assert_eq!(page.next_cursor, None);
}

#[test]
fn status_sse_cr224_remaining_overflow_is_internal() {
    let mut s = summary();
    s.silver.sales_pending = i64::MAX;
    s.silver.purchases_pending = 1;
    let reader = StatusReader::new(MemStore::new(Vec::new()).with_summary(s));
    let err = block_on(reader.status(PageReq::new(200))).expect_err("overflow");
    assert_eq!(err.code, ErrorCode::Internal);

    let mut s = summary();
    s.gold.sales_pending = i64::MAX;
    s.gold.purchases_pending = 0;
    let page = block_on(
        StatusReader::new(MemStore::new(Vec::new()).with_summary(s)).status(PageReq::new(1)),
    )
    .unwrap();
    assert_eq!(
        page.items,
        vec![
            r#"{"kind":"position","commodity_code":"gold","unit_code":"g","remaining_nominal":"922337203685477.5807","sales_nominal":"922337203685477.5807","purchases_nominal":"0.0000"}"#
        ]
    );
}
