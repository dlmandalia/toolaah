//! CR-133 M26 `Read` over Postgres: `ReadViews<PgReadStore, StatusProvider<PgStatusStore, _>>` on
//! `v_dashboard_party_period`, `v_pending` (sql/0100) and `v_trade_position` (sql/0105). The cases
//! follow `crates/toolaah-core-bin/tests/wire_read.rs` (`at_fr_33_a`, `at_fr_62_a`, `wire_read`);
//! each expected item is the exact JSON text `ReadViews` / `StatusReader` writes. CR-224: `status`
//! starts with the gold and silver `position` and the `desk` items, and `pending` with the attention
//! items; the clock is fixed at 2026-12-05 IST, a day with no seeded trade.

use std::sync::Arc;

use sqlx::PgPool;
use toolaah_ports::{Page, PageReq, Read};
use toolaah_read::pg::{PgEventStore, PgReadStore, PgStatusStore};
use toolaah_read::status_sse::StatusProvider;
use toolaah_read::views::ReadViews;

use crate::support::{FixedClock, commodity, seed_delivery, seed_party, test_db};

type PgRead = ReadViews<PgReadStore, StatusProvider<PgStatusStore, PgEventStore>>;

fn read(pool: &PgPool) -> PgRead {
    ReadViews::new(
        PgReadStore::new(pool.clone()),
        StatusProvider::new(
            // 2026-12-05T06:00:00Z, 11:30 IST.
            PgStatusStore::new(
                pool.clone(),
                Arc::new(FixedClock::at_unix_secs(1_796_450_400)),
            ),
            PgEventStore::new(pool.clone()),
        ),
    )
}

/// One priced, dated trade, as `wire_read.rs::seed_trade` inserts it.
struct T<'a> {
    party: i64,
    commodity: i64,
    serial: i32,
    side: &'a str,
    qty: i64,
    price: Option<i64>,
    day: &'a str,
    promised: Option<&'a str>,
    void: bool,
}

impl<'a> T<'a> {
    /// A non-void unpriced trade of `qty` on 2026-11-02 with no promised date.
    fn new(party: i64, commodity: i64, serial: i32, side: &'a str, qty: i64) -> T<'a> {
        T {
            party,
            commodity,
            serial,
            side,
            qty,
            price: None,
            day: "2026-11-02",
            promised: None,
            void: false,
        }
    }
}

/// Inserts `t` with ref `T-<serial>`; returns its id.
async fn seed_trade(pool: &PgPool, t: T<'_>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         gst_incl_price_paise, tax_profile, promised_date, price_state, serial, ref, void, source, \
         trade_day) VALUES ($1, 'DELIVERY', 'OUTRIGHT', $2, $3, $4, $5, '{}', $6::date, \
         'OPEN_PRICED', $7, 'T-' || $7, $8, 'ui', $9::date) RETURNING id",
    )
    .bind(t.side)
    .bind(t.party)
    .bind(t.commodity)
    .bind(t.qty)
    .bind(t.price)
    .bind(t.promised)
    .bind(t.serial)
    .bind(t.void)
    .bind(t.day)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn dashboard_item(party: i64, period: &str, net_qty: i64, value: i64, unpriced: i64) -> String {
    format!(
        r#"{{"counterparty_id":{party},"period":"{period}","net_qty":{net_qty},"net_value_paise":{value},"unpriced_count":{unpriced}}}"#
    )
}

fn status_item(id: i64, reference: &str, qty: i64, delivered: i64, status: &str) -> String {
    format!(
        r#"{{"trade_id":{id},"ref":"{reference}","version":1,"qty":{qty},"delivered_qty":{delivered},"pending":{},"status":"{status}"}}"#,
        qty - delivered
    )
}

/// A CR-224 `position` item; nominals are decimal text.
fn position_item(code: &str, unit: &str, sales: &str, purchases: &str, remaining: &str) -> String {
    format!(
        r#"{{"kind":"position","commodity_code":"{code}","unit_code":"{unit}","remaining_nominal":"{remaining}","sales_nominal":"{sales}","purchases_nominal":"{purchases}"}}"#
    )
}

/// The CR-224 `desk` item with every count zero.
const DESK_ZERO: &str =
    r#"{"kind":"desk","awaiting_receipt_count":0,"sales_count":0,"purchases_count":0}"#;

/// The gold `position` with nothing pending.
fn gold_zero() -> String {
    position_item("gold", "g", "0.0000", "0.0000", "0.0000")
}

/// The first page at `limit`, then each page its `next_cursor` names, until one has none.
async fn pages(view: impl AsyncFn(PageReq) -> Page, limit: u16) -> Vec<Page> {
    let mut out = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = view(req.clone()).await;
        let next = page.next_cursor.clone();
        out.push(page);
        match next {
            Some(c) => req.cursor = Some(c),
            None => return out,
        }
    }
}

