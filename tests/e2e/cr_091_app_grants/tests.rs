//! CR-091 holdout tests. Spec requirement / AC in each doc line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Connection, Row};

use super::db::{self, TestDb, apply_file, expect_code, expect_denied, priv_dump, seed};
use super::migration::{self, TABLES};

// Statement shapes from the spec Context (the app's SQL for each path).
// do_number, crates/toolaah-do/src/pg/link.rs:26 / store.rs:281,301,429,445.
const DO_INSERT: &str =
    "INSERT INTO do_number (series_id, n, rev, state) VALUES ($1, $2, $3, 'ISSUED') RETURNING id";
const DO_STATE: &str = "SELECT state FROM do_number WHERE series_id = $1 AND n = $2 AND rev = $3";
const DO_JOIN: &str = "SELECT s.id, d.state FROM series s LEFT JOIN do_number d \
                       ON d.series_id = s.id AND d.n = $2 WHERE s.id = $1 ORDER BY d.rev";
const DO_BURN: &str = "UPDATE do_number SET state = 'BURNED' WHERE series_id = $1 AND n = $2 \
                       AND rev = $3 AND state = 'ISSUED'";
// note_number, crates/toolaah-notes/src/store.rs NUMBER_INSERT / MAX_REV / BURN / NOTE_LOCKED_READ.
const NN_INSERT: &str = "INSERT INTO note_number (series_id, n, rev, state, note_id) \
                         VALUES ($1, $2, $3, 'ISSUED', $4) ON CONFLICT (series_id, n, rev) DO NOTHING";
const NN_MAX_REV: &str = "SELECT max(rev)::int FROM note_number WHERE series_id = $1 AND n = $2";
const NN_BURN: &str =
    "UPDATE note_number SET state = 'BURNED' WHERE series_id = $1 AND n = $2::int";
const NOTE_LOCKED_READ: &str = "SELECT n.id, n.status, nn.n, nn.rev, nn.state FROM note n \
                                LEFT JOIN note_number nn ON nn.note_id = n.id \
                                WHERE n.id = $1 ORDER BY nn.rev FOR UPDATE OF n";
// settlement, crates/toolaah-notes/src/store.rs SETTLEMENT_INSERT / GET / LIST / by ask_id,
// crates/toolaah-trade/src/pg/stores.rs:23 JOIN.
const ST_INSERT: &str = "INSERT INTO settlement (trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
                         buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, \
                         trade_version, settle_dup_key, dup_ord, today_ist) \
                         VALUES ($1, $2, 'wamid.CR091', 300000, 9100000, 9000000, -125, 8800000, $3, 1, \
                         $4, 0, date '2026-12-07') ON CONFLICT DO NOTHING RETURNING id";
const ST_GET: &str = "SELECT id, trade_id, ask_id, amount_rupee, qty FROM settlement WHERE id = $1";
const ST_BY_ASK: &str = "SELECT id, amount_rupee FROM settlement WHERE ask_id = $1";
const ST_LIST: &str = "SELECT id FROM settlement WHERE trade_id = $1 ORDER BY id";
const ST_JOIN: &str = "SELECT t.id, s.amount_rupee FROM trade t JOIN settlement s ON s.trade_id = t.id \
                       WHERE t.id = $1 ORDER BY s.id";
// crates/toolaah-docs/src/invoice/sql.rs:68 SETTLEMENT_SHARE (text from the spec).
const SETTLEMENT_SHARE: &str =
    "SELECT id FROM settlement WHERE trade_id = ANY($1) ORDER BY id FOR SHARE";

async fn do_insert(
    c: &mut PgConnection,
    series: i64,
    n: i32,
    rev: i16,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(DO_INSERT)
        .bind(series)
        .bind(n)
        .bind(rev)
        .fetch_one(c)
        .await
}

async fn nn_insert(
    c: &mut PgConnection,
    series: i64,
    n: i32,
    rev: i16,
    note: Option<i64>,
) -> Result<u64, sqlx::Error> {
    sqlx::query(NN_INSERT)
        .bind(series)
        .bind(n)
        .bind(rev)
        .bind(note)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
}

async fn st_insert(
    c: &mut PgConnection,
    trade: i64,
    ask: i64,
    rupee: i64,
    key: &[u8],
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(ST_INSERT)
        .bind(trade)
        .bind(ask)
        .bind(rupee)
        .bind(key)
        .fetch_optional(c)
        .await
}

