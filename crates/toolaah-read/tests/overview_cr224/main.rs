#![cfg(feature = "postgres")]
//! CR-224 Overview reads against PostgreSQL 16: `ReadViews<PgReadStore, StatusProvider<PgStatusStore,
//! PgEventStore>>` serves the gold and silver `position` and the `desk` on `status`, and the
//! `rate_pending`, `delivery_ready` and `stock_import` attention items on `pending`, ahead of the
//! unchanged `v_trade_position` / `v_pending` rows.
//!
//! The harness is `tests/pg/support.rs` by `#[path]`, with `support::require_pg`
//! (`toolaah-db/tests/support/require_pg.rs`, by `#[path]` there): each test builds a fresh
//! schema with every `contracts/sql/*.sql` applied; without `TOOLAAH_TEST_DB_URL` it prints `SKIP pg` and returns, and
//! with `TOOLAAH_REQUIRE_PG=1` it fails instead. The `toolaah_app` case applies the migrations to a
//! fresh database (the 0014 grants name schema `public`) and reads with `SET ROLE toolaah_app`.
//! The business day comes from `support::FixedClock`, a test `Clock` stopped at one instant.
//!
//! With `CR224_CAPTURE_DIR` set, `overview_cr224_capture_responses` also writes the
//! `{items, next_cursor}` bodies to that directory (evidence/CR-224/responses).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the seam signatures
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

#[path = "../pg/support.rs"]
#[allow(dead_code)]
mod support;

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Arc;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};
use toolaah_read::pg::{PgEventStore, PgReadStore, PgStatusStore};
use toolaah_read::status_sse::StatusProvider;
use toolaah_read::views::ReadViews;

use support::{FixedClock, commodity, seed_party, test_db};

type PgRead = ReadViews<PgReadStore, StatusProvider<PgStatusStore, PgEventStore>>;

/// 2027-01-01T18:29:59Z: 23:59:59 IST, still 2027-01-01 in Asia/Kolkata.
const LAST_SECOND_JAN_1_IST: i64 = 1_798_828_199;
/// 2027-01-01T18:30:00Z: 00:00:00 IST on 2027-01-02.
const FIRST_SECOND_JAN_2_IST: i64 = 1_798_828_200;

/// The read port over `pool`, with the desk's business day from a clock stopped at `unix_secs`.
fn read(pool: &PgPool, unix_secs: i64) -> PgRead {
    ReadViews::new(
        PgReadStore::new(pool.clone()),
        StatusProvider::new(
            PgStatusStore::new(pool.clone(), Arc::new(FixedClock::at_unix_secs(unix_secs))),
            PgEventStore::new(pool.clone()),
        ),
    )
}

/// One trade to insert; `closed_short` stamps `closed_short_at` with `short_closed_qty`.
struct T<'a> {
    party: i64,
    commodity: i64,
    serial: i32,
    side: &'a str,
    qty: i64,
    unpriced: bool,
    day: &'a str,
    void: bool,
    reference: &'a str,
    short_closed_qty: i64,
}

impl<'a> T<'a> {
    /// A non-void priced trade on 2026-12-20.
    fn new(
        reference: &'a str,
        party: i64,
        commodity: i64,
        serial: i32,
        side: &'a str,
        qty: i64,
    ) -> T<'a> {
        T {
            party,
            commodity,
            serial,
            side,
            qty,
            unpriced: false,
            day: "2026-12-20",
            void: false,
            reference,
            short_closed_qty: 0,
        }
    }
}

/// Inserts `t`; returns its id.
async fn seed_trade(pool: &PgPool, t: T<'_>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, void, source, trade_day, closed_short_at, \
         short_closed_qty) VALUES ($1, 'DELIVERY', 'OUTRIGHT', $2, $3, $4, '{}', \
         CASE WHEN $5 THEN 'OPEN_UNPRICED' ELSE 'OPEN_PRICED' END, $6, $7, $8, 'ui', $9::date, \
         CASE WHEN $10::bigint > 0 THEN timestamptz '2026-12-31 10:00:00+00' END, $10::bigint) \
         RETURNING id",
    )
    .bind(t.side)
    .bind(t.party)
    .bind(t.commodity)
    .bind(t.qty)
    .bind(t.unpriced)
    .bind(t.serial)
    .bind(t.reference)
    .bind(t.void)
    .bind(t.day)
    .bind(t.short_closed_qty)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A receipt, one bar of `weight` (lot `A<trade>-<n>`) and an allocation of it to `trade` in