/// AT-FR-33-a: dashboard totals by counterparty and period; the void trade is out, the unpriced
/// one counts in `net_qty` and `unpriced_count` only, value rounded once per row.
#[tokio::test]
async fn pg_read_at_fr_33_a_dashboard_totals() {
    let Some(db) = test_db("rd_fr33").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let a = seed_party(pool, "A").await;
    let b = seed_party(pool, "B").await;
    let trades = [
        (a, 1, "buy", 20_000, Some(700_000), "2026-10-03", false),
        (a, 2, "sell", 5_000, Some(710_000), "2026-10-20", false),
        (a, 3, "buy", 1_000, None, "2026-10-21", false),
        (a, 4, "buy", 99_000, Some(1), "2026-10-22", true),
        (a, 5, "sell", 3_000, Some(720_000), "2026-11-01", false),
        (b, 6, "sell", 7_000, Some(705_000), "2026-10-05", false),
    ];
    for (party, serial, side, qty, price, day, void) in trades {
        seed_trade(
            pool,
            T {
                price,
                day,
                void,
                ..T::new(party, silver, serial, side, qty)
            },
        )
        .await;
    }
    let page = read(pool).dashboard(PageReq::new(200)).await.unwrap();
    // Key order: period, then counterparty. 20000*700000 - 5000*710000 = 10_450_000_000 / 10000.
    assert_eq!(
        page.items,
        vec![
            dashboard_item(a, "2026-10", 16_000, 1_045_000, 1),
            dashboard_item(b, "2026-10", -7_000, -493_500, 0),
            dashboard_item(a, "2026-11", -3_000, -216_000, 0),
        ]
    );
    assert_eq!(page.next_cursor, None);
    db.drop_schema().await;
}

/// AT-FR-62-a: `status` answers from the DB with the fixture trade's row and ref.
#[tokio::test]
async fn pg_read_at_fr_62_a_status_row() {
    let Some(db) = test_db("rd_fr62").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let party = seed_party(pool, "P62").await;
    let id = seed_trade(
        pool,
        T {
            price: Some(700_000),
            ..T::new(party, silver, 62, "sell", 12_500)
        },
    )
    .await;
    let page = read(pool).status(PageReq::new(200)).await.unwrap();
    assert_eq!(
        page.items,
        vec![
            gold_zero(),
            position_item("silver", "kg", "1.2500", "0.0000", "1.2500"),
            DESK_ZERO.to_owned(),
            status_item(id, "T-62", 12_500, 0, "OPEN"),
        ]
    );
    assert_eq!(page.next_cursor, None);
    db.drop_schema().await;
}

/// `pending`: open and part-delivered trades with every `PendingRow` field; the void trade and
/// the fully delivered trade are not listed. `status` still lists the delivered one.
#[tokio::test]
async fn pg_read_pending_rows() {
    let Some(db) = test_db("rd_pend").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let party = seed_party(pool, "PD").await;
    let open = seed_trade(
        pool,
        T {
            promised: Some("2026-12-01"),
            ..T::new(party, silver, 1, "buy", 10_000)
        },
    )
    .await;
    seed_trade(
        pool,
        T {
            void: true,
            ..T::new(party, silver, 2, "buy", 20_000)
        },
    )
    .await;
    let done = seed_trade(pool, T::new(party, silver, 3, "sell", 30_000)).await;
    seed_delivery(pool, done, silver, 30_000).await;
    let later = seed_trade(
        pool,
        T {
            day: "2026-10-09",
            ..T::new(party, silver, 4, "sell", 40_000)
        },
    )
    .await;
    let read = read(pool);
    let page = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(
        page.items,
        vec![
            // CR-224: the open sell with nothing allocated is ready for allocation.
            r#"{"kind":"delivery_ready","delivery_ref":"T-4","party_name":"PD","detail":"4.0000 kg silver"}"#.to_owned(),
            format!(
                r#"{{"trade_id":{open},"ref":"T-1","side":"buy","counterparty_id":{party},"commodity_id":{silver},"trade_day":"2026-11-02","promised_date":"2026-12-01","qty":10000,"delivered_qty":0,"pending":10000,"status":"OPEN"}}"#
            ),
            format!(
                r#"{{"trade_id":{later},"ref":"T-4","side":"sell","counterparty_id":{party},"commodity_id":{silver},"trade_day":"2026-10-09","promised_date":null,"qty":40000,"delivered_qty":0,"pending":40000,"status":"OPEN"}}"#
            ),
        ]
    );
    assert_eq!(page.next_cursor, None);
    let status = read.status(PageReq::new(200)).await.unwrap();
    assert_eq!(
        status.items,
        vec![
            gold_zero(),
            // Sales pending 40000 (T-4; T-3 is delivered), purchases 10000 (T-1; T-2 is void).
            position_item("silver", "kg", "4.0000", "1.0000", "5.0000"),
            DESK_ZERO.to_owned(),
            status_item(open, "T-1", 10_000, 0, "OPEN"),
            status_item(done, "T-3", 30_000, 30_000, "DELIVERED"),
            status_item(later, "T-4", 40_000, 0, "OPEN"),
        ]
    );
    db.drop_schema().await;
}