async fn share(c: &mut PgConnection, trades: &[i64]) -> Result<Vec<i64>, sqlx::Error> {
    let mut tx = c.begin().await?;
    let ids: Vec<i64> = sqlx::query_scalar(SETTLEMENT_SHARE)
        .bind(trades)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(ids)
}

/// Owner-seeded do_number / note_number / settlement rows for the denial tests.
async fn seed_rows(su: &mut PgConnection, s: &db::Seed) -> (i64, i64, i64) {
    let d: i64 = sqlx::query_scalar(
        "insert into do_number (series_id, n, rev, state) values ($1, 7, 0, 'ISSUED') returning id",
    )
    .bind(s.do_series)
    .fetch_one(&mut *su)
    .await
    .unwrap();
    let n: i64 = sqlx::query_scalar(
        "insert into note_number (series_id, n, rev, state, note_id) values ($1, 7, 0, 'ISSUED', $2) returning id",
    )
    .bind(s.cn_series)
    .bind(s.note_id)
    .fetch_one(&mut *su)
    .await
    .unwrap();
    let st: i64 = sqlx::query_scalar(
        "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist) \
         values ($1, $2, 500, '\\x07'::bytea, date '2026-12-07') returning id",
    )
    .bind(s.trade_id)
    .bind(s.ask2_id)
    .fetch_one(&mut *su)
    .await
    .unwrap();
    (d, n, st)
}

async fn count(su: &mut PgConnection, table: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!("select count(*) from {table}")))
        .fetch_one(su)
        .await
        .unwrap()
}

// ---------------------------------------------------------------- static

/// Req 2, AC1: exactly one CR-091 migration, numbered after 0222, not 0223.
#[test]
fn s01_one_cr091_migration_numbered_after_0223() {
    let p = migration::find();
    let n = migration::number(&p).unwrap();
    assert!(
        n > migration::RESERVED,
        "{} takes {n:04}; 0223 is held for CR-087 and 0222 is CR-086",
        migration::name(&p)
    );
    let name = migration::name(&p);
    assert!(
        name.len() > 9
            && name.as_bytes()[4] == b'_'
            && name[5..name.len() - 4]
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
        "file name must be NNNN_<snake_name>.sql: {name}"
    );
}

/// Req 3, AC1: outside comments the file holds only GRANT ... TO toolaah_app.
#[test]
fn s02_only_grants_to_toolaah_app_outside_comments() {
    let p = migration::find();
    let sql = std::fs::read_to_string(&p).unwrap();
    let code = migration::strip_comments(&sql).to_lowercase();
    for kw in [
        "delete",
        "truncate",
        "revoke",
        "references",
        "trigger",
        "create",
        "alter",
        "drop",
        "default privileges",
        "with grant option",
        "all privileges",
        "public.",
        "toolaah_ro",
        "toolaah_ops",
        "toolaah_mon",
        "replicator",
        "sequence",
        "$$",
    ] {
        assert!(
            !code.contains(kw),
            "{}: `{kw}` appears outside a comment",
            migration::name(&p)
        );
    }
    let stmts = migration::statements(&sql);
    assert!(!stmts.is_empty(), "migration has no statements");
    for s in &stmts {
        assert!(s.starts_with("grant "), "non-GRANT statement: {s}");
        assert!(
            s.ends_with(" to toolaah_app"),
            "GRANT must be to toolaah_app only: {s}"
        );
    }
}

/// Req 2, AC2: the grant set is exactly SELECT, INSERT on the three tables,
/// UPDATE (state) on the two number tables and UPDATE (id) on settlement.
/// No table-wide UPDATE, no sequence USAGE (identity columns need none).
#[test]
fn s03_grant_set_is_exactly_the_least_privilege_set() {
    let p = migration::find();
    let sql = std::fs::read_to_string(&p).unwrap();
    let got: BTreeSet<_> = migration::statements(&sql)
        .iter()
        .flat_map(|s| migration::parse_grant(s))
        .collect();
    let want = migration::expected();
    let extra: Vec<_> = got.difference(&want).collect();
    let missing: Vec<_> = want.difference(&got).collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "{}: extra {extra:?}, missing {missing:?}",
        migration::name(&p)
    );
}