/// `state` with `delivery_date`.
async fn seed_alloc(
    pool: &PgPool,
    trade: i64,
    commodity: i64,
    n: i32,
    weight: i64,
    state: &str,
    delivery_date: &str,
) {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) \
         VALUES ($1, timestamptz '2026-12-20 10:00:00+00') RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
         SELECT $1, 'A' || $2::bigint || '-' || $3::int, 1, $4, $5, 'B', counterparty_id \
         FROM trade WHERE id = $2 RETURNING id",
    )
    .bind(commodity)
    .bind(trade)
    .bind(n)
    .bind(weight)
    .bind(receipt)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) VALUES ($1, $2, $3, $4::date)",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .bind(delivery_date)
    .execute(pool)
    .await
    .unwrap();
}

/// One `sheet_old_excess_note` row.
async fn seed_note(pool: &PgPool, row_key: &str, commodity: &str, cleared: bool) {
    sqlx::query(
        "INSERT INTO sheet_old_excess_note (row_key, legal_entity, commodity, note_text, cleared) \
         VALUES ($1, 'LE', $2, 'old excess', $3)",
    )
    .bind(row_key)
    .bind(commodity)
    .bind(cleared)
    .execute(pool)
    .await
    .unwrap();
}

/// The seeded trade ids, parties and commodities.
#[derive(Clone, Copy, Debug)]
struct Fixture {
    acme: i64,
    zen: i64,
    gold: i64,
    silver: i64,
    /// Gold sell 1.4 g, 2027-01-01, unpriced, nothing allocated.
    t1: i64,
    /// Gold buy 1 g, 2027-01-01.
    t2: i64,
    /// Void gold sell 5 g, 2027-01-01, unpriced, with a COMMITTED allocation.
    t3: i64,
    /// Silver sell 150 kg, 2027-01-02: 30 kg RELEASED, 30 kg COMMITTED for 2027-01-02.
    t4: i64,
    /// Silver buy 60 kg, 2027-01-02, unpriced, 10 kg COMMITTED for 2027-01-01.
    t5: i64,
    /// Silver sell 30 kg, 2026-12-31, fully BILLED for 2026-12-31.
    t6: i64,
    /// Silver sell 10 kg, fully RELEASED.
    t7: i64,
    /// Silver sell 10 kg, closed short with 4 kg.
    t8: i64,
}

