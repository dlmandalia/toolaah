//! AT-FR-62-a: "Is it posted?" reads the posted trade's position from `v_trade_position`.

use toolaah_ports::PageReq;
use toolaah_read::status_sse::StatusReader;

use super::{EMPTY_SUMMARY_ITEMS, MemStore, block_on, field, parse_flat_object, row};

#[test]
fn status_sse_at_fr_62_a() {
    let mut void = row(8, "S-VOID-8", 500_000, 0);
    void.void = true;
    let store = MemStore::new(vec![row(7, "B-0007 \"gold\"", 1_000_000, 250_000), void]);
    let reader = StatusReader::new(store.clone());

    let page = block_on(reader.status(PageReq::new(50))).unwrap();
    assert_eq!(page.next_cursor, None);
    // CR-224: the gold, silver and desk summary items come first.
    assert_eq!(page.items[..3], EMPTY_SUMMARY_ITEMS);
    assert_eq!(
        page.items.len(),
        4,
        "void trade must be absent: {:?}",
        page.items
    );
    let obj = parse_flat_object(&page.items[3]).expect("item is a JSON object");
    assert_eq!(field(&obj, "trade_id"), Some("7"));
    assert_eq!(field(&obj, "ref"), Some("B-0007 \"gold\""));
    assert_eq!(field(&obj, "version"), Some("3"));
    assert_eq!(field(&obj, "qty"), Some("1000000"));
    assert_eq!(field(&obj, "delivered_qty"), Some("250000"));
    assert_eq!(field(&obj, "pending"), Some("750000"));
    assert_eq!(field(&obj, "status"), Some("PART_DELIVERED"));
    assert!(page.items.iter().all(|i| !i.contains("S-VOID-8")));
    assert_eq!(
        page.items[3],
        r#"{"trade_id":7,"ref":"B-0007 \"gold\"","version":3,"qty":1000000,"delivered_qty":250000,"pending":750000,"status":"PART_DELIVERED"}"#
    );

    let empty = MemStore::new(Vec::new());
    let page = block_on(StatusReader::new(empty.clone()).status(PageReq::new(200))).unwrap();
    // No trades: only the CR-224 summary items.
    assert_eq!(page.items, EMPTY_SUMMARY_ITEMS);
    assert_eq!(page.next_cursor, None);

    assert_eq!(store.writes(), 0);
    assert_eq!(empty.writes(), 0);
}

#[test]
fn status_sse_at_fr_62_a_ref_escaped() {
    let store = MemStore::new(vec![row(1, "a\\b\n\t\u{1}/é", 10, 10)]);
    // The row follows the three CR-224 summary items.
    let page = block_on(StatusReader::new(store).status(PageReq::new(4))).unwrap();
    assert_eq!(page.items.len(), 4);
    let obj = parse_flat_object(&page.items[3]).expect("item is a JSON object");
    assert_eq!(field(&obj, "ref"), Some("a\\b\n\t\u{1}/é"));
    assert_eq!(field(&obj, "status"), Some("DELIVERED"));
    assert_eq!(field(&obj, "pending"), Some("0"));
}