/// Req 4: the header explains the choices in the 0219/0220 style.
#[test]
fn s04_header_explains_each_choice() {
    let p = migration::find();
    let sql = std::fs::read_to_string(&p).unwrap();
    let first = sql.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    assert!(
        first.trim_start().starts_with("--"),
        "file must open with a comment header"
    );
    let c = migration::comment_text(&sql);
    for (what, any) in [
        ("cites CR-091", &["cr-091"][..]),
        ("why: created after 0014's one-off grant", &["0014"][..]),
        ("why: CR-081 D3 / D4", &["cr-081"][..]),
        ("cites D3", &["d3"][..]),
        ("cites D4", &["d4"][..]),
        ("column-level UPDATE (state) for the burn", &["state"][..]),
        ("burn statements", &["burn"][..]),
        ("FOR SHARE row-lock rule", &["for share"][..]),
        (
            "settlement id is generated always / identity",
            &["generated always", "identity"][..],
        ),
        (
            "no app path writes settlement",
            &["no app", "no writer", "no update writer", "immutable"][..],
        ),
        ("no DELETE", &["delete"][..]),
        ("no TRUNCATE", &["truncate"][..]),
        ("applied by owner or superuser", &["owner", "superuser"][..]),
        ("never by toolaah_app", &["toolaah_app"][..]),
        ("idempotent", &["idempotent"][..]),
    ] {
        assert!(
            any.iter().any(|k| c.contains(k)),
            "{}: header does not explain: {what}",
            migration::name(&p)
        );
    }
}

// ---------------------------------------------------------------- postgres

/// Req 5a, AC3: DO number allocation, read, burn (1 row) and rev+1 revision.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d01_app_allocates_reads_burns_and_revises_do_number() {
    let mut t = TestDb::full("d01").await;
    let s = seed(&mut t.su).await;
    let mut app = t.app().await;

    let id = do_insert(&mut app, s.do_series, 1, 0)
        .await
        .expect("app inserts do_number");
    assert!(id > 0);
    let st: String = sqlx::query_scalar(DO_STATE)
        .bind(s.do_series)
        .bind(1i32)
        .bind(0i16)
        .fetch_one(&mut app)
        .await
        .expect("app reads do_number.state");
    assert_eq!(st, "ISSUED");
    let rows = sqlx::query(DO_JOIN)
        .bind(s.do_series)
        .bind(1i32)
        .fetch_all(&mut app)
        .await
        .expect("app runs series LEFT JOIN do_number");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get::<Option<String>, _>("state").as_deref(),
        Some("ISSUED")
    );

    let burned = sqlx::query(DO_BURN)
        .bind(s.do_series)
        .bind(1i32)
        .bind(0i16)
        .execute(&mut app)
        .await
        .expect("app burns do_number");
    assert_eq!(
        burned.rows_affected(),
        1,
        "burn hits exactly the ISSUED rev"
    );
    // Burn is guarded by state = 'ISSUED': a second burn changes nothing.
    let again = sqlx::query(DO_BURN)
        .bind(s.do_series)
        .bind(1i32)
        .bind(0i16)
        .execute(&mut app)
        .await
        .expect("second burn runs");
    assert_eq!(again.rows_affected(), 0);

    let rev1 = do_insert(&mut app, s.do_series, 1, 1)
        .await
        .expect("app inserts rev+1 row");
    assert_ne!(rev1, id);
    let states: Vec<(i16, String)> = sqlx::query_as(
        "select rev, state from do_number where series_id = $1 and n = 1 order by rev",
    )
    .bind(s.do_series)
    .fetch_all(&mut t.su)
    .await
    .unwrap();
    assert_eq!(states, vec![(0, "BURNED".into()), (1, "ISSUED".into())]);

    // Duplicate (series, n, rev) is still a unique violation, not a privilege error.
    expect_code(
        do_insert(&mut app, s.do_series, 1, 1).await,
        "23505",
        "duplicate do_number",
    );
    drop(app);
    t.drop().await;
}

