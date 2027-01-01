#![cfg(feature = "postgres")]
//! CR-128 (D-608): the M02 `PgLedger` on a `full_db` schema. `append` and `reverse` run in a
//! `PgDb::tx()`; `ledger_head` and the `event` rows are read back on a test connection, and
//! `verify_chain` walks the chain that was written (JSON in non-canonical spacing included).
//! `prod_deps` builds `PgLedger` and `setting.set` appends through it. The `PgDb` runs single_node
//! (`standbys_needed = 0`) on a standalone PG16. Without `TOOLAAH_TEST_DB_URL` each test prints
//! `SKIP db` and returns.

mod common;

use std::sync::Arc;

use common::*;
use sqlx::PgConnection;
use toolaah_clock::Clock;
use toolaah_core_bin::deps_prod::prod_deps;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ledger::pg::PgLedger;
use toolaah_ports::*;
use toolaah_types::{EventSeq, Version};

/// Held by each DB test: parallel `full_db` migrations on one database race on shared catalog rows
/// ("tuple concurrently updated").
static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A single_node `PgDb` on `db`'s schema, timed on `clock`.
fn pg(db: &TestDb, clock: Arc<dyn Clock>) -> Arc<PgDb> {
    let mut cfg = DbConfig::new(scoped_url(&db.schema));
    cfg.standbys_needed = 0;
    Arc::new(PgDb::new(cfg, clock).unwrap())
}

fn ledger(pg: &PgDb) -> PgLedger {
    PgLedger::new(pg.reads().clone())
}

fn event(n: i64) -> NewEvent {
    NewEvent::new(
        UtcTime::from_unix_micros(START + n),
        "tester",
        Source::System,
        format!("cr128.{n}"),
        "trade",
        format!("T{n}"),
        Version::INITIAL,
    )
}

/// Seq 1 with `before`/`after` in non-canonical spacing and key order, seq 2 with `parse` and
/// `msg_id`, seq 3 with `unit_snapshot` and `asset_sha256`.
fn three_events() -> [NewEvent; 3] {
    let mut e1 = event(1);
    e1.before = Some(r#"{"b" :[1,2],"a":1}"#.into());
    e1.after = Some(r#"{"value":{"n":1},"version":2}"#.into());
    let mut e2 = event(2);
    e2.source = Source::Wa;
    e2.msg_id = Some("m-2".into());
    let mut parse = ParseStamp::new(ParseMethod::Ai, 42);
    parse.provider = Some("qwen".into());
    parse.model = Some("q-7b".into());
    parse.schema_ver = Some("s1".into());
    e2.parse = Some(parse);
    let mut e3 = event(3);
    e3.source = Source::Ui;
    e3.unit_snapshot = Some(r#"{"unit":"kg","scale" : 4}"#.into());
    e3.asset_sha256 = Some([0xab; 32]);
    [e1, e2, e3]
}

/// Appends [`three_events`] in one tx and commits; returns their seqs.
async fn append_three(pg: &PgDb, ledger: &PgLedger) -> Vec<EventSeq> {
    let mut tx = pg.tx().await.unwrap();
    let mut seqs = Vec::new();
    for e in three_events() {
        seqs.push(ledger.append(&mut tx, e).await.unwrap());
    }
    tx.commit().await.unwrap();
    seqs
}

async fn head(c: &mut PgConnection) -> (i64, Vec<u8>) {
    sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1")
        .fetch_one(c)
        .await
        .unwrap()
}

/// `(seq, prev_hash, hash)` of every event, in seq order.
async fn chain(c: &mut PgConnection) -> Vec<(i64, Vec<u8>, Vec<u8>)> {
    sqlx::query_as("SELECT seq, prev_hash, hash FROM event ORDER BY seq")
        .fetch_all(c)
        .await
        .unwrap()
}

async fn event_count(c: &mut PgConnection) -> i64 {
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM event")
        .fetch_one(c)
        .await
        .unwrap();
    n
}

/// Every column of the event at `seq`, as text.
async fn row_text(c: &mut PgConnection, seq: i64) -> String {
    let (row,): (String,) = sqlx::query_as("SELECT e::text FROM event e WHERE seq = $1")
        .bind(seq)
        .fetch_one(c)
        .await
        .unwrap();
    row
}

#[tokio::test]
async fn append_then_head() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_append").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);

    let seqs = append_three(&pg, &ledger).await;
    assert_eq!(seqs, [1, 2, 3].map(EventSeq::new));

    let mut c = db.connect().await;
    let rows = chain(&mut c).await;
    assert_eq!(rows.len(), 3);
    let mut prev = vec![0_u8; 32];
    for (seq, prev_hash, hash) in &rows {
        assert_eq!(prev_hash, &prev, "prev_hash of seq {seq}");
        assert_eq!(hash.len(), 32);
        prev = hash.clone();
    }
    let (last_seq, last_hash) = head(&mut c).await;
    assert_eq!(last_seq, 3);
    assert_eq!(last_hash, rows[2].2, "head is the hash of seq 3");

    let (source, parse, asset): (String, String, Vec<u8>) = sqlx::query_as(
        "SELECT e2.source, e2.parse::text, e3.asset_sha256 FROM event e2, event e3 \
         WHERE e2.seq = 2 AND e3.seq = 3",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!(source, "wa");
    let parse: serde_json::Value = serde_json::from_str(&parse).unwrap();
    assert_eq!(parse["method"], "ai");
    assert_eq!(parse["provider"], "qwen");
    assert_eq!(parse["latency_ms"], 42);
    assert_eq!(asset, vec![0xab; 32]);
    db.drop_schema().await;
}

#[tokio::test]
async fn reverse_and_verify() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_reverse").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);
    append_three(&pg, &ledger).await;
    assert_eq!(ledger.verify_chain().await, Ok(EventSeq::new(3)));
    let mut c = db.connect().await;
    let row2 = row_text(&mut c, 2).await;

    let mut undo = event(4);
    undo.after = Some(r#"{"undo":  2}"#.into());
    let mut tx = pg.tx().await.unwrap();
    let seq = ledger.reverse(&mut tx, EventSeq::new(2), undo).await;
    assert_eq!(seq, Ok(EventSeq::new(4)));
    tx.commit().await.unwrap();

    let (reverses,): (Option<i64>,) =
        sqlx::query_as("SELECT reverses_seq FROM event WHERE seq = 4")
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(reverses, Some(2));
    assert_eq!(row_text(&mut c, 2).await, row2, "row 2 unchanged");
    assert_eq!(ledger.verify_chain().await, Ok(EventSeq::new(4)));

    // The target check runs in the caller's tx: an event appended earlier in it is found.
    let mut tx = pg.tx().await.unwrap();
    let five = ledger.append(&mut tx, event(5)).await.unwrap();
    let six = ledger.reverse(&mut tx, five, event(6)).await;
    assert_eq!(six, Ok(EventSeq::new(6)));
    tx.commit().await.unwrap();
    assert_eq!(ledger.verify_chain().await, Ok(EventSeq::new(6)));
    db.drop_schema().await;
}

#[tokio::test]
async fn reverse_missing_is_not_found() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_missing").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);
    append_three(&pg, &ledger).await;
    let mut c = db.connect().await;
    let before = head(&mut c).await;

    for target in [99, 0] {
        let mut tx = pg.tx().await.unwrap();
        let err = ledger
            .reverse(&mut tx, EventSeq::new(target), event(4))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound, "target {target}: {err}");
        drop(tx);
    }

    assert_eq!(head(&mut c).await, before);
    assert_eq!(event_count(&mut c).await, 3);
    db.drop_schema().await;
}

#[tokio::test]
async fn rollback_leaves_no_trace() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_rollback").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);
    append_three(&pg, &ledger).await;
    let mut c = db.connect().await;
    let before = head(&mut c).await;

    let mut tx = pg.tx().await.unwrap();
    assert_eq!(ledger.append(&mut tx, event(4)).await, Ok(EventSeq::new(4)));
    drop(tx);

    assert_eq!(head(&mut c).await, before);
    assert_eq!(event_count(&mut c).await, 3);
    assert_eq!(ledger.verify_chain().await, Ok(EventSeq::new(3)));
    db.drop_schema().await;
}

