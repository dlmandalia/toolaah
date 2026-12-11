//! Per-test Postgres database for the CR-090 holdout tests: a fresh
//! database with every `contracts/sql/*.sql` applied, seed helpers for
//! trades with delivered bars, and an app connection as `toolaah_app`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use sqlx::postgres::{PgConnectOptions, PgConnection, PgDatabaseError, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Row};

pub const URL_ENV: &str = "TOOLAAH_TEST_PG_URL";
pub const URL_ENV_FALLBACK: &str = "TOOLAAH_TEST_DB_URL";
/// The trigger name fixed by spec Requirement 2.
pub const TRIGGER: &str = "trg_trade_short_over_stamp";
/// The message fixed by spec Requirement 4.
pub const MESSAGE: &str = "toolaah:short_over_stamp";

static SEQ: AtomicU64 = AtomicU64::new(0);

pub fn url() -> String {
    for key in [URL_ENV, URL_ENV_FALLBACK] {
        if let Ok(u) = std::env::var(key)
            && !u.trim().is_empty()
        {
            return u;
        }
    }
    panic!(
        "{URL_ENV} is not set: CR-090 holdout tests need a PostgreSQL 16 cluster and a \
         superuser URL (they fail rather than skip)"
    )
}

// ---------------------------------------------------------------- migration files

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// `contracts/sql`. `TOOLAAH_CR090_SQL_DIR` points the holdout at another
/// copy of the migrations (used only for the holdout writer's own red/green
/// self-check; the gate leaves it unset).
pub fn sql_dir() -> PathBuf {
    match std::env::var_os("TOOLAAH_CR090_SQL_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => repo_root().join("contracts").join("sql"),
    }
}

/// Every `contracts/sql/*.sql`, sorted by file name (the harness order).
pub fn migrations() -> Vec<(String, String)> {
    let dir = sql_dir();
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let text =
                std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
            (name, text)
        })
        .collect();
    out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    assert!(!out.is_empty(), "no migrations under {}", dir.display());
    out
}

/// SQL text with `--` comments removed (line comments only).
pub fn code_only(text: &str) -> String {
    text.lines()
        .map(|l| match l.find("--") {
            Some(i) => &l[..i],
            None => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The one migration whose code (not comments) names the CR-090 trigger.
pub fn guard_file() -> (String, String) {
    let hits: Vec<(String, String)> = migrations()
        .into_iter()
        .filter(|(_, text)| code_only(text).contains(TRIGGER))
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "exactly one contracts/sql migration must define {TRIGGER}; found {:?}",
        hits.iter().map(|h| &h.0).collect::<Vec<_>>()
    );
    hits.into_iter().next().unwrap()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    All,
    /// Every migration except the CR-090 guard file (for before/after checks).
    AllButGuard,
}

// ---------------------------------------------------------------- template

/// One migrated template database per `Apply` per test process. Every test
/// clones it (`CREATE DATABASE ... TEMPLATE`), so migrations run once, not
/// once per test. The template has no open connection after it is built.
static TEMPLATES: tokio::sync::Mutex<[Option<String>; 2]> =
    tokio::sync::Mutex::const_new([None, None]);

/// Creates database `db_name` as a clone of the migrated template for `apply`.
/// The clone runs under the template lock, so no two copies race.
async fn clone_template(base: &PgPool, base_opts: &PgConnectOptions, apply: Apply, db_name: &str) {
    let slot = match apply {
        Apply::All => 0,
        Apply::AllButGuard => 1,
    };
    let mut held = TEMPLATES.lock().await;
    if held[slot].is_none() {
        held[slot] = Some(build_template(base, base_opts, apply, slot).await);
    }
    let tpl = held[slot].clone().unwrap();
    sqlx::query(AssertSqlSafe(format!(
        "create database {db_name} template {tpl}"
    )))
    .execute(base)
    .await
    .unwrap_or_else(|e| panic!("create database {db_name} from {tpl}: {e}"));
}

async fn build_template(
    base: &PgPool,
    base_opts: &PgConnectOptions,
    apply: Apply,
    slot: usize,
) -> String {
    let salt = RandomState::new().hash_one(SEQ.load(Ordering::Relaxed));
    let name = format!(
        "cr090_tpl{slot}_{}_{}",
        std::process::id(),
        salt % 1_000_000_000
    );
    sqlx::query(AssertSqlSafe(format!("create database {name}")))
        .execute(base)
        .await
        .unwrap_or_else(|e| panic!("create database {name}: {e}"));
    let guard = match apply {
        Apply::All => None,
        Apply::AllButGuard => Some(guard_file().0),
    };
    {
        let mut conn = base_opts
            .clone()
            .database(&name)
            .connect()
            .await
            .unwrap_or_else(|e| panic!("connect {name}: {e}"));
        for (file, text) in migrations() {
            if guard.as_deref() == Some(file.as_str()) {
                continue;
            }
            sqlx::raw_sql(AssertSqlSafe(text))
                .execute(&mut conn)
                .await
                .unwrap_or_else(|e| panic!("apply {file} on {name}: {e}"));
        }
        let _ = sqlx::Connection::close(conn).await;
    }
    name
}

// ---------------------------------------------------------------- database

pub struct Db {
    base: PgPool,
    /// Superuser pool on the fresh database.
    pub admin: PgPool,
    pub opts: PgConnectOptions,
    pub name: String,
    party: i64,
    commodity: i64,
}

/// SQLSTATE, message and DETAIL of a database error.
#[derive(Debug, Clone)]
pub struct PgErr {
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

pub fn pg_err(e: &sqlx::Error) -> PgErr {
    let Some(db) = e.as_database_error() else {
        panic!("expected a database error, got {e:?}");
    };
    PgErr {
        code: db.code().map(|c| c.into_owned()).unwrap_or_default(),
        message: db.message().to_string(),
        detail: db
            .try_downcast_ref::<PgDatabaseError>()
            .and_then(|p| p.detail().map(str::to_string)),
    }
}

/// Asserts `res` is the CR-090 rejection: P0001 with message `toolaah:short_over_stamp`.
pub fn assert_over_stamp<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, what: &str) -> PgErr {
    let e = match res {
        Ok(v) => panic!("{what}: over-stamp must be rejected; the statement returned Ok({v:?})"),
        Err(e) => e,
    };
    let pe = pg_err(&e);
    assert_eq!(pe.code, "P0001", "{what}: SQLSTATE, got {pe:?}");
    assert_eq!(pe.message, MESSAGE, "{what}: message, got {pe:?}");
    pe
}

/// One `trade` row as the tests read it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeRow {
    pub stamped: bool,
    pub short_closed_qty: i64,
    pub version: i32,
    pub qty: i64,
}

/// One `trade_delivery_v` row (the FR-17 terms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRow {
    pub delivered_qty: i64,
    pub pending: i64,
    pub short_closed_qty: i64,
    pub closed_short: bool,
    pub status: String,
}