/// Every case the Overview figures read: void, released, committed, billed and closed-short trades
/// on both sides of both commodities, and five old-sheet excess notes (one cleared).
async fn seed_fixture(pool: &PgPool) -> Fixture {
    let acme = seed_party(pool, "Acme Bullion").await;
    let zen = seed_party(pool, "Zen Traders").await;
    let gold = commodity(pool, "gold").await;
    let silver = commodity(pool, "silver").await;
    let t1 = seed_trade(
        pool,
        T {
            unpriced: true,
            day: "2027-01-01",
            ..T::new("T-G-S1", acme, gold, 1, "sell", 14_000)
        },
    )
    .await;
    let t2 = seed_trade(
        pool,
        T {
            day: "2027-01-01",
            ..T::new("T-G-B1", zen, gold, 1, "buy", 10_000)
        },
    )
    .await;
    let t3 = seed_trade(
        pool,
        T {
            unpriced: true,
            void: true,
            day: "2027-01-01",
            ..T::new("T-G-V", acme, gold, 2, "sell", 50_000)
        },
    )
    .await;
    seed_alloc(pool, t3, gold, 1, 50_000, "COMMITTED", "2026-12-31").await;
    let t4 = seed_trade(
        pool,
        T {
            day: "2027-01-02",
            ..T::new("T-S-S1", zen, silver, 1, "sell", 1_500_000)
        },
    )
    .await;
    seed_alloc(pool, t4, silver, 1, 300_000, "RELEASED", "2026-12-30").await;
    seed_alloc(pool, t4, silver, 2, 300_000, "COMMITTED", "2027-01-02").await;
    let t5 = seed_trade(
        pool,
        T {
            unpriced: true,
            day: "2027-01-02",
            ..T::new("T-S-B1", acme, silver, 1, "buy", 600_000)
        },
    )
    .await;
    seed_alloc(pool, t5, silver, 1, 100_000, "COMMITTED", "2027-01-01").await;
    let t6 = seed_trade(
        pool,
        T {
            day: "2026-12-31",
            ..T::new("T-S-S2", acme, silver, 2, "sell", 300_000)
        },
    )
    .await;
    seed_alloc(pool, t6, silver, 1, 300_000, "BILLED", "2026-12-31").await;
    let t7 = seed_trade(pool, T::new("T-S-S3", acme, silver, 3, "sell", 100_000)).await;
    seed_alloc(pool, t7, silver, 1, 100_000, "RELEASED", "2026-12-21").await;
    let t8 = seed_trade(
        pool,
        T {
            short_closed_qty: 40_000,
            ..T::new("T-S-S4", zen, silver, 4, "sell", 100_000)
        },
    )
    .await;
    seed_note(pool, "n1", " silver ", false).await;
    seed_note(pool, "n2", "Gold", false).await;
    seed_note(pool, "n3", "  ", false).await;
    seed_note(pool, "n4", "silver", false).await;
    seed_note(pool, "n5", "Platinum", true).await;
    Fixture {
        acme,
        zen,
        gold,
        silver,
        t1,
        t2,
        t3,
        t4,
        t5,
        t6,
        t7,
        t8,
    }
}

fn position(code: &str, unit: &str, remaining: &str, sales: &str, purchases: &str) -> String {
    format!(
        r#"{{"kind":"position","commodity_code":"{code}","unit_code":"{unit}","remaining_nominal":"{remaining}","sales_nominal":"{sales}","purchases_nominal":"{purchases}"}}"#
    )
}

fn desk(awaiting: i64, sales: i64, purchases: i64) -> String {
    format!(
        r#"{{"kind":"desk","awaiting_receipt_count":{awaiting},"sales_count":{sales},"purchases_count":{purchases}}}"#
    )
}

/// A `v_trade_position` row as `StatusReader` wrote it before CR-224.
fn status_row(
    id: i64,
    reference: &str,
    qty: i64,
    delivered: i64,
    pending: i64,
    st: &str,
) -> String {
    format!(
        r#"{{"trade_id":{id},"ref":"{reference}","version":1,"qty":{qty},"delivered_qty":{delivered},"pending":{pending},"status":"{st}"}}"#
    )
}

/// A `v_pending` row as `ReadViews` wrote it before CR-224 (no promised date in this fixture).
#[allow(clippy::too_many_arguments)]
fn pending_row(
    id: i64,
    reference: &str,
    side: &str,
    party: i64,
    commodity: i64,
    day: &str,
    qty: i64,
    delivered: i64,
    pending: i64,
    st: &str,
) -> String {
    format!(
        r#"{{"trade_id":{id},"ref":"{reference}","side":"{side}","counterparty_id":{party},"commodity_id":{commodity},"trade_day":"{day}","promised_date":null,"qty":{qty},"delivered_qty":{delivered},"pending":{pending},"status":"{st}"}}"#
    )
}

/// The fixture's `v_trade_position` rows, by trade id (the void T3 is absent).
fn fixture_status_rows(f: &Fixture) -> Vec<String> {
    vec![
        status_row(f.t1, "T-G-S1", 14_000, 0, 14_000, "OPEN"),
        status_row(f.t2, "T-G-B1", 10_000, 0, 10_000, "OPEN"),
        status_row(
            f.t4,
            "T-S-S1",
            1_500_000,
            300_000,
            1_200_000,
            "PART_DELIVERED",
        ),
        status_row(f.t5, "T-S-B1", 600_000, 0, 600_000, "OPEN"),
        status_row(f.t6, "T-S-S2", 300_000, 0, 300_000, "OPEN"),
        status_row(f.t7, "T-S-S3", 100_000, 100_000, 0, "DELIVERED"),
        status_row(f.t8, "T-S-S4", 100_000, 0, 60_000, "DELIVERED"),
    ]
}

