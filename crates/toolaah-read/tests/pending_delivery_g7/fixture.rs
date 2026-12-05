//! The PRD v0.55 fixture (R1-R4), inserted by the admin. Quantities are the schema's `bigint`
//! 1e-4 unit, so 1 kg is [`KG`]:
//! - A sells 100 with 35 delivered (65 pending): 60 on 2026-12-10 (35 delivered), 35 on
//!   2026-12-15 and a 'No date' 5.
//! - A buys 30: 10 on 2026-12-11 and 20 on 2026-12-20.
//! - B sells 50 on 2026-12-12 (10 delivered) and buys 15 on 2026-12-10.
//! - FR-56 short close: A sells 7 on 2026-12-10, 6.8 delivered, then the CR-034 settle stamp
//!   writes `closed_short_at` and `short_closed_qty = 0.2` as `toolaah_app`.
//!
//! Deliveries are bars allocated `RELEASED` or `RECEIVED`.

use std::sync::atomic::{AtomicI32, Ordering};

use sqlx::{PgConnection, PgPool};

/// 1 kg in the schema's 1e-4 unit.
pub const KG: i64 = 10_000;

/// The CR-034 settle stamp statement (`crates/toolaah-delivery/src/extra_short/closed_short_stamp.rs`), restated:
/// `toolaah-read` does not depend on `toolaah-delivery` (evidence/U3.31/defects.md).
pub const STAMP_SQL: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = $2, version = version + 1 WHERE id = $1 AND closed_short_at IS NULL";

/// The seeded ids.
#[derive(Clone, Copy, Debug)]
pub struct Fixture {
    pub a: i64,
    pub b: i64,
    pub silver: i64,
    /// A sell 60 on 2026-12-10, 35 delivered.
    pub a_sell_dated: i64,
    /// A sell 35 on 2026-12-15, nothing delivered.
    pub a_sell_later: i64,
    /// A sell 5 with no promised date.
    pub a_sell_no_date: i64,
    /// The FR-56 short-closed trade (7 booked, 6.8 delivered), when seeded.
    pub short: Option<i64>,
}

/// Whether [`seed`] adds the short-closed trade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Short {
    With,
    Without,
}

/// One trade to insert.
pub struct NewTrade<'a> {
    pub party: i64,
    pub side: &'a str,
    pub commodity: i64,
    pub qty: i64,
    pub promised: Option<&'a str>,
}

/// `commodity.id` of `code` (0001 seeds it).
pub async fn commodity(pool: &PgPool, code: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM commodity WHERE code = $1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A `party` row under a new legal entity.
pub async fn party(pool: &PgPool, code: &str) -> i64 {
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind(code)
            .bind("27AAAAA0000A1Z5")
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $1, $2) RETURNING id",
    )
    .bind(code)
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Serials and refs unique within the process.
fn next_serial() -> i32 {
    static NEXT: AtomicI32 = AtomicI32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Inserts `t` as a regular, unvoided UI trade; returns its id.
pub async fn trade(pool: &PgPool, t: NewTrade<'_>) -> i64 {
    let serial = next_serial();
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, promised_date, price_state, serial, ref, source, trade_day) \
         VALUES ($1, 'regular', 'FIXED_MCX', $2, $3, $4, '{}'::jsonb, $5::date, 'OPEN_UNPRICED', \
         $6, $7, 'ui', date '2026-12-05') RETURNING id",
    )
    .bind(t.side)
    .bind(t.party)
    .bind(t.commodity)
    .bind(t.qty)
    .bind(t.promised)
    .bind(serial)
    .bind(format!("U331-{serial}"))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A receipt, one bar of `weight` and an allocation of it to `trade` in `state`
/// (`RELEASED` or `RECEIVED`), in one admin transaction.
pub async fn deliver(c: &mut PgConnection, trade: i64, weight: i64, state: &str) {
    let seq = next_serial();
    sqlx::raw_sql(sqlx::AssertSqlSafe("BEGIN"))
        .execute(&mut *c)
        .await
        .unwrap();
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
         SELECT commodity_id, 'U331', $2, $3, $4, 'U331', counterparty_id FROM trade \
         WHERE id = $1 RETURNING id",
    )
    .bind(trade)
    .bind(seq)
    .bind(weight)
    .bind(receipt)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, $3, date '2026-12-05')",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe("COMMIT"))
        .execute(&mut *c)
        .await
        .unwrap();
}

/// The CR-034 settle stamp on `c` (a `toolaah_app` session); returns rows affected.
pub async fn stamp(c: &mut PgConnection, trade: i64, short_qty: i64) -> u64 {
    sqlx::query(STAMP_SQL)
        .bind(trade)
        .bind(short_qty)
        .execute(&mut *c)
        .await
        .unwrap()
        .rows_affected()
}

/// The FR-56 short trade of the fixture, 7 booked and 6.8 delivered, not yet stamped.
pub async fn short_trade(admin: &PgPool, c: &mut PgConnection, a: i64, silver: i64) -> i64 {
    let id = trade(
        admin,
        NewTrade {
            party: a,
            side: "sell",
            commodity: silver,
            qty: 7 * KG,
            promised: Some("2026-12-10"),
        },
    )
    .await;
    deliver(c, id, 4 * KG, "RELEASED").await;
    deliver(c, id, 28 * KG / 10, "RECEIVED").await;
    id
}

/// Seeds the fixture; with [`Short::With`] the short trade is stamped through `app` (a
/// `toolaah_app` session).
pub async fn seed(admin: &PgPool, app: &mut PgConnection, short: Short) -> Fixture {
    let a = party(admin, "A").await;
    let b = party(admin, "B").await;
    let silver = commodity(admin, "silver").await;
    let mut c = admin.acquire().await.unwrap();
    let t = |party, side, qty, promised| NewTrade {
        party,
        side,
        commodity: silver,
        qty,
        promised,
    };
    let a_sell_dated = trade(admin, t(a, "sell", 60 * KG, Some("2026-12-10"))).await;
    deliver(&mut c, a_sell_dated, 20 * KG, "RELEASED").await;
    deliver(&mut c, a_sell_dated, 15 * KG, "RECEIVED").await;
    let a_sell_later = trade(admin, t(a, "sell", 35 * KG, Some("2026-12-15"))).await;
    let a_sell_no_date = trade(admin, t(a, "sell", 5 * KG, None)).await;
    trade(admin, t(a, "buy", 10 * KG, Some("2026-12-11"))).await;
    trade(admin, t(a, "buy", 20 * KG, Some("2026-12-20"))).await;
    let b_sell = trade(admin, t(b, "sell", 50 * KG, Some("2026-12-12"))).await;
    deliver(&mut c, b_sell, 10 * KG, "RELEASED").await;
    trade(admin, t(b, "buy", 15 * KG, Some("2026-12-10"))).await;
    let short = match short {
        Short::With => {
            let id = short_trade(admin, &mut c, a, silver).await;
            assert_eq!(stamp(app, id, 2 * KG / 10).await, 1, "CR-034 stamp");
            Some(id)
        }
        Short::Without => None,
    };
    Fixture {
        a,
        b,
        silver,
        a_sell_dated,
        a_sell_later,
        a_sell_no_date,
        short,
    }
}
