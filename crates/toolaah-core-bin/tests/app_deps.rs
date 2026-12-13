#![cfg(feature = "postgres")]
//! CR-125 (D-605): the prod `DepPorts` builder in `deps_prod` (04-lld/02-w2-core-bin §1 steps 6
//! and 7). The settings (M04 over `PgSettingRows`) and outbox (M21 over `PgOutboxStore`) halves are
//! built on a `full_db` schema with the `SeqLedger` double injected through `prod_deps_with`;
//! `prod_deps` itself exits 4 naming the missing M02 ledger. A `deps: None` start on a `MockDb`
//! connector exits 4 naming the missing `PgDb`. Without `TOOLAAH_TEST_DB_URL` the DB tests print
//! `SKIP db` and return.

mod common;

use std::sync::Arc;

use common::*;
use serde_json::Value;
use toolaah_clock::{Clock, UtcTime};
use toolaah_core_bin::app;
use toolaah_core_bin::deps_prod::{PgSettingRows, prod_deps, prod_deps_with};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;
use toolaah_settings::settings_store::SettingRows;
use toolaah_types::Version;

/// Held by each DB test: parallel `full_db` migrations on one database race on shared catalog rows
/// ("tuple concurrently updated").
static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A `PgDb` on `db`'s schema, timed on `clock`.
fn pg(db: &TestDb, clock: Arc<dyn Clock>) -> Arc<PgDb> {
    Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock).unwrap())
}

/// Seeds `setting` rows `(key, ver, value)` stamped at `set_at` microseconds.
async fn seed(db: &TestDb, rows: &[(&str, i32, &str)], set_at: i64) {
    let mut c = db.connect().await;
    for (key, ver, value) in rows {
        sqlx::query(
            "INSERT INTO setting (key, ver, value, set_by, set_at) \
             VALUES ($1, $2, $3::jsonb, 'ui', timestamptz 'epoch' + $4 * interval '1 microsecond')",
        )
        .bind(*key)
        .bind(*ver)
        .bind(*value)
        .bind(set_at)
        .execute(&mut c)
        .await
        .unwrap();
    }
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[tokio::test]
async fn settings_load_latest_and_set_adds_a_version_row() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr125_settings").await else {
        return;
    };
    let clock = clock();
    let set_at = 1_800_000_000_123_456;
    seed(
        &db,
        &[
            ("cr125.a", 1, r#""old""#),
            ("cr125.a", 2, r#"{"n": 2}"#),
            ("cr125.b", 1, "7"),
        ],
        set_at,
    )
    .await;
    let pg = pg(&db, clock.clone());

    let mut latest: Vec<_> = PgSettingRows::new(&pg)
        .latest_all()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.key.starts_with("cr125."))
        .collect();
    latest.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(latest.len(), 2, "one row per key");
    assert_eq!(
        (latest[0].key.as_str(), latest[0].ver),
        ("cr125.a", Version::new(2))
    );
    assert_eq!(json(&latest[0].value), json(r#"{"n": 2}"#));
    assert_eq!(latest[0].set_by, "ui");
    assert_eq!(latest[0].set_at, UtcTime::from_unix_micros(set_at));
    assert_eq!(
        (latest[1].key.as_str(), latest[1].ver),
        ("cr125.b", Version::new(1))
    );
    assert_eq!(json(&latest[1].value), json("7"));

    let deps = prod_deps_with(&pg, clock.clone(), Arc::new(SeqLedger::default()))
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let got = deps.settings.get("cr125.a").unwrap();
    assert_eq!(got.version, Version::new(2));
    assert_eq!(json(&got.value), json(r#"{"n": 2}"#));

    let set = deps
        .settings
        .set(
            &WriteCtx::new(Source::Ui, "ui"),
            "cr125.a",
            Version::new(2),
            r#"{"n": 3}"#.into(),
        )
        .await
        .unwrap();
    assert_eq!(set.version, Version::new(3));
    let mut c = db.connect().await;
    let (ver, value, set_by): (i32, String, String) = sqlx::query_as(
        "SELECT ver, value::text, set_by FROM setting WHERE key = 'cr125.a' ORDER BY ver DESC LIMIT 1",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!((ver, set_by.as_str()), (3, "ui"));
    assert_eq!(json(&value), json(r#"{"n": 3}"#));
    let (rows,): (i64,) = sqlx::query_as("SELECT count(*) FROM setting WHERE key = 'cr125.a'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(rows, 3, "set adds a row and updates none");
    let now = PgSettingRows::new(&pg)
        .latest_all()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.key == "cr125.a")
        .unwrap();
    assert_eq!(now.set_at, clock.now_utc(), "set_at to the microsecond");

    let stale = deps
        .settings
        .set(
            &WriteCtx::new(Source::Ui, "ui"),
            "cr125.a",
            Version::new(2),
            "1".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::VersionStale);
    db.drop_schema().await;
}

#[tokio::test]
async fn outbox_enqueues_a_row_in_a_pg_tx() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr125_outbox").await else {
        return;
    };
    let clock = clock();
    let pg = pg(&db, clock.clone());
    let deps = prod_deps_with(&pg, clock, Arc::new(SeqLedger::default()))
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let mut tx = pg.tx().await.unwrap();
    let id = deps
        .outbox
        .enqueue(&mut tx, OutboxKind::Render, r#"{"doc": 41}"#.into())
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut c = db.connect().await;
    let (kind, payload): (String, String) =
        sqlx::query_as("SELECT kind, payload::text FROM outbox WHERE id = $1")
            .bind(id.get())
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(kind, "render");
    assert_eq!(json(&payload), json(r#"{"doc": 41}"#));
    db.drop_schema().await;
}

#[tokio::test]
async fn prod_deps_exits_4_naming_the_m02_ledger() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr125_ledger").await else {
        return;
    };
    let clock = clock();
    let pg = pg(&db, clock.clone());
    let Err(e) = prod_deps(&pg, clock).await else {
        panic!("prod_deps built a ledger");
    };
    assert_eq!(e.exit_code(), 4);
    let msg = e.to_string();
    assert!(msg.contains("ledger (M02)"), "{msg}");
    assert!(msg.contains("toolaah-ledger"), "{msg}");
    assert!(msg.contains("settings (M04)"), "{msg}");
    db.drop_schema().await;
}

#[tokio::test]
async fn start_without_deps_or_pgdb_exits_4_naming_pgdb() {
    let mut st = startup(clock(), FakeConnector::ok(FakeMon::healthy()), |_, _| {});
    st.deps = None;
    let Err(e) = app::start(st).await else {
        panic!("started without deps");
    };
    assert_eq!(e.exit_code(), 4);
    let msg = e.to_string();
    assert!(msg.contains("PgDb"), "{msg}");
    assert!(!msg.contains("none is wired on this base"), "{msg}");
}