/// The fixture's `v_pending` rows, by trade id (void T3 and delivered T7 are absent).
fn fixture_pending_rows(f: &Fixture) -> Vec<String> {
    let (g, s) = (f.gold, f.silver);
    vec![
        pending_row(
            f.t1,
            "T-G-S1",
            "sell",
            f.acme,
            g,
            "2027-01-01",
            14_000,
            0,
            14_000,
            "OPEN",
        ),
        pending_row(
            f.t2,
            "T-G-B1",
            "buy",
            f.zen,
            g,
            "2027-01-01",
            10_000,
            0,
            10_000,
            "OPEN",
        ),
        pending_row(
            f.t4,
            "T-S-S1",
            "sell",
            f.zen,
            s,
            "2027-01-02",
            1_500_000,
            300_000,
            1_200_000,
            "PART_DELIVERED",
        ),
        pending_row(
            f.t5,
            "T-S-B1",
            "buy",
            f.acme,
            s,
            "2027-01-02",
            600_000,
            0,
            600_000,
            "OPEN",
        ),
        pending_row(
            f.t6,
            "T-S-S2",
            "sell",
            f.acme,
            s,
            "2026-12-31",
            300_000,
            0,
            300_000,
            "OPEN",
        ),
        pending_row(
            f.t8,
            "T-S-S4",
            "sell",
            f.zen,
            s,
            "2026-12-20",
            100_000,
            0,
            60_000,
            "DELIVERED",
        ),
    ]
}

/// The fixture's attention items: 2 unpriced non-void trades (T1, T5), the sells with stock left
/// to allocate (T1 1.4 g; T4 150 - 30 released - 30 committed = 90 kg), and 4 uncleared notes.
fn fixture_attention() -> Vec<String> {
    vec![
        r#"{"kind":"rate_pending","booking_count":2}"#.to_owned(),
        r#"{"kind":"delivery_ready","delivery_ref":"T-G-S1","party_name":"Acme Bullion","detail":"1.4000 g gold"}"#.to_owned(),
        r#"{"kind":"delivery_ready","delivery_ref":"T-S-S1","party_name":"Zen Traders","detail":"90.0000 kg silver"}"#.to_owned(),
        r#"{"kind":"stock_import","import_count":4,"detail":"Old-sheet excess notes to clear: Gold / silver"}"#.to_owned(),
    ]
}

/// Gold: sales pending 1.4 g (T1), purchases 1 g (T2). Silver: sales 120 (T4) + 30 (T6) + 0 (T7)
/// + 6 (T8) = 156 kg, purchases 60 kg (T5).
fn fixture_positions() -> Vec<String> {
    vec![
        position("gold", "g", "2.4000", "1.4000", "1.0000"),
        position("silver", "kg", "216.0000", "156.0000", "60.0000"),
    ]
}

/// Every page from `limit`, following `next_cursor`; panics on an error.
async fn walk(view: impl AsyncFn(PageReq) -> Result<Page, Error>, limit: u16) -> Vec<String> {
    let mut items = Vec::new();
    let mut req = PageReq::new(limit);
    loop {
        let page = view(req.clone()).await.unwrap();
        assert!(page.items.len() <= usize::from(limit), "limit {limit}");
        assert!(
            page.next_cursor.is_none() || page.items.len() == usize::from(limit),
            "a short page has no cursor (limit {limit})"
        );
        let next = page.next_cursor.clone();
        items.extend(page.items);
        match next {
            Some(c) => req.cursor = Some(c),
            None => return items,
        }
    }
}

fn concat(parts: &[Vec<String>]) -> Vec<String> {
    parts.iter().flatten().cloned().collect()
}