/// Req 5b, AC3: note number insert (ON CONFLICT DO NOTHING, replay is a
/// no-op), MAX_REV, BURN over every rev, and the note LEFT JOIN note_number
/// locked read.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d02_app_allocates_and_burns_note_number_and_reads_note_join() {
    let mut t = TestDb::full("d02").await;
    let s = seed(&mut t.su).await;
    let mut app = t.app().await;

    let ins = nn_insert(&mut app, s.cn_series, 1, 0, Some(s.note_id))
        .await
        .expect("app inserts note_number");
    assert_eq!(ins, 1);
    let replay = nn_insert(&mut app, s.cn_series, 1, 0, Some(s.note_id))
        .await
        .expect("app replays note_number insert");
    assert_eq!(replay, 0, "ON CONFLICT DO NOTHING replay inserts nothing");

    let max0: Option<i32> = sqlx::query_scalar(NN_MAX_REV)
        .bind(s.cn_series)
        .bind(1i32)
        .fetch_one(&mut app)
        .await
        .expect("app reads MAX_REV");
    assert_eq!(max0, Some(0));
    assert_eq!(
        nn_insert(&mut app, s.cn_series, 1, 1, None)
            .await
            .expect("rev 1"),
        1
    );
    let max1: Option<i32> = sqlx::query_scalar(NN_MAX_REV)
        .bind(s.cn_series)
        .bind(1i32)
        .fetch_one(&mut app)
        .await
        .unwrap();
    assert_eq!(max1, Some(1));
    let none: Option<i32> = sqlx::query_scalar(NN_MAX_REV)
        .bind(s.cn_series)
        .bind(99i32)
        .fetch_one(&mut app)
        .await
        .unwrap();
    assert_eq!(none, None, "MAX_REV of an unused n is NULL");

    let mut tx = app.begin().await.unwrap();
    let rows = sqlx::query(NOTE_LOCKED_READ)
        .bind(s.note_id)
        .fetch_all(&mut *tx)
        .await
        .expect("app runs note LEFT JOIN note_number FOR UPDATE OF n");
    tx.commit().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<Option<i32>, _>("n"), Some(1));
    assert_eq!(
        rows[0].get::<Option<String>, _>("state").as_deref(),
        Some("ISSUED")
    );

    let burned = sqlx::query(NN_BURN)
        .bind(s.cn_series)
        .bind(1i32)
        .execute(&mut app)
        .await
        .expect("app burns note_number");
    assert_eq!(
        burned.rows_affected(),
        2,
        "burn sets every rev of n to BURNED"
    );
    let left: i64 = sqlx::query_scalar(
        "select count(*) from note_number where series_id = $1 and state <> 'BURNED'",
    )
    .bind(s.cn_series)
    .fetch_one(&mut t.su)
    .await
    .unwrap();
    assert_eq!(left, 0);
    drop(app);
    t.drop().await;
}

/// Req 5c, AC3: settlement insert (ON CONFLICT DO NOTHING RETURNING id;
/// replay returns no row), read by id, by ask_id, list and trade JOIN.
/// Signed whole rupees round-trip exactly.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d03_app_inserts_and_reads_settlement() {
    let mut t = TestDb::full("d03").await;
    let s = seed(&mut t.su).await;
    let mut app = t.app().await;

    let id = st_insert(&mut app, s.trade_id, s.ask_id, -1250, b"cr091-k1")
        .await
        .expect("app inserts settlement")
        .expect("first insert returns the id");
    let replay = st_insert(&mut app, s.trade_id, s.ask_id, -1250, b"cr091-k1")
        .await
        .expect("app replays settlement insert");
    assert_eq!(
        replay, None,
        "duplicate insert does nothing and returns no id"
    );
    assert_eq!(count(&mut t.su, "settlement").await, 1);

    let r = sqlx::query(ST_GET)
        .bind(id)
        .fetch_one(&mut app)
        .await
        .expect("app reads settlement by id");
    assert_eq!(r.get::<i64, _>("trade_id"), s.trade_id);
    assert_eq!(r.get::<i64, _>("ask_id"), s.ask_id);
    assert_eq!(r.get::<i64, _>("amount_rupee"), -1250);
    assert_eq!(r.get::<Option<i64>, _>("qty"), Some(300_000));

    let by_ask: (i64, i64) = sqlx::query_as(ST_BY_ASK)
        .bind(s.ask_id)
        .fetch_one(&mut app)
        .await
        .expect("app reads settlement by ask_id");
    assert_eq!(by_ask, (id, -1250));
    let missing: Option<(i64, i64)> = sqlx::query_as(ST_BY_ASK)
        .bind(s.ask2_id)
        .fetch_optional(&mut app)
        .await
        .unwrap();
    assert_eq!(missing, None);

    let id2 = st_insert(&mut app, s.trade_id, s.ask2_id, 0, b"cr091-k2")
        .await
        .expect("second settlement")
        .expect("id");
    let list: Vec<i64> = sqlx::query_scalar(ST_LIST)
        .bind(s.trade_id)
        .fetch_all(&mut app)
        .await
        .expect("app lists settlements");
    assert_eq!(list, vec![id, id2]);
    let joined: Vec<(i64, i64)> = sqlx::query_as(ST_JOIN)
        .bind(s.trade_id)
        .fetch_all(&mut app)
        .await
        .expect("app joins trade and settlement");
    assert_eq!(joined, vec![(s.trade_id, -1250), (s.trade_id, 0)]);
    drop(app);
    t.drop().await;
}