#[tokio::test]
async fn invalid_json_is_validation_with_no_write() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_badjson").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);
    append_three(&pg, &ledger).await;
    let mut c = db.connect().await;
    let before = head(&mut c).await;

    let mut bad = event(4);
    bad.after = Some("{not json".into());
    let mut tx = pg.tx().await.unwrap();
    let err = ledger.append(&mut tx, bad.clone()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation, "{err}");
    let err = ledger
        .reverse(&mut tx, EventSeq::new(1), bad)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation, "{err}");
    // No statement ran in the tx, so it still commits.
    tx.commit().await.unwrap();

    assert_eq!(head(&mut c).await, before);
    assert_eq!(event_count(&mut c).await, 3);
    db.drop_schema().await;
}

#[tokio::test]
async fn verify_detects_tamper() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_tamper").await else {
        return;
    };
    let pg = pg(&db, clock());
    let ledger = ledger(&pg);
    append_three(&pg, &ledger).await;
    assert_eq!(ledger.verify_chain().await, Ok(EventSeq::new(3)));

    let mut c = db.connect().await;
    sqlx::query("UPDATE event SET actor = 'x' WHERE seq = 1")
        .execute(&mut c)
        .await
        .unwrap();
    let err = ledger.verify_chain().await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal, "{err}");
    assert!(err.detail.contains("seq 1"), "{err}");
    db.drop_schema().await;
}

#[tokio::test]
async fn prod_deps_builds_and_setting_set_appends() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr128_prod_deps").await else {
        return;
    };
    let clock = clock();
    let pg = pg(&db, clock.clone());
    let deps = prod_deps(&pg, clock)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let mut c = db.connect().await;
    let (seq0, _) = head(&mut c).await;

    let set = deps
        .settings
        .set(
            &WriteCtx::new(Source::Ui, "ui"),
            "cr128.a",
            Version::new(0),
            r#"{"n":  1}"#.into(),
        )
        .await
        .unwrap();
    assert_eq!(set.version, Version::new(1));

    let (n, seq): (i64, i64) = sqlx::query_as(
        "SELECT count(*), max(seq) FROM event WHERE action = 'setting.set' AND object_id = 'cr128.a'",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!(n, 1);
    let (last_seq, _) = head(&mut c).await;
    assert_eq!(last_seq, seq0 + 1);
    assert_eq!(seq, last_seq);
    assert_eq!(deps.ledger.verify_chain().await, Ok(EventSeq::new(seq)));
    db.drop_schema().await;
}