/// `{items, next_cursor}` as the response body text.
fn body(page: &Page) -> String {
    let cursor = match &page.next_cursor {
        Some(c) => format!("\"{c}\""),
        None => "null".to_owned(),
    };
    format!(
        "{{\"items\":[{}],\"next_cursor\":{cursor}}}",
        page.items.join(",")
    )
}

const EMPTY_GOLD: &str = r#"{"kind":"position","commodity_code":"gold","unit_code":"g","remaining_nominal":"0.0000","sales_nominal":"0.0000","purchases_nominal":"0.0000"}"#;
const EMPTY_SILVER: &str = r#"{"kind":"position","commodity_code":"silver","unit_code":"kg","remaining_nominal":"0.0000","sales_nominal":"0.0000","purchases_nominal":"0.0000"}"#;
const EMPTY_DESK: &str =
    r#"{"kind":"desk","awaiting_receipt_count":0,"sales_count":0,"purchases_count":0}"#;

/// Empty database: status is exactly the zero gold, silver and desk items; pending is empty.
#[tokio::test]
async fn overview_cr224_empty_database() {
    let Some(db) = test_db("cr224_empty").await else {
        return;
    };
    let read = read(&db.pool, LAST_SECOND_JAN_1_IST);
    let status = read.status(PageReq::new(200)).await.unwrap();
    assert_eq!(status.items, vec![EMPTY_GOLD, EMPTY_SILVER, EMPTY_DESK]);
    assert_eq!(status.next_cursor, None);
    let pending = read.pending(PageReq::new(200)).await.unwrap();
    assert!(pending.items.is_empty(), "{:?}", pending.items);
    assert_eq!(pending.next_cursor, None);
    for item in &status.items {
        assert!(!item.contains("manual_receipts_paise"), "{item}");
    }
    db.drop_schema().await;
}