impl Db {
    pub async fn new(tag: &str, apply: Apply) -> Db {
        let url = url();
        let base_opts =
            PgConnectOptions::from_str(&url).unwrap_or_else(|e| panic!("parse {URL_ENV}: {e}"));
        let base = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(base_opts.clone())
            .await
            .unwrap_or_else(|e| panic!("connect {URL_ENV}: {e}"));
        let su: bool =
            sqlx::query_scalar("select rolsuper from pg_roles where rolname = current_user")
                .fetch_one(&base)
                .await
                .unwrap_or_else(|e| panic!("rolsuper: {e}"));
        assert!(
            su,
            "{URL_ENV} must name a superuser (applies migrations, SET ROLE)"
        );

        // Unique per run without the wall clock (clippy bans SystemTime::now).
        let salt = RandomState::new().hash_one(SEQ.load(Ordering::Relaxed));
        let name = format!(
            "cr090_{tag}_{}_{}_{}",
            std::process::id(),
            salt % 1_000_000,
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        clone_template(&base, &base_opts, apply, &name).await;

        let opts = base_opts.database(&name);
        let admin = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(opts.clone())
            .await
            .unwrap_or_else(|e| panic!("connect {name}: {e}"));

        let mut db = Db {
            base,
            admin,
            opts,
            name,
            party: 0,
            commodity: 0,
        };
        db.seed_party().await;
        db
    }

    pub async fn drop_db(self) {
        self.admin.close().await;
        let _ = sqlx::query(AssertSqlSafe(format!(
            "drop database if exists {} with (force)",
            self.name
        )))
        .execute(&self.base)
        .await;
        self.base.close().await;
    }

    /// Applies one SQL file's text again as the owner (superuser).
    pub async fn apply_text(&self, text: &str) -> Result<(), sqlx::Error> {
        let mut conn = self.admin.acquire().await?;
        sqlx::raw_sql(AssertSqlSafe(text.to_string()))
            .execute(&mut *conn)
            .await
            .map(|_| ())
    }

    async fn seed_party(&mut self) {
        let le: i64 = sqlx::query_scalar(
            "insert into legal_entity (name, gstin) values ('CR090 LE', '27AAAAA0000A1Z5') returning id",
        )
        .fetch_one(&self.admin)
        .await
        .unwrap_or_else(|e| panic!("seed legal_entity: {e}"));
        self.party = sqlx::query_scalar(
            "insert into party (code, display_name, legal_entity_id) values ('cr090', 'CR090 Party', $1) returning id",
        )
        .bind(le)
        .fetch_one(&self.admin)
        .await
        .unwrap_or_else(|e| panic!("seed party: {e}"));
        self.commodity = sqlx::query_scalar("select id from commodity where code = 'silver'")
            .fetch_one(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("silver commodity: {e}"));
    }

    /// A sell trade of `qty` (1e-4 kg), unstamped, not in any net.
    pub async fn trade(&self, qty: i64) -> i64 {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        sqlx::query_scalar(
            "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
                                tax_profile, price_state, serial, ref, source, trade_day) \
             values ('sell', 'normal', 'OUTRIGHT', $1, $2, $3, '{}'::jsonb, 'OPEN_PRICED', $4, $5, 'ui', current_date) \
             returning id",
        )
        .bind(self.party)
        .bind(self.commodity)
        .bind(qty)
        .bind(i32::try_from(n % 2_000_000_000).unwrap() + 1)
        .bind(format!("CR090-{n}"))
        .fetch_one(&self.admin)
        .await
        .unwrap_or_else(|e| panic!("seed trade qty {qty}: {e}"))
    }

