//! CR-153 `PgEventStore` behind `StatusProvider::events` on the `event` ledger (sql/0010): the
//! filters, ascending `seq`, keyset paging through `next_cursor`, and the exact JSON item text
//! (`at` in UTC with a `Z`, `before` / `after` embedded from `jsonb::text`, escaped strings).

use sqlx::PgPool;
use toolaah_ports::{Page, PageReq, Read};
use toolaah_read::pg::{PgEventStore, PgStatusStore};
use toolaah_read::status_sse::StatusProvider;

use crate::support::{FixedClock, test_db};

const N: i64 = 42;
const M: i64 = 7;

fn provider(pool: &PgPool) -> StatusProvider<PgStatusStore, PgEventStore> {
    StatusProvider::new(
        PgStatusStore::new(
            pool.clone(),
            std::sync::Arc::new(FixedClock::at_unix_secs(0)),
        ),
        PgEventStore::new(pool.clone()),
    )
}

/// One ledger row to insert (zero hashes; the chain is not read).
struct Ev<'a> {
    seq: i64,
    at: &'a str,
    actor: &'a str,
    action: &'a str,
    object_type: &'a str,
    object_id: i64,
    before: Option<&'a str>,
    after: Option<&'a str>,
    version: i32,
}

async fn seed_event(pool: &PgPool, e: &Ev<'_>) {
    sqlx::query(
        "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, \
         object_id, before, after, version) VALUES ($1, decode(repeat('00', 32), 'hex'), \
         decode(repeat('00', 32), 'hex'), $2::timestamptz, $3, 'ui', $4, $5, $6::bigint::text, \
         $7::jsonb, $8::jsonb, $9)",
    )
    .bind(e.seq)
    .bind(e.at)
    .bind(e.actor)
    .bind(e.action)
    .bind(e.object_type)
    .bind(e.object_id)
    .bind(e.before)
    .bind(e.after)
    .bind(e.version)
    .execute(pool)
    .await
    .unwrap();
}

/// Six rows over trade N, trade M and one outbox row, inserted out of `seq` order. Seq 1 has an
/// actor with `"` and `\` and a JSON `after`; seq 1's `at` is in +05:30.
async fn seed(pool: &PgPool) {
    let plain = |seq, action, object_type, object_id| Ev {
        seq,
        at: "2026-12-14 10:00:00+00",
        actor: "u1",
        action,
        object_type,
        object_id,
        before: None,
        after: None,
        version: 1,
    };
    let rows = [
        plain(6, "trade.priced", "trade", N),
        plain(2, "trade.created", "trade", M),
        Ev {
            before: Some(r#"{"qty": 100}"#),
            after: Some(r#"{"qty": 120}"#),
            version: 2,
            ..plain(4, "trade.edited", "trade", N)
        },
        Ev {
            at: "2026-12-14 10:00:01.5+05:30",
            actor: r#"ops "a\b""#,
            after: Some(r#"{"ref": "T-1", "qty": 100}"#),
            ..plain(1, "trade.created", "trade", N)
        },
        plain(5, "trade.edited", "trade", M),
        plain(3, "outbox.sent", "outbox", N),
    ];
    for e in &rows {
        seed_event(pool, e).await;
    }
}

/// The `seq` of each item.
fn seqs(items: &[String]) -> Vec<i64> {
    items
        .iter()
        .map(|i| {
            i.strip_prefix(r#"{"seq":"#)
                .and_then(|s| s.split(',').next())
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| panic!("no seq: {i}"))
        })
        .collect()
}

/// Every page from `limit`, following `next_cursor` until it is null.
async fn all_pages(
    p: &StatusProvider<PgStatusStore, PgEventStore>,
    object_type: Option<&str>,
    object_id: Option<i64>,
    limit: u16,
) -> Vec<Page> {
    let mut out = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = p
            .events(object_type.map(str::to_owned), object_id, req.clone())
            .await
            .unwrap();
        let next = page.next_cursor.clone();
        out.push(page);
        match next {
            Some(c) => req.cursor = Some(c),
            None => return out,
        }
    }
}

#[tokio::test]
async fn pg_events_one_trade_in_seq_order_with_exact_json() {
    let Some(db) = test_db("ev_one").await else {
        return;
    };
    seed(&db.pool).await;
    let page = provider(&db.pool)
        .events(Some("trade".to_owned()), Some(N), PageReq::new(200))
        .await
        .unwrap();
    assert_eq!(
        page.items,
        vec![
            r#"{"seq":1,"at":"2026-12-14T04:30:01.500000Z","actor":"ops \"a\\b\"","source":"ui","action":"trade.created","object_type":"trade","object_id":"42","before":null,"after":{"qty": 100, "ref": "T-1"},"version":1}"#,
            r#"{"seq":4,"at":"2026-12-14T10:00:00.000000Z","actor":"u1","source":"ui","action":"trade.edited","object_type":"trade","object_id":"42","before":{"qty": 100},"after":{"qty": 120},"version":2}"#,
            r#"{"seq":6,"at":"2026-12-14T10:00:00.000000Z","actor":"u1","source":"ui","action":"trade.priced","object_type":"trade","object_id":"42","before":null,"after":null,"version":1}"#,
        ]
    );
    assert_eq!(page.next_cursor, None);
    for item in &page.items {
        let at = item
            .split(r#""at":""#)
            .nth(1)
            .and_then(|s| s.split('"').next());
        assert!(at.is_some_and(|a| a.ends_with('Z')), "{item}");
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_events_paging_covers_every_row_once() {
    let Some(db) = test_db("ev_page").await else {
        return;
    };
    seed(&db.pool).await;
    let p = provider(&db.pool);
    let pages = all_pages(&p, None, None, 2).await;
    let sizes: Vec<_> = pages.iter().map(|pg| pg.items.len()).collect();
    assert_eq!(sizes, vec![2, 2, 2]);
    let got: Vec<i64> = pages.iter().flat_map(|pg| seqs(&pg.items)).collect();
    assert_eq!(got, vec![1, 2, 3, 4, 5, 6]);

    let pages = all_pages(&p, Some("trade"), Some(M), 1).await;
    let got: Vec<i64> = pages.iter().flat_map(|pg| seqs(&pg.items)).collect();
    assert_eq!(got, vec![2, 5]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_events_no_filter_returns_every_row() {
    let Some(db) = test_db("ev_all").await else {
        return;
    };
    seed(&db.pool).await;
    let p = provider(&db.pool);
    let page = p.events(None, None, PageReq::new(200)).await.unwrap();
    assert_eq!(seqs(&page.items), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(page.next_cursor, None);

    let page = p
        .events(Some("outbox".to_owned()), None, PageReq::new(200))
        .await
        .unwrap();
    assert_eq!(seqs(&page.items), vec![3]);
    let page = p.events(None, Some(N), PageReq::new(200)).await.unwrap();
    assert_eq!(seqs(&page.items), vec![1, 3, 4, 6]);
    db.drop_schema().await;
}
