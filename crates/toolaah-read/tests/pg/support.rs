//! Test database and seeds for the CR-056 and CR-062 suites. The `test_db` shape follows
//! `crates/toolaah-delivery/tests/delivery_net/pg/support.rs`.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
pub mod require_pg;

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::{Clock, IstDate, Mono, UtcTime};
use toolaah_read::pending_delivery::{Entry, GroupRow, ReportAudit};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// A fresh schema with every migration applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    opts: PgConnectOptions,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// Another pool on this schema with at most `max` connections.
    pub async fn pool(&self, max: u32) -> PgPool {
        PgPoolOptions::new()
            .max_connections(max)
            .connect_with(self.opts.clone())
            .await
            .unwrap()
    }

    /// A plain connection on this schema, outside any pool.
    pub async fn conn(&self) -> PgConnection {
        PgConnection::connect_with(&self.opts).await.unwrap()
    }

    /// Closes the pool and drops the schema.
    pub async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.base).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr_056_{name}_{pid}`, then every
/// `contracts/sql/*.sql` in name order (0207 creates `dest_jid`); `None` (after printing `SKIP pg`)
/// when the variable is unset or empty. The URL's role must be able to apply the migrations, i.e.
/// the owner / superuser.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr_056_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut lock = PgConnection::connect_with(&base).await.unwrap();
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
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
            sqlx::raw_sql(APPLY_LOCK).execute(&mut lock).await.unwrap();
        }
        let applied = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut c).await;
        if roles {
            sqlx::raw_sql(APPLY_UNLOCK)
                .execute(&mut lock)
                .await
                .unwrap();
        }
        if let Err(e) = applied {
            panic!(
                "apply {}: {e} (TOOLAAH_TEST_DB_URL must name the migration owner role)",
                f.display()
            );
        }
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb {
        pool,
        opts,
        base,
        schema,
    })
}

/// `commodity.id` of `code` (0001 seeds silver and gold).
pub async fn commodity(pool: &PgPool, code: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM commodity WHERE code = $1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A `party` row under a new legal entity.
pub async fn seed_party(pool: &PgPool, code: &str) -> i64 {
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind(code)
            .bind("27AAAAA0000A1Z5")
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(code)
    .bind(code)
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// One trade to insert.
pub struct NewTrade<'a> {
    pub party: i64,
    pub side: &'a str,
    pub trade_type: &'a str,
    pub commodity: i64,
    pub qty: i64,
    pub promised: Option<&'a str>,
    pub serial: i32,
    pub reference: &'a str,
    pub void: bool,
}

/// Inserts `t`; returns its id.
pub async fn seed_trade(pool: &PgPool, t: NewTrade<'_>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, promised_date, price_state, serial, ref, source, trade_day, void) \
         VALUES ($1, $2, 'FIXED_MCX', $3, $4, $5, '{}'::jsonb, $6::date, 'OPEN_UNPRICED', $7, $8, \
         'ui', date '2026-12-05', $9) RETURNING id",
    )
    .bind(t.side)
    .bind(t.trade_type)
    .bind(t.party)
    .bind(t.commodity)
    .bind(t.qty)
    .bind(t.promised)
    .bind(t.serial)
    .bind(t.reference)
    .bind(t.void)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A receipt, one bar of `weight` (brand `B`, the trade's party as supplier, 0007) and a `RELEASED`
/// allocation of it to `trade` (delivered).
pub async fn seed_delivery(pool: &PgPool, trade: i64, commodity: i64, weight: i64) {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
         SELECT $1, 'L1', 1, $2, $3, 'B', counterparty_id FROM trade WHERE id = $4 RETURNING id",
    )
    .bind(commodity)
    .bind(weight)
    .bind(receipt)
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, 'RELEASED', date '2026-12-05')",
    )
    .bind(bar)
    .bind(trade)
    .execute(pool)
    .await
    .unwrap();
}

/// A DO final delivery: a receipt, one bar of `weight` (lot `D{trade}`, as in [`seed_delivery`]) and a `RELEASED` peti
/// allocation of it to `trade`, stamped with `package_qty` 300000 and `do_id` (0211, 0215), so the
/// trade can join a net of that DO (`trg_dnt_member`).
pub async fn seed_do_delivery(pool: &PgPool, trade: i64, commodity: i64, weight: i64, do_id: i64) {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
         SELECT $1, 'D' || $2::bigint, 1, $3, $4, 'B', counterparty_id FROM trade WHERE id = $2 \
         RETURNING id",
    )
    .bind(commodity)
    .bind(trade)
    .bind(weight)
    .bind(receipt)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date, package_qty, do_id) \
         VALUES ($1, $2, 'RELEASED', date '2026-12-05', 300000, $3)",
    )
    .bind(bar)
    .bind(trade)
    .bind(do_id)
    .execute(pool)
    .await
    .unwrap();
}

/// One `delivery_net_trade` row to insert.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub trade: i64,
    pub w_e4: i64,
    pub d_e4: i64,
    pub resid_e4: i64,
}

/// Inserts a sell net of `do_id` for `party` / `commodity` and its `members` (one peti each) in one
/// transaction, as U2.62 does: the starting status follows the sign of `net_e4` (`trg_dn_insert`),
/// the parent's `w_e4`, `petis` and `net_e4` are the members' sums (`trg_dn_sums` at COMMIT), and
/// every member already has a RELEASED allocation stamped with `do_id` ([`seed_do_delivery`],
/// `trg_dnt_member`). No trigger is disabled. Returns the net id.
pub async fn seed_net(
    pool: &PgPool,
    do_id: i64,
    party: i64,
    commodity: i64,
    members: &[Member],
) -> i64 {
    let net_e4: i64 = members.iter().map(|m| m.d_e4).sum();
    let w_e4: i64 = members.iter().map(|m| m.w_e4).sum();
    let petis = i32::try_from(members.len()).unwrap();
    let status = match net_e4 {
        0 => "NET_ZERO",
        n if n > 0 => "AWAIT_FIX",
        _ => "AWAIT_PICK",
    };
    let mut tx = pool.begin().await.unwrap();
    let net: i64 = sqlx::query_scalar(
        "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
         VALUES ($1, $2, 'sell', $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(do_id)
    .bind(party)
    .bind(commodity)
    .bind(net_e4)
    .bind(petis)
    .bind(w_e4)
    .bind(status)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for m in members {
        sqlx::query(
            "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
             VALUES ($1, $2, 1, $3, $4, $5)",
        )
        .bind(net)
        .bind(m.trade)
        .bind(m.w_e4)
        .bind(m.d_e4)
        .bind(m.resid_e4)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    net
}

/// An OPEN `carry_settle` ask on `trade` (0210): the FR-56 awaiting-decision flag.
pub async fn seed_carry_settle(pool: &PgPool, trade: i64) {
    sqlx::query(
        "INSERT INTO ask (q_no, kind, chat_jid, payload, state) \
         VALUES ($1, 'carry_settle', $2, jsonb_build_object('trade_id', $3::bigint), 'OPEN')",
    )
    .bind("Q-1")
    .bind("120363000000000001@g.us")
    .bind(trade)
    .execute(pool)
    .await
    .unwrap();
}

/// The seeded parties and commodities.
#[derive(Clone, Copy, Debug)]
pub struct Seeded {
    pub a: i64,
    pub b: i64,
    pub silver: i64,
    pub gold: i64,
}

/// Open buy and sell trades across two parties and two commodities: party A buys silver for
/// 2026-12-10 (40000 of 100000 delivered) and 2026-12-12 (INCOMPLETE), sells gold with no
/// promised date and an OPEN carry_settle ask; party B buys gold for 2026-12-11 and has a void
/// silver buy that the report must not count.
pub async fn seed_report(pool: &PgPool) -> Seeded {
    let a = seed_party(pool, "A").await;
    let b = seed_party(pool, "B").await;
    let silver = commodity(pool, "silver").await;
    let gold = commodity(pool, "gold").await;
    let t1 = seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "buy",
            trade_type: "regular",
            commodity: silver,
            qty: 100_000,
            promised: Some("2026-12-10"),
            serial: 1,
            reference: "T-1",
            void: false,
        },
    )
    .await;
    seed_delivery(pool, t1, silver, 40_000).await;
    seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "buy",
            trade_type: "INCOMPLETE",
            commodity: silver,
            qty: 50_000,
            promised: Some("2026-12-12"),
            serial: 2,
            reference: "T-2",
            void: false,
        },
    )
    .await;
    let t3 = seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "sell",
            trade_type: "regular",
            commodity: gold,
            qty: 30_000,
            promised: None,
            serial: 1,
            reference: "T-3",
            void: false,
        },
    )
    .await;
    seed_carry_settle(pool, t3).await;
    seed_trade(
        pool,
        NewTrade {
            party: b,
            side: "buy",
            trade_type: "regular",
            commodity: gold,
            qty: 20_000,
            promised: Some("2026-12-11"),
            serial: 1,
            reference: "T-4",
            void: false,
        },
    )
    .await;
    seed_trade(
        pool,
        NewTrade {
            party: b,
            side: "buy",
            trade_type: "regular",
            commodity: silver,
            qty: 70_000,
            promised: Some("2026-12-10"),
            serial: 3,
            reference: "T-5",
            void: true,
        },
    )
    .await;
    Seeded { a, b, silver, gold }
}

/// `[booked, delivered, pending, incomplete_qty]`.
pub type Sums = [i64; 4];

/// One expected row; `g` is `(g_party, g_date, g_commodity)`.
pub fn row(
    g: (bool, bool, bool),
    party_id: Option<i64>,
    side: &str,
    commodity_id: Option<i64>,
    promised_date: Option<&str>,
    sums: Sums,
    short_awaiting_decision: bool,
) -> GroupRow {
    GroupRow {
        g_party: g.0,
        g_date: g.1,
        g_commodity: g.2,
        party_id,
        side: side.to_owned(),
        commodity_id,
        promised_date: promised_date.map(str::to_owned),
        booked: sums[0],
        delivered: sums[1],
        netted: 0,
        pending: sums[2],
        incomplete_qty: sums[3],
        short_awaiting_decision,
    }
}

/// `ReportAudit` that records every `(entry, code_num)`.
#[derive(Clone, Default)]
pub struct Audits(pub Arc<Mutex<Vec<(Entry, u16)>>>);

impl ReportAudit for Audits {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.0.lock().unwrap().push((entry, code_num));
    }
}

/// A `Clock` stopped at one instant (CR-224 desk business day); monotonic stays at zero, so a sleep
/// to a later deadline never completes.
#[derive(Clone, Copy, Debug)]
pub struct FixedClock(pub UtcTime);

impl FixedClock {
    /// The clock at `secs` seconds after the Unix epoch.
    pub fn at_unix_secs(secs: i64) -> FixedClock {
        FixedClock(UtcTime::from_unix_micros(secs * 1_000_000))
    }
}

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        self.0
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.0)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(std::time::Duration::ZERO)
    }

    fn sleep_until(
        &self,
        deadline: Mono,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>> {
        if deadline.as_duration().is_zero() {
            Box::pin(std::future::ready(()))
        } else {
            Box::pin(std::future::pending())
        }
    }
}