/// Positions: pending sums per side over non-void trades; the void sell and released bars are
/// out. Desk: 2027-01-01 IST up to 18:29:59Z, 2027-01-02 IST from 18:30:00Z.
#[tokio::test]
async fn overview_cr224_positions_and_desk_across_the_ist_boundary() {
    let Some(db) = test_db("cr224_desk").await else {
        return;
    };
    let f = seed_fixture(&db.pool).await;
    // 2027-01-01: sells T1 (T3 is void), buys T2; awaiting: T6 BILLED for 2026-12-31 (T4's
    // COMMITTED bar is for 2027-01-02, T5 is a buy, T3 is void).
    let jan1 = read(&db.pool, LAST_SECOND_JAN_1_IST)
        .status(PageReq::new(200))
        .await
        .unwrap();
    assert_eq!(
        jan1.items,
        concat(&[
            fixture_positions(),
            vec![desk(1, 1, 1)],
            fixture_status_rows(&f)
        ])
    );
    assert_eq!(jan1.next_cursor, None);
    // 2027-01-02: sells T4, buys T5; awaiting: T4 and T6, once each.
    let jan2 = read(&db.pool, FIRST_SECOND_JAN_2_IST)
        .status(PageReq::new(200))
        .await
        .unwrap();
    assert_eq!(
        jan2.items,
        concat(&[
            fixture_positions(),
            vec![desk(2, 1, 1)],
            fixture_status_rows(&f)
        ])
    );
    let void_row = format!(r#"{{"trade_id":{},"#, f.t3);
    assert!(jan2.items.iter().all(|i| !i.starts_with(&void_row)));
    // The clock alone moves the desk: the positions and rows are the same.
    assert_eq!(jan1.items[..2], jan2.items[..2]);
    assert_eq!(jan1.items[3..], jan2.items[3..]);
    db.drop_schema().await;
}

/// Each attention item's fields and order, ahead of the `v_pending` rows.
#[tokio::test]
async fn overview_cr224_attention_items_and_order() {
    let Some(db) = test_db("cr224_attn").await else {
        return;
    };
    let f = seed_fixture(&db.pool).await;
    let page = read(&db.pool, LAST_SECOND_JAN_1_IST)
        .pending(PageReq::new(200))
        .await
        .unwrap();
    assert_eq!(
        page.items,
        concat(&[fixture_attention(), fixture_pending_rows(&f)])
    );
    assert_eq!(page.next_cursor, None);
    db.drop_schema().await;
}

/// Each category disappears once nothing is pending for it; the rows stay.
#[tokio::test]
async fn overview_cr224_attention_absent_when_nothing_pending() {
    let Some(db) = test_db("cr224_none").await else {
        return;
    };
    let f = seed_fixture(&db.pool).await;
    let pool = &db.pool;
    let read = read(pool, LAST_SECOND_JAN_1_IST);
    let attention = fixture_attention();

    sqlx::query("UPDATE sheet_old_excess_note SET cleared = true")
        .execute(pool)
        .await
        .unwrap();
    let page = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(
        page.items,
        concat(&[attention[..3].to_vec(), fixture_pending_rows(&f)])
    );

    sqlx::query("UPDATE trade SET price_state = 'OPEN_PRICED'")
        .execute(pool)
        .await
        .unwrap();
    let page = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(
        page.items,
        concat(&[attention[1..3].to_vec(), fixture_pending_rows(&f)])
    );

    // Allocate T1 in full and the rest of T4: no sell has stock left to allocate.
    seed_alloc(pool, f.t1, f.gold, 1, 14_000, "COMMITTED", "2027-01-05").await;
    seed_alloc(pool, f.t4, f.silver, 3, 900_000, "PREVIEW", "2027-01-05").await;
    let page = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(page.items, fixture_pending_rows(&f));
    assert!(page.items.iter().all(|i| !i.contains(r#""kind""#)));
    assert_eq!(page.next_cursor, None);
    db.drop_schema().await;
}

/// Walks at `limit` 1, 2 and 3 equal the `limit` 200 walk on both endpoints, each item once; the
/// new cursor forms appear, and old cursors keep their meaning (after the row, summary and
/// attention done).
#[tokio::test]
async fn overview_cr224_pagination() {
    let Some(db) = test_db("cr224_page").await else {
        return;
    };
    let f = seed_fixture(&db.pool).await;
    let read = read(&db.pool, LAST_SECOND_JAN_1_IST);
    let status = walk(async |r| read.status(r).await, 200).await;
    let pending = walk(async |r| read.pending(r).await, 200).await;
    assert_eq!(status.len(), 3 + 7);
    assert_eq!(pending.len(), 4 + 6);
    for limit in [1, 2, 3] {
        assert_eq!(
            walk(async |r| read.status(r).await, limit).await,
            status,
            "status {limit}"
        );
        assert_eq!(
            walk(async |r| read.pending(r).await, limit).await,
            pending,
            "pending {limit}"
        );
    }
    assert_eq!(status.iter().collect::<HashSet<_>>().len(), status.len());
    assert_eq!(pending.iter().collect::<HashSet<_>>().len(), pending.len());

    let mut cursors = Vec::new();
    let mut req = PageReq::new(1);
    loop {
        let page = read.pending(req.clone()).await.unwrap();
        match page.next_cursor {
            Some(c) => {
                cursors.push(c.clone());
                req.cursor = Some(c);
            }
            None => break,
        }
    }
    assert_eq!(
        cursors[..5],
        [
            "a:r".to_owned(),
            format!("a:d:{}", f.t1),
            format!("a:d:{}", f.t4),
            "a:s".to_owned(),
            format!("p:{}", f.t1),
        ]
    );
    let first = read.status(PageReq::new(3)).await.unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("o:3"));

    // Old cursors: `p<trade_id>` / `p:<trade_id>` resume after that row, with no summary or
    // attention item again.
    let mut req = PageReq::new(200);
    req.cursor = Some(format!("p{}", f.t2));
    let page = read.status(req).await.unwrap();
    assert_eq!(page.items, fixture_status_rows(&f)[2..]);
    let mut req = PageReq::new(200);
    req.cursor = Some(format!("p:{}", f.t2));
    let page = read.pending(req).await.unwrap();
    assert_eq!(page.items, fixture_pending_rows(&f)[2..]);

    // Malformed and other-view cursors are VALIDATION.
    for (bad, status_view) in [
        ("o:0", true),
        ("o:4", true),
        ("o:01", true),
        ("a:r", true),
        ("p:1", true),
        ("a:", false),
        ("a:x", false),
        ("a:d:", false),
        ("a:d:007", false),
        ("a:d:-0", false),
        ("a:r:1", false),
        ("p:o:1", false),
        ("o:1", false),
        ("p1", false),
    ] {
        let mut req = PageReq::new(10);
        req.cursor = Some(bad.to_owned());
        let err = if status_view {
            read.status(req).await
        } else {
            read.pending(req).await
        }
        .expect_err(bad);
        assert_eq!(err.code, ErrorCode::Validation, "{bad}");
    }
    db.drop_schema().await;
}

/// The rows after the new items are byte-equal to the pre-CR-224 item JSON for the same data, and
/// the rows alone are what the old `p` cursors before the first id return.
#[tokio::test]
async fn overview_cr224_existing_rows_unchanged() {
    let Some(db) = test_db("cr224_rows").await else {
        return;
    };
    let f = seed_fixture(&db.pool).await;
    let read = read(&db.pool, LAST_SECOND_JAN_1_IST);
    let status = walk(async |r| read.status(r).await, 200).await;
    assert_eq!(status[3..], fixture_status_rows(&f));
    let pending = walk(async |r| read.pending(r).await, 200).await;
    assert_eq!(pending[4..], fixture_pending_rows(&f));
    let mut req = PageReq::new(200);
    req.cursor = Some("p0".to_owned());
    assert_eq!(
        read.status(req).await.unwrap().items,
        fixture_status_rows(&f)
    );
    let mut req = PageReq::new(200);
    req.cursor = Some("p:0".to_owned());
    assert_eq!(
        read.pending(req).await.unwrap().items,
        fixture_pending_rows(&f)
    );
    db.drop_schema().await;
}

/// A dropped schema, a missing commodity row and a closed pool are typed `INTERNAL` errors, never
/// zeros or an empty page.
#[tokio::test]
async fn overview_cr224_database_failure_is_internal() {
    let Some(db) = test_db("cr224_fail").await else {
        return;
    };
    seed_fixture(&db.pool).await;
    let read = read(&db.pool, LAST_SECOND_JAN_1_IST);

    sqlx::query("UPDATE commodity SET code = 'silver-old' WHERE code = 'silver'")
        .execute(&db.pool)
        .await
        .unwrap();
    let err = read
        .status(PageReq::new(200))
        .await
        .expect_err("no silver row");
    assert_eq!(err.code, ErrorCode::Internal, "{err:?}");
    sqlx::query("UPDATE commodity SET code = 'silver' WHERE code = 'silver-old'")
        .execute(&db.pool)
        .await
        .unwrap();
    read.status(PageReq::new(200)).await.unwrap();

    let schema: String = sqlx::query_scalar("SELECT current_schema()::text")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let mut c = db.conn().await;
    sqlx::raw_sql(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&mut c)
        .await
        .unwrap();
    for (what, res) in [
        ("status", read.status(PageReq::new(200)).await),
        ("pending", read.pending(PageReq::new(200)).await),
    ] {
        let err = res.expect_err(what);
        assert_eq!(err.code, ErrorCode::Internal, "{what}: {err:?}");
        assert_eq!(err.detail, "database error", "{what}");
    }
    db.pool.close().await;
    for (what, res) in [
        ("status", read.status(PageReq::new(200)).await),
        ("pending", read.pending(PageReq::new(200)).await),
    ] {
        let err = res.expect_err(what);
        assert_eq!(err.code, ErrorCode::Internal, "{what}: {err:?}");
        assert_eq!(err.detail, "database error", "{what}");
    }
    db.drop_schema().await;
}

/// Serialises the files that create or alter cluster-wide roles, as `support::test_db` does.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// Every `contracts/sql/*.sql` in name order on `c`.
async fn apply_migrations(c: &mut PgConnection, lock: &mut PgConnection) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    for f in files {
        let sql = std::fs::read_to_string(&f).unwrap();
        let lower = sql.to_lowercase();
        let roles = lower.contains("create role") || lower.contains("alter role");
        if roles {
            sqlx::raw_sql(APPLY_LOCK).execute(&mut *lock).await.unwrap();
        }
        let applied = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut *c).await;
        if roles {
            sqlx::raw_sql(APPLY_UNLOCK)
                .execute(&mut *lock)
                .await
                .unwrap();
        }
        if let Err(e) = applied {
            panic!("apply {}: {e}", f.display());
        }
    }
}

/// The reads run as `toolaah_app` (`SET ROLE` on every pooled session) in a fresh database with
/// every migration applied in schema `public`, and equal the owner's reads.
#[tokio::test]
async fn overview_cr224_reads_as_toolaah_app() {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        support::require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let base = PgConnectOptions::from_str(&url).unwrap();
    let name = format!("cr224_app_{}", std::process::id());
    let mut admin = PgConnection::connect_with(&base).await.unwrap();
    for stmt in [
        format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        format!("CREATE DATABASE {name}"),
    ] {
        sqlx::raw_sql(AssertSqlSafe(stmt))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    let opts = base.clone().database(&name);
    {
        let mut c = PgConnection::connect_with(&opts).await.unwrap();
        let mut lock = PgConnection::connect_with(&base).await.unwrap();
        apply_migrations(&mut c, &mut lock).await;
    }
    let owner = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opts.clone())
        .await
        .unwrap();
    let f = seed_fixture(&owner).await;
    let app = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE toolaah_app").execute(&mut *c).await?;
                Ok(())
            })
        })
        .connect_with(opts.clone())
        .await
        .unwrap();
    let user: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&app)
        .await
        .unwrap();
    assert_eq!(user, "toolaah_app");

    let as_app = read(&app, FIRST_SECOND_JAN_2_IST);
    let status = walk(async |r| as_app.status(r).await, 200).await;
    let pending = walk(async |r| as_app.pending(r).await, 200).await;
    assert_eq!(
        status,
        concat(&[
            fixture_positions(),
            vec![desk(2, 1, 1)],
            fixture_status_rows(&f)
        ])
    );
    assert_eq!(
        pending,
        concat(&[fixture_attention(), fixture_pending_rows(&f)])
    );
    let as_owner = read(&owner, FIRST_SECOND_JAN_2_IST);
    assert_eq!(walk(async |r| as_owner.status(r).await, 3).await, status);
    assert_eq!(walk(async |r| as_owner.pending(r).await, 3).await, pending);

    app.close().await;
    owner.close().await;
    sqlx::raw_sql(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
        .execute(&mut admin)
        .await
        .unwrap();
}

