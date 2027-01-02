//! CR-142 `wire/read_metrics.rs`: the `Read` slot (`ReadViews` over `PgReadStore` and
//! `StatusProvider<PgStatusStore>`) and the `Metrics` slot (`pg_metrics`) from the `Deps` Postgres
//! handle; neither is set without one, and wiring opens no connection.
//!
//! The DB cases start the app through the real `PgConnector` with only `Settings` mocked (as
//! `db_app` in `tests/wire_read.rs`), so the read routes answer from the wired `Read`. They are
//! `#[ignore]`d (ADR-041) and print `SKIP db` without `TOOLAAH_TEST_DB_URL`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use common::*;
use serde_json::Value;
use toolaah_core_bin::app::{PgConnector, Startup};
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;

fn builder(db: Arc<dyn Db>) -> StateBuilder {
    StateBuilder::new(clock(), db, Arc::new(FakeMon::healthy()))
}

/// No Postgres handle: both slots stay unset, and `MockDb` (no expectations) sees no call.
#[test]
fn no_pg_leaves_read_and_metrics_unset() {
    let dp = deps_ports();
    let deps = Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    };
    let mut b = builder(Arc::new(MockDb::new()));
    wire::read_metrics::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(state.ports.read.is_none(), "Read without pg");
    assert!(state.ports.metrics.is_none(), "Metrics without pg");
}

/// A lazy `PgDb` on an unreachable URL: both slots set, a prod build no longer names them unset,
/// and no pool has opened a connection.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn pg_sets_read_and_metrics_with_no_io() {
    use toolaah_core_bin::app;
    use toolaah_db::db::{DbConfig, PgDb};

    let clock = clock();
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock.clone(),
        )
        .unwrap(),
    );
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg.clone()),
        units: None,
    };

    let mut b = builder(pg.clone());
    wire::read_metrics::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(
        state.ports.read.is_some(),
        "Read: ReadViews over PgReadStore"
    );
    assert!(state.ports.metrics.is_some(), "Metrics: pg_metrics");

    let mut b = builder(pg.clone());
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    if let Err(err) = b.build(Mode::Prod) {
        let err = err.to_string();
        assert!(!err.contains("Read (unset)"), "{err}");
        assert!(!err.contains("Metrics (unset)"), "{err}");
    }

    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

/// The `contracts/sql` tables the read views and `metric_rss` need; 0209 (`closed_short`, read by
/// the CR-224 `delivery_ready` item) reads `ask` from 0005.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0005_ask.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0209_trade_delivery_closed_short.sql",
];

/// The read views and 0232 (`sheet_old_excess_note`, read by the CR-224 `stock_import` item); their
/// `grant` lines name roles only sql/0014 creates, so they are left out.
const VIEWS: &[&str] = &[
    "0100_read_views.sql",
    "0105_v_trade_position.sql",
    "0232_sheet_import.sql",
];

async fn apply_views(db: &TestDb) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut c = db.connect().await;
    for f in VIEWS {
        let sql: String = std::fs::read_to_string(dir.join(f))
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().starts_with("grant "))
            .map(|l| format!("{l}\n"))
            .collect();
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
}

/// A strict `MockSettings` that answers only `features.sheet`, NOT_FOUND as the unset default (the
/// outbox worker reads it, CR-212); any other key has no expectation and panics.
fn sheet_unset_settings() -> MockSettings {
    let mut s = MockSettings::new();
    s.expect_get()
        .withf(|key| key == "features.sheet")
        .returning(|_| Err(Error::new(ErrorCode::NotFound, "setting key not found")));
    s
}

/// The app on a fresh schema through the real `PgConnector`, with the registry's wiring and only
/// `Settings` mocked. `None` without a test database.
async fn db_app(name: &str) -> Option<(TestApp, TestDb)> {
    let db = test_db(name, SQL).await?;
    apply_views(&db).await;
    let scoped = scoped_url(&db.schema);
    let mut config = config();
    config.db_url = scoped.clone();
    config.mon_url = scoped;
    config.standbys_needed = 0;
    let clock = clock();
    let st = Startup {
        mode: Mode::Test,
        clock: clock.clone(),
        config,
        connector: Arc::new(PgConnector::new(clock)),
        deps: Some(deps_ports()),
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &Deps| {
            b.set_settings(Arc::new(sheet_unset_settings()));
            b.mark_mock("Settings");
        })),
    };
    Some((spawn_app(st).await, db))
}

