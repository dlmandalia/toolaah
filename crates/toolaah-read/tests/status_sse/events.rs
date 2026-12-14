//! CR-153 `events` of the `Read` port over an in-memory `EventStore`: exact JSON items in `seq`
//! order, keyset paging through `next_cursor`, `limit` and cursor checks before any store call,
//! and the filters as the store sees them.

use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};
use toolaah_read::status_sse::{EventRow, StatusProvider};

use super::{MemEvents, MemStore, block_on, event};

fn provider(events: MemEvents) -> StatusProvider<MemStore, MemEvents> {
    StatusProvider::new(MemStore::new(vec![]), events)
}

/// The `field` of a `VALIDATION` error, asserting there is exactly one.
fn validation_field(r: Result<Page, Error>) -> String {
    let err = r.expect_err("an error");
    assert_eq!(err.code, ErrorCode::Validation, "{err:?}");
    assert_eq!(err.fields.len(), 1, "{err:?}");
    err.fields[0].path.to_string()
}

#[test]
fn status_sse_events_items_are_exact_json_in_seq_order() {
    let created = EventRow {
        actor: "ops \"a\\b\"\n".to_owned(),
        after: Some(r#"{"qty": 100, "ref": "T-1"}"#.to_owned()),
        ..event(3, "trade", "42", "trade.created")
    };
    let edited = EventRow {
        before: Some(r#"{"qty": 100}"#.to_owned()),
        after: Some(r#"{"qty": 120}"#.to_owned()),
        version: 2,
        ..event(7, "trade", "42", "trade.edited")
    };
    let store = MemEvents::new(vec![
        edited,
        event(5, "outbox", "9", "outbox.sent"),
        created,
    ]);
    let page = block_on(provider(store).events(None, None, PageReq::new(200))).unwrap();
    assert_eq!(
        page.items,
        vec![
            r#"{"seq":3,"at":"2026-12-14T10:00:03.000000Z","actor":"ops \"a\\b\"\n","source":"ui","action":"trade.created","object_type":"trade","object_id":"42","before":null,"after":{"qty": 100, "ref": "T-1"},"version":1}"#,
            r#"{"seq":5,"at":"2026-12-14T10:00:05.000000Z","actor":"u1","source":"ui","action":"outbox.sent","object_type":"outbox","object_id":"9","before":null,"after":null,"version":1}"#,
            r#"{"seq":7,"at":"2026-12-14T10:00:07.000000Z","actor":"u1","source":"ui","action":"trade.edited","object_type":"trade","object_id":"42","before":{"qty": 100},"after":{"qty": 120},"version":2}"#,
        ]
    );
    assert_eq!(page.next_cursor, None);
}

#[test]
fn status_sse_events_pages_2_2_1_without_gap_or_repeat() {
    let store = MemEvents::new(
        [10, 4, 8, 2, 6]
            .into_iter()
            .map(|seq| event(seq, "trade", "42", "a"))
            .collect(),
    );
    let read = provider(store.clone());
    let mut req = PageReq::new(2);
    let mut sizes = Vec::new();
    let mut seqs = Vec::new();
    loop {
        let page = block_on(read.events(None, None, req.clone())).unwrap();
        sizes.push(page.items.len());
        for item in &page.items {
            let seq = item
                .strip_prefix(r#"{"seq":"#)
                .and_then(|s| s.split(',').next())
                .unwrap();
            seqs.push(seq.parse::<i64>().unwrap());
        }
        match page.next_cursor {
            Some(c) => req.cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(sizes, vec![2, 2, 1]);
    assert_eq!(seqs, vec![2, 4, 6, 8, 10]);
    let after: Vec<_> = store.calls().iter().map(|c| (c.2, c.3)).collect();
    assert_eq!(after, vec![(None, 3), (Some(4), 3), (Some(8), 3)]);
}

#[test]
fn status_sse_events_limit_0_and_201_are_validation_without_a_read() {
    let store = MemEvents::new(vec![event(1, "trade", "42", "a")]);
    let read = provider(store.clone());
    for limit in [0, 201] {
        let r = block_on(read.events(None, None, PageReq::new(limit)));
        assert_eq!(validation_field(r), "limit", "limit {limit}");
    }
    assert!(store.calls().is_empty(), "{:?}", store.calls());
}

#[test]
fn status_sse_events_bad_cursor_is_validation_without_a_read() {
    let store = MemEvents::new(vec![event(1, "trade", "42", "a")]);
    let read = provider(store.clone());
    for bad in ["", "e:", "e:x", "e:007", "e:-1", "p:1", "e:1:2"] {
        let mut req = PageReq::new(10);
        req.cursor = Some(bad.to_owned());
        let r = block_on(read.events(None, None, req));
        assert_eq!(validation_field(r), "cursor", "cursor {bad:?}");
    }
    assert!(store.calls().is_empty(), "{:?}", store.calls());
}

#[test]
fn status_sse_events_filters_reach_the_store() {
    let store = MemEvents::new(vec![
        event(1, "trade", "42", "a"),
        event(2, "trade", "43", "b"),
        event(3, "outbox", "42", "c"),
    ]);
    let read = provider(store.clone());
    let page = block_on(read.events(Some("trade".to_owned()), Some(42), PageReq::new(50))).unwrap();
    assert_eq!(page.items.len(), 1, "{:?}", page.items);
    assert!(
        page.items[0].starts_with(r#"{"seq":1,"#),
        "{}",
        page.items[0]
    );
    assert_eq!(
        store.calls(),
        vec![(Some("trade".to_owned()), Some("42".to_owned()), None, 51)]
    );
}