/// Req 5c, AC3: SETTLEMENT_SHARE (FOR SHARE) runs as toolaah_app inside a
/// transaction and returns the rows; an empty id list returns none.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d04_app_takes_settlement_for_share_lock() {
    let mut t = TestDb::full("d04").await;
    let s = seed(&mut t.su).await;
    let (_, _, st) = seed_rows(&mut t.su, &s).await;
    let mut app = t.app().await;

    let ids = share(&mut app, &[s.trade_id])
        .await
        .expect("app runs SETTLEMENT_SHARE");
    assert_eq!(ids, vec![st]);
    let none = share(&mut app, &[]).await.expect("empty trade list");
    assert!(none.is_empty());
    let other = share(&mut app, &[s.trade_id + 1_000_000])
        .await
        .expect("unknown trade");
    assert!(other.is_empty());
    drop(app);
    t.drop().await;
}

/// Req 5d, AC3: DELETE and TRUNCATE stay denied (42501) on all three
/// tables, and the rows survive.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d05_app_delete_and_truncate_denied_on_each_table() {
    let mut t = TestDb::full("d05").await;
    let s = seed(&mut t.su).await;
    let (d, n, st) = seed_rows(&mut t.su, &s).await;
    let mut app = t.app().await;

    for (table, id) in [("do_number", d), ("note_number", n), ("settlement", st)] {
        let del = sqlx::query(AssertSqlSafe(format!("DELETE FROM {table} WHERE id = $1")))
            .bind(id)
            .execute(&mut app)
            .await
            .map(|r| r.rows_affected());
        expect_denied(del, table, &format!("DELETE on {table}"));
        let tr = sqlx::query(AssertSqlSafe(format!("TRUNCATE {table}")))
            .execute(&mut app)
            .await
            .map(|r| r.rows_affected());
        expect_denied(tr, table, &format!("TRUNCATE on {table}"));
    }
    for table in TABLES {
        assert_eq!(count(&mut t.su, table).await, 1, "{table} row survives");
    }
    drop(app);
    t.drop().await;
}

/// Req 5d, AC3: UPDATE of any column other than the granted one is denied:
/// every non-`state` column of the number tables and every non-`id` column
/// of settlement.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d06_app_update_of_non_granted_columns_denied() {
    let mut t = TestDb::full("d06").await;
    let s = seed(&mut t.su).await;
    let (d, n, st) = seed_rows(&mut t.su, &s).await;
    let mut app = t.app().await;

    let cases: &[(&str, i64, &[&str])] = &[
        ("do_number", d, &["n", "rev", "series_id", "doc_version_id"]),
        ("note_number", n, &["n", "rev", "series_id", "note_id"]),
        (
            "settlement",
            st,
            &[
                "amount_rupee",
                "trade_id",
                "ask_id",
                "qty",
                "settle_dup_key",
                "dup_ord",
                "today_ist",
                "at",
                "trade_version",
            ],
        ),
    ];
    for (table, id, cols) in cases {
        for col in *cols {
            let r = sqlx::query(AssertSqlSafe(format!(
                "UPDATE {table} SET {col} = {col} WHERE id = $1"
            )))
            .bind(*id)
            .execute(&mut app)
            .await
            .map(|r| r.rows_affected());
            expect_denied(r, table, &format!("UPDATE {table}.{col}"));
        }
    }
    // A granted column next to a non-granted one is still denied as a whole.
    let mixed = sqlx::query("UPDATE do_number SET state = 'BURNED', n = n + 1 WHERE id = $1")
        .bind(d)
        .execute(&mut app)
        .await
        .map(|r| r.rows_affected());
    expect_denied(mixed, "do_number", "UPDATE do_number state + n");
    let st_state: String = sqlx::query_scalar("select state from do_number where id = $1")
        .bind(d)
        .fetch_one(&mut t.su)
        .await
        .unwrap();
    assert_eq!(
        st_state, "ISSUED",
        "denied mixed update left the row unchanged"
    );

    // settlement.id is GENERATED ALWAYS: the UPDATE (id) grant cannot set it.
    let set_id = sqlx::query("UPDATE settlement SET id = id + 1000 WHERE id = $1")
        .bind(st)
        .execute(&mut app)
        .await
        .map(|r| r.rows_affected());
    expect_code(set_id, "428C9", "UPDATE settlement SET id = <value>");
    drop(app);
    t.drop().await;
}