/// One party (legal entity + party) and one open trade `T-7` of 12 500 on it; (party, trade).
async fn seed(db: &TestDb) -> (i64, i64) {
    let mut c = db.connect().await;
    let party: i64 = sqlx::query_scalar(
        "WITH le AS (INSERT INTO legal_entity (name, gstin) \
         VALUES ('Party M1', '24BBBBB0000B1Z5') RETURNING id) \
         INSERT INTO party (code, display_name, legal_entity_id) \
         SELECT 'M1', 'Party M1', id FROM le RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    let trade: i64 = sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         gst_incl_price_paise, tax_profile, price_state, serial, ref, void, source, trade_day) \
         VALUES ('buy', 'DELIVERY', 'OUTRIGHT', $1, (SELECT min(id) FROM commodity), 12500, \
         700000, '{}', 'OPEN_PRICED', 7, 'T-7', false, 'ui', '2026-11-02'::date) RETURNING id",
    )
    .bind(party)
    .fetch_one(&mut c)
    .await
    .unwrap();
    (party, trade)
}

/// The `items` of a 200 page at `path`; panics on any other answer or an empty page.
async fn items(app: &TestApp, path: &str) -> Vec<Value> {
    let (status, body) = get(app.addr, path).await;
    assert_eq!(status, 200, "{path}: {body}");
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let items = v["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{path}: no items array: {body}"))
        .clone();
    assert!(!items.is_empty(), "{path}: empty page: {body}");
    items
}

/// `/v1/dashboard`, `/v1/status` and `/v1/pending` answer from the seeded rows through the wired
/// `Read`; `limit=201` on each is 422 with `code_num` 1001.
#[tokio::test]
#[ignore = "ADR-041: needs TOOLAAH_TEST_DB_URL"]
async fn read_routes_answer_from_db() {
    let Some((app, db)) = db_app("cr142_read").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let (party, trade) = seed(&db).await;

    let dash = items(&app, "/v1/dashboard").await;
    assert_eq!(dash.len(), 1, "{dash:?}");
    assert_eq!(dash[0]["counterparty_id"].as_i64(), Some(party));
    assert_eq!(dash[0]["period"], "2026-11");
    assert_eq!(dash[0]["net_qty"], 12_500);

    let status = items(&app, "/v1/status").await;
    let row = status
        .iter()
        .find(|i| i["trade_id"].as_i64() == Some(trade))
        .unwrap_or_else(|| panic!("trade {trade} not in /status: {status:?}"));
    assert_eq!(row["ref"], "T-7");
    assert_eq!(row["pending"], 12_500);

    let pending = items(&app, "/v1/pending").await;
    let row = pending
        .iter()
        .find(|i| i["trade_id"].as_i64() == Some(trade))
        .unwrap_or_else(|| panic!("trade {trade} not in /pending: {pending:?}"));
    assert_eq!(row["ref"], "T-7");
    assert_eq!(row["counterparty_id"].as_i64(), Some(party));

    for path in ["/v1/dashboard", "/v1/status", "/v1/pending"] {
        let (status, body) = get(app.addr, &format!("{path}?limit=201")).await;
        assert_eq!(status, 422, "{path} limit 201: {body}");
        let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        assert_eq!(v["code_num"].as_u64(), Some(1001), "{path}: {body}");
    }
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

/// One `rss` call through the wired `Metrics` is `Ok` and lands as a `metric_rss` row.
#[tokio::test]
#[ignore = "ADR-041: needs TOOLAAH_TEST_DB_URL"]
async fn metrics_rss_writes_a_row() {
    let Some((app, db)) = db_app("cr142_metrics").await else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return;
    };
    let metrics = app
        .state
        .ports
        .metrics
        .clone()
        .expect("Metrics wired from the Postgres handle");
    metrics.rss("core".to_owned(), 734_003_200).await.unwrap();

    let mut c = db.connect().await;
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT process, rss_bytes FROM metric_rss")
        .fetch_all(&mut c)
        .await
        .unwrap();
    assert_eq!(rows, vec![("core".to_owned(), 734_003_200)]);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}