    /// One bar of `weight` on its own receipt, allocated to `trade` in `state`.
    /// Returns the bar id.
    pub async fn bar(&self, trade: i64, weight: i64, state: &str) -> i64 {
        let mut conn = self.admin.acquire().await.unwrap();
        bar_on(&mut conn, self.commodity, self.party, trade, weight, state).await
    }

    /// Opens a connection to this database as `toolaah_app` (`SET ROLE`).
    pub async fn app(&self) -> PgConnection {
        let mut conn = self
            .opts
            .connect()
            .await
            .unwrap_or_else(|e| panic!("app connect: {e}"));
        sqlx::query("set role toolaah_app")
            .execute(&mut conn)
            .await
            .unwrap_or_else(|e| panic!("set role toolaah_app: {e}"));
        let who: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(who, "toolaah_app");
        conn
    }

    /// A superuser connection to this database (not pooled).
    pub async fn owner_conn(&self) -> PgConnection {
        self.opts
            .connect()
            .await
            .unwrap_or_else(|e| panic!("owner connect: {e}"))
    }

    pub fn commodity(&self) -> i64 {
        self.commodity
    }

    pub fn party(&self) -> i64 {
        self.party
    }

    pub async fn row(&self, trade: i64) -> TradeRow {
        let r = sqlx::query(
            "select closed_short_at is not null as stamped, short_closed_qty, version, qty \
             from trade where id = $1",
        )
        .bind(trade)
        .fetch_one(&self.admin)
        .await
        .unwrap_or_else(|e| panic!("read trade {trade}: {e}"));
        TradeRow {
            stamped: r.get("stamped"),
            short_closed_qty: r.get("short_closed_qty"),
            version: r.get("version"),
            qty: r.get("qty"),
        }
    }

    pub async fn delivery(&self, trade: i64) -> DeliveryRow {
        let r = sqlx::query(
            "select delivered_qty, pending, short_closed_qty, closed_short, status \
             from trade_delivery_v where trade_id = $1",
        )
        .bind(trade)
        .fetch_one(&self.admin)
        .await
        .unwrap_or_else(|e| panic!("read trade_delivery_v {trade}: {e}"));
        DeliveryRow {
            delivered_qty: r.get("delivered_qty"),
            pending: r.get("pending"),
            short_closed_qty: r.get("short_closed_qty"),
            closed_short: r.get("closed_short"),
            status: r.get("status"),
        }
    }
}

/// Seeds receipt -> bar -> allocation on `conn` (any role with the grants).
pub async fn bar_on(
    conn: &mut PgConnection,
    commodity: i64,
    party: i64,
    trade: i64,
    weight: i64,
    state: &str,
) -> i64 {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let receipt: i64 = sqlx::query_scalar(
        "insert into receipt (trade_id, received_at) values ($1, now()) returning id",
    )
    .bind(trade)
    .fetch_one(&mut *conn)
    .await
    .unwrap_or_else(|e| panic!("seed receipt for trade {trade}: {e}"));
    let bar: i64 = sqlx::query_scalar(
        "insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, supplier_party_id) \
         values ($1, $2, $3, $4, $5, $6, 'CR090', $7) returning id",
    )
    .bind(commodity)
    .bind(format!("L{trade}"))
    .bind(i32::try_from(n % 2_000_000_000).unwrap() + 1)
    .bind(format!("B{n}"))
    .bind(weight)
    .bind(receipt)
    .bind(party)
    .fetch_one(&mut *conn)
    .await
    .unwrap_or_else(|e| panic!("seed bar for trade {trade}: {e}"));
    sqlx::query(
        "insert into allocation (bar_id, trade_id, state, delivery_date) values ($1, $2, $3, current_date)",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .execute(&mut *conn)
    .await
    .unwrap_or_else(|e| panic!("seed allocation {state} for trade {trade}: {e}"));
    bar
}

/// The CR-034 settle stamp statement shape (spec Context), with binds.
pub const STAMP_SQL: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), \
     short_closed_qty = $2, version = version + 1 WHERE id = $1 AND closed_short_at IS NULL";

/// Runs the stamp on `conn` and returns the rows affected.
pub async fn stamp(conn: &mut PgConnection, trade: i64, qty: i64) -> Result<u64, sqlx::Error> {
    sqlx::query(STAMP_SQL)
        .bind(trade)
        .bind(qty)
        .execute(&mut *conn)
        .await
        .map(|r| r.rows_affected())
}