/// The bodies behind evidence/CR-224/responses: `/v1/status` and `/v1/pending` at `limit=200` on
/// the empty and on the seeded database. Written to `CR224_CAPTURE_DIR` when it is set.
#[tokio::test]
async fn overview_cr224_capture_responses() {
    let Some(db) = test_db("cr224_capture").await else {
        return;
    };
    let read = read(&db.pool, FIRST_SECOND_JAN_2_IST);
    let empty_status = read.status(PageReq::new(200)).await.unwrap();
    let empty_pending = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(
        empty_status.items,
        vec![EMPTY_GOLD, EMPTY_SILVER, EMPTY_DESK]
    );
    assert!(empty_pending.items.is_empty());
    let f = seed_fixture(&db.pool).await;
    let seeded_status = read.status(PageReq::new(200)).await.unwrap();
    let seeded_pending = read.pending(PageReq::new(200)).await.unwrap();
    assert_eq!(
        seeded_status.items,
        concat(&[
            fixture_positions(),
            vec![desk(2, 1, 1)],
            fixture_status_rows(&f)
        ])
    );
    assert_eq!(
        seeded_pending.items,
        concat(&[fixture_attention(), fixture_pending_rows(&f)])
    );
    if let Some(dir) = std::env::var_os("CR224_CAPTURE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, page) in [
            ("empty-status.json", &empty_status),
            ("empty-pending.json", &empty_pending),
            ("seeded-status.json", &seeded_status),
            ("seeded-pending.json", &seeded_pending),
        ] {
            std::fs::write(dir.join(file), format!("{}\n", body(page))).unwrap();
        }
    }
    db.drop_schema().await;
}