/// Dashboard keyset paging at `limit` 2 over four rows: the cursor after `(2026-10, b)` must keep
/// `(2026-10, c)` (counterparty boundary in one period) and `(2026-11, a)` (period boundary with a
/// smaller counterparty).
#[tokio::test]
async fn pg_read_dashboard_paging() {
    let Some(db) = test_db("rd_pgdash").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let a = seed_party(pool, "A").await;
    let b = seed_party(pool, "B").await;
    let c = seed_party(pool, "C").await;
    for (party, serial, day) in [
        (a, 1, "2026-10-03"),
        (b, 2, "2026-10-04"),
        (c, 3, "2026-10-05"),
        (a, 4, "2026-11-06"),
    ] {
        seed_trade(
            pool,
            T {
                price: Some(700_000),
                day,
                ..T::new(party, silver, serial, "buy", 10_000)
            },
        )
        .await;
    }
    let read = read(pool);
    let pages = pages(async |req| read.dashboard(req).await.unwrap(), 2).await;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].items.len(), 2);
    assert!(pages[0].next_cursor.is_some());
    assert_eq!(pages[1].next_cursor, None);
    let all: Vec<String> = pages.into_iter().flat_map(|p| p.items).collect();
    let want: Vec<String> = [
        (a, "2026-10"),
        (b, "2026-10"),
        (c, "2026-10"),
        (a, "2026-11"),
    ]
    .into_iter()
    .map(|(party, period)| dashboard_item(party, period, 10_000, 700_000, 0))
    .collect();
    assert_eq!(all, want);
    db.drop_schema().await;
}

/// Pending keyset paging at `limit` 2 over three rows.
#[tokio::test]
async fn pg_read_pending_paging() {
    let Some(db) = test_db("rd_pgpend").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let party = seed_party(pool, "PP").await;
    let mut ids = Vec::new();
    for serial in 1..=3 {
        ids.push(seed_trade(pool, T::new(party, silver, serial, "buy", 1_000)).await);
    }
    let read = read(pool);
    let pages = pages(async |req| read.pending(req).await.unwrap(), 2).await;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].items.len(), 2);
    assert!(pages[0].next_cursor.is_some());
    assert_eq!(pages[1].next_cursor, None);
    let all: Vec<String> = pages.into_iter().flat_map(|p| p.items).collect();
    let want: Vec<String> = ids
        .iter()
        .zip(1..)
        .map(|(id, serial)| {
            format!(
                r#"{{"trade_id":{id},"ref":"T-{serial}","side":"buy","counterparty_id":{party},"commodity_id":{silver},"trade_day":"2026-11-02","promised_date":null,"qty":1000,"delivered_qty":0,"pending":1000,"status":"OPEN"}}"#
            )
        })
        .collect();
    assert_eq!(all, want);
    db.drop_schema().await;
}

/// Status keyset paging at `limit` 2 over three rows.
#[tokio::test]
async fn pg_read_status_paging() {
    let Some(db) = test_db("rd_pgstat").await else {
        return;
    };
    let pool = &db.pool;
    let silver = commodity(pool, "silver").await;
    let party = seed_party(pool, "PS").await;
    let mut want = Vec::new();
    for serial in 1..=3 {
        let id = seed_trade(pool, T::new(party, silver, serial, "sell", 2_000)).await;
        want.push(status_item(id, &format!("T-{serial}"), 2_000, 0, "OPEN"));
    }
    let read = read(pool);
    let pages = pages(async |req| read.status(req).await.unwrap(), 2).await;
    // CR-224: the three summary items lead, so six items make three pages.
    assert_eq!(pages.len(), 3);
    assert_eq!(pages[0].items.len(), 2);
    assert!(pages[0].next_cursor.is_some());
    assert_eq!(pages[1].items.len(), 2);
    assert_eq!(pages[2].next_cursor, None);
    let all: Vec<String> = pages.into_iter().flat_map(|p| p.items).collect();
    let mut with_summary = vec![
        gold_zero(),
        position_item("silver", "kg", "0.6000", "0.0000", "0.6000"),
        DESK_ZERO.to_owned(),
    ];
    with_summary.extend(want);
    assert_eq!(all, with_summary);
    db.drop_schema().await;
}

/// No trades: dashboard and pending are one empty page with no cursor; status is only the CR-224
/// zero summary, with no cursor.
#[tokio::test]
async fn pg_read_empty_db() {
    let Some(db) = test_db("rd_empty").await else {
        return;
    };
    let read = read(&db.pool);
    for page in [
        read.dashboard(PageReq::new(200)).await.unwrap(),
        read.pending(PageReq::new(200)).await.unwrap(),
    ] {
        assert!(page.items.is_empty(), "{:?}", page.items);
        assert_eq!(page.next_cursor, None);
    }
    let status = read.status(PageReq::new(200)).await.unwrap();
    assert_eq!(
        status.items,
        vec![
            gold_zero(),
            position_item("silver", "kg", "0.0000", "0.0000", "0.0000"),
            DESK_ZERO.to_owned(),
        ]
    );
    assert_eq!(status.next_cursor, None);
    db.drop_schema().await;
}