/// Req 5e, AC2, AC5: before the CR-091 migration toolaah_app gets 42501 on
/// the do_number insert, the note_number insert and SETTLEMENT_SHARE; after
/// applying the file twice (idempotent) the same statements succeed.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d07_red_before_migration_green_after_applying_it_twice() {
    let file = migration::find();
    let mut t = TestDb::before("d07", &file).await;
    let s = seed(&mut t.su).await;
    let (_, _, st) = seed_rows(&mut t.su, &s).await;

    let mut app = t.app().await;
    expect_denied(
        do_insert(&mut app, s.do_series, 1, 0).await,
        "do_number",
        "do_number insert before migration",
    );
    expect_denied(
        nn_insert(&mut app, s.cn_series, 1, 0, None).await,
        "note_number",
        "note_number insert before migration",
    );
    expect_denied(
        share(&mut app, &[s.trade_id]).await,
        "settlement",
        "SETTLEMENT_SHARE before migration",
    );
    drop(app);

    apply_file(&mut t.su, &file).await;
    apply_file(&mut t.su, &file).await;

    let mut app = t.app().await;
    do_insert(&mut app, s.do_series, 1, 0)
        .await
        .expect("do_number insert after migration");
    assert_eq!(
        nn_insert(&mut app, s.cn_series, 1, 0, None)
            .await
            .expect("note_number insert after"),
        1
    );
    assert_eq!(
        share(&mut app, &[s.trade_id])
            .await
            .expect("SETTLEMENT_SHARE after"),
        vec![st]
    );
    drop(app);
    t.drop().await;
}

/// Req 2, Req 3, AC6: applying the migration adds exactly the AC2
/// privileges for toolaah_app (table SELECT/INSERT, column UPDATE) and
/// nothing for any other role or relation; a second apply changes nothing.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL to a PG16 superuser URL"]
async fn d08_privilege_diff_is_exactly_the_grant_set_and_reapply_is_a_noop() {
    let file = migration::find();
    let mut t = TestDb::before("d08", &file).await;
    let before = priv_dump(&mut t.su).await;
    apply_file(&mut t.su, &file).await;
    let after = priv_dump(&mut t.su).await;
    apply_file(&mut t.su, &file).await;
    let again = priv_dump(&mut t.su).await;

    let removed: Vec<_> = before.difference(&after).collect();
    assert!(
        removed.is_empty(),
        "migration removed privileges: {removed:?}"
    );
    let added: BTreeSet<_> = after.difference(&before).cloned().collect();
    let mut want = BTreeSet::new();
    for tb in TABLES {
        want.insert((
            tb.to_string(),
            String::new(),
            "toolaah_app".to_string(),
            "SELECT".to_string(),
        ));
        want.insert((
            tb.to_string(),
            String::new(),
            "toolaah_app".to_string(),
            "INSERT".to_string(),
        ));
    }
    for (tb, col) in [
        ("do_number", "state"),
        ("note_number", "state"),
        ("settlement", "id"),
    ] {
        want.insert((
            tb.to_string(),
            col.to_string(),
            "toolaah_app".to_string(),
            "UPDATE".to_string(),
        ));
    }
    assert_eq!(added, want, "privilege diff must be exactly the AC2 set");
    assert_eq!(after, again, "second apply changed privileges");

    // Effective view: no table-wide UPDATE, no DELETE/TRUNCATE/REFERENCES/TRIGGER.
    for tb in TABLES {
        for p in ["UPDATE", "DELETE", "TRUNCATE", "REFERENCES", "TRIGGER"] {
            let has: bool = sqlx::query_scalar("select has_table_privilege('toolaah_app', $1, $2)")
                .bind(tb)
                .bind(p)
                .fetch_one(&mut t.su)
                .await
                .unwrap();
            assert!(!has, "toolaah_app has table-level {p} on {tb}");
        }
        for ro in ["toolaah_ro", "toolaah_ops"] {
            let any: bool = sqlx::query_scalar(
                "select has_table_privilege($1, $2, 'SELECT,INSERT,UPDATE,DELETE')",
            )
            .bind(ro)
            .bind(tb)
            .fetch_one(&mut t.su)
            .await
            .unwrap();
            assert!(
                !any,
                "{ro} gained a privilege on {tb}; CR-091 grants toolaah_app only"
            );
        }
    }
    t.drop().await;
}
