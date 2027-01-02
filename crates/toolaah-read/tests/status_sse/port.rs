//! `status` port shape: keyset paging over > 200 rows, items shaped like the `getStatus` fixture.

use toolaah_ports::PageReq;
use toolaah_read::status_sse::StatusReader;

use super::{EMPTY_SUMMARY_ITEMS, MemStore, block_on, field, parse_flat_object, row};

/// `contracts/fixtures/endpoints/getStatus/response.json`.
const FIXTURE: &str =
    include_str!("../../../../contracts/fixtures/endpoints/getStatus/response.json");

#[test]
fn status_sse_implements_port_against_mock() {
    let rows = (1..=450)
        .map(|i| row(i * 3, &format!("T-{i}"), 100, 0))
        .collect();
    let store = MemStore::new(rows);
    let reader = StatusReader::new(store.clone());

    let mut seen = Vec::new();
    let mut summary = Vec::new();
    let mut req = PageReq::new(200);
    let mut pages = 0;
    loop {
        let page = block_on(reader.status(req.clone())).unwrap();
        pages += 1;
        assert!(page.items.len() <= 200);
        for item in &page.items {
            // CR-224 summary items lead the walk and carry `kind`, not `trade_id`.
            if item.starts_with(r#"{"kind":"#) {
                assert!(seen.is_empty(), "summary before every row: {item}");
                summary.push(item.clone());
                continue;
            }
            let obj = parse_flat_object(item).expect("item is a JSON object");
            let id: i64 = field(&obj, "trade_id").expect("trade_id").parse().unwrap();
            seen.push(id);
        }
        match page.next_cursor {
            Some(c) => req.cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(pages, 3);
    assert_eq!(summary, EMPTY_SUMMARY_ITEMS);
    let want: Vec<i64> = (1..=450).map(|i| i * 3).collect();
    assert_eq!(seen, want, "each id once, ascending");
    assert_eq!(store.writes(), 0);
}

#[test]
fn status_sse_implements_port_against_mock_exact_last_page() {
    // 397 rows and the 3 CR-224 summary items: exactly two full pages.
    let rows = (1..=397).map(|i| row(i, "T", 1, 0)).collect();
    let reader = StatusReader::new(MemStore::new(rows));
    let first = block_on(reader.status(PageReq::new(200))).unwrap();
    assert_eq!(first.items.len(), 200);
    let mut req = PageReq::new(200);
    req.cursor = first.next_cursor;
    assert!(req.cursor.is_some());
    let second = block_on(reader.status(req)).unwrap();
    assert_eq!(second.items.len(), 200);
    assert_eq!(second.next_cursor, None, "no empty trailing page");
}

#[test]
fn status_sse_implements_port_against_mock_fixture_shape() {
    // The fixture is `{"items":[{...}],"next_cursor":null}`; each item is an object with `trade_id`.
    let compact: String = FIXTURE.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(compact.ends_with(r#""next_cursor":null}"#));
    let start = compact.find("[{").expect("fixture items") + 1;
    let end = compact.find("}]").expect("fixture items") + 1;
    let fixture_item = parse_flat_object(&compact[start..end]).expect("fixture item object");
    assert!(field(&fixture_item, "trade_id").is_some());

    // The row follows the three CR-224 summary items.
    let page = block_on(
        StatusReader::new(MemStore::new(vec![row(101, "R", 5, 0)])).status(PageReq::new(4)),
    )
    .unwrap();
    assert_eq!(page.items.len(), 4);
    let obj = parse_flat_object(&page.items[3]).expect("item is a JSON object");
    for (key, _) in &fixture_item {
        assert!(field(&obj, key).is_some(), "fixture key {key} missing");
    }
    assert_eq!(field(&obj, "trade_id"), Some("101"));
}
