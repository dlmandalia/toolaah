//! CR-091 (0224): `toolaah_app` grants on `do_number`, `note_number` and `settlement`. The DO pack,
//! note issue and settle statements run as `toolaah_app`; DELETE, TRUNCATE and UPDATE of a
//! non-granted column stay refused; before 0224 the same statements fail 42501. Fixtures are seeded
//! on the owner connection.

use sqlx::{Connection, PgConnection};
use toolaah_docs::invoice::sql::SETTLEMENT_SHARE;

use crate::harness::{dn, exec, expect_denied, run, run_before, scalar, seed_issuer};

const MIGRATION: &str = "0224_number_settlement_grants.sql";

/// `crates/toolaah-do/src/pg/link.rs:26` `DO_NUMBER_INSERT_SQL`; also the revision row insert at
/// `crates/toolaah-do/src/pg/store.rs:445`.
const DO_NUMBER_INSERT: &str = "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($1, $2, $3, 'ISSUED', $4)";
/// `crates/toolaah-do/src/pg/store.rs:281` (`number_state`).
const DO_NUMBER_STATE: &str =
    "SELECT state FROM do_number WHERE series_id = $1 AND n = $2 AND rev = $3";
/// `crates/toolaah-do/src/pg/store.rs:301` (`current_do`).
const DO_CURRENT: &str = "SELECT d.version, dv.snapshot::text, dn.n, dn.rev FROM doc d \
     JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver \
     LEFT JOIN do_number dn ON dn.doc_version_id = dv.id AND dn.state = 'ISSUED' \
     WHERE d.id = $1 AND d.kind = 'DO' AND dv.state = 'ISSUED'";
/// `crates/toolaah-do/src/pg/store.rs:429` (the revise burn).
const DO_NUMBER_BURN: &str = "UPDATE do_number SET state = 'BURNED' \
     WHERE series_id = $1 AND n = $2 AND rev = $3 AND state = 'ISSUED'";

/// `crates/toolaah-notes/src/store.rs` `NUMBER_INSERT`.
const NOTE_NUMBER_INSERT: &str = "INSERT INTO note_number (series_id, n, rev, state, note_id) \
     VALUES ($1, $2::int, $3::smallint, 'ISSUED', $4) ON CONFLICT (series_id, n, rev) DO NOTHING";
/// `crates/toolaah-notes/src/store.rs` `MAX_REV`.
const NOTE_MAX_REV: &str = "SELECT rev::bigint FROM note_number WHERE series_id = $1 AND n = $2::int \
     ORDER BY rev DESC LIMIT 1";
/// `crates/toolaah-notes/src/store.rs` `BURN`.
const NOTE_BURN: &str =
    "UPDATE note_number SET state = 'BURNED' WHERE series_id = $1 AND n = $2::int";
/// `crates/toolaah-notes/src/store.rs` `NOTE_LOCKED_READ`.
const NOTE_LOCKED_READ: &str = "SELECT note.id, note.issuer_id, note.fy, note.settlement_id, \
     note.version, note.supersedes_note_id, note.reverses_note_id, \
     extract(year FROM note.note_date)::int AS note_y, \
     extract(month FROM note.note_date)::int AS note_m, \
     extract(day FROM note.note_date)::int AS note_d, note.kind, note.party_id, \
     note.booking_serial, note.reason, note.qty, note.booked_mcx_paise, note.sqoff_mcx_paise, \
     note.diff_paise_per_kg, note.amount_rupee, note.direction, note.source, note.note_number, \
     note.status, nn.series_id, nn.n, nn.rev \
     FROM note LEFT JOIN note_number nn ON nn.note_id = note.id WHERE note.id = $1";

/// `crates/toolaah-notes/src/store.rs` `SETTLEMENT_INSERT`.
const SETTLEMENT_INSERT: &str = "INSERT INTO settlement (trade_id, ask_id, cut_msg_id, qty, \
     sell_net_paise, buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, \
     trade_version, settle_dup_key, dup_ord, today_ist, at) \
     VALUES ($1, $2, CASE WHEN $3 THEN $4::text END, $5, $6, $7, $8, $9, $10, $11::int, \
     decode($12, 'hex'), $13::smallint, $14::date, $15::timestamptz) \
     ON CONFLICT (settle_dup_key, dup_ord) DO NOTHING RETURNING id";
/// `crates/toolaah-notes/src/store.rs` `SETTLEMENT_GET`.
const SETTLEMENT_GET: &str = "SELECT id, trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
     buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, \
     settle_dup_key, dup_ord, extract(year FROM today_ist)::int AS today_y, \
     extract(month FROM today_ist)::int AS today_m, extract(day FROM today_ist)::int AS today_d, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us FROM settlement WHERE id = $1";
/// `crates/toolaah-notes/src/store.rs` `SETTLEMENT_OF_ASK`.
const SETTLEMENT_OF_ASK: &str = "SELECT id, trade_id, ask_id, cut_msg_id, qty, sell_net_paise, \
     buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, \
     settle_dup_key, dup_ord, extract(year FROM today_ist)::int AS today_y, \
     extract(month FROM today_ist)::int AS today_m, extract(day FROM today_ist)::int AS today_d, \
     (extract(epoch FROM at) * 1000000)::bigint AS at_us FROM settlement WHERE ask_id = $1";

/// Issuer 1 and its `kind` series for FY 2026-27; returns the series id.
async fn seed_series(c: &mut PgConnection, kind: &str) -> i64 {
    seed_issuer(c).await;
    scalar(
        c,
        &format!(
            "insert into series (issuer_id, kind, fy, next_no) values (1, '{kind}', '2026-27', 1) \
             returning id"
        ),
    )
    .await
}

/// A party, a sell trade and its OPEN `settle_prem` ask; returns `(trade id, ask id)`.
async fn seed_trade_ask(c: &mut PgConnection) -> (i64, i64) {
    let trade = scalar(
        c,
        "with le as (insert into legal_entity (name, gstin) values ('LKS', '24AAAAA0000A1Z5') \
         returning id), \
         p as (insert into party (code, display_name, legal_entity_id) \
         select 'P1', 'Party 1', id from le returning id) \
         insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         select 'sell', 'silver', 'OUTRIGHT', p.id, (select id from commodity where code = 'silver'), \
         10000, '{}'::jsonb, 'OPEN_PRICED', 1, 'S-1', 'ui', date '2026-12-01' from p returning id",
    )
    .await;
    let ask = scalar(
        c,
        "insert into ask (q_no, kind, chat_jid, payload, state) \
         values ('Q-001', 'settle_prem', 'jid', '{}'::jsonb, 'OPEN') returning id",
    )
    .await;
    (trade, ask)
}

/// `SETTLEMENT_INSERT` for `(trade, ask)` with dup key `key`; the returned id, or `None` on a
/// conflict.
async fn settlement_insert(
    c: &mut PgConnection,
    trade: i64,
    ask: i64,
    key: &str,
) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(SETTLEMENT_INSERT)
        .bind(trade)
        .bind(ask)
        .bind(true)
        .bind("msg-1")
        .bind(10000_i64)
        .bind(100_i64)
        .bind(90_i64)
        .bind(10_i64)
        .bind(7_500_000_i64)
        .bind(1000_i64)
        .bind(1_i64)
        .bind(key)
        .bind(0_i64)
        .bind("2026-12-07")
        .bind("2026-12-07T10:00:00Z")
        .fetch_optional(c)
        .await
}

async fn do_number_insert(
    c: &mut PgConnection,
    series: i64,
    n: i32,
    rev: i16,
) -> Result<u64, sqlx::Error> {
    sqlx::query(DO_NUMBER_INSERT)
        .bind(series)
        .bind(n)
        .bind(rev)
        .bind(None::<i64>)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
}

async fn note_number_insert(
    c: &mut PgConnection,
    series: i64,
    n: i64,
    note: Option<i64>,
) -> Result<u64, sqlx::Error> {
    sqlx::query(NOTE_NUMBER_INSERT)
        .bind(series)
        .bind(n)
        .bind(0_i64)
        .bind(note)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
}

/// `SETTLEMENT_SHARE` on `trades` inside a transaction; the locked ids.
async fn settlement_share(c: &mut PgConnection, trades: &[i64]) -> Result<Vec<i64>, sqlx::Error> {
    let mut tx = c.begin().await?;
    let ids = sqlx::query_scalar(SETTLEMENT_SHARE)
        .bind(trades)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(ids)
}

/// DO pack and revise: allocate, read, burn, then the `rev + 1` row.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr091_do_number_allocate_read_burn_revise() {
    run("cr091_do_number", |db| async move {
        let series = seed_series(&mut db.su().await, "DO").await;
        let mut app = db.app().await;
        assert_eq!(do_number_insert(&mut app, series, 1, 0).await.unwrap(), 1);
        let state: String = sqlx::query_scalar(DO_NUMBER_STATE)
            .bind(series)
            .bind(1_i32)
            .bind(0_i16)
            .fetch_one(&mut app)
            .await
            .unwrap();
        assert_eq!(state, "ISSUED");
        let rows: Vec<(i32, String, Option<i32>, Option<i16>)> = sqlx::query_as(DO_CURRENT)
            .bind(1_i64)
            .fetch_all(&mut app)
            .await
            .unwrap();
        assert!(rows.is_empty());
        let mut tx = app.begin().await.unwrap();
        let burned = sqlx::query(DO_NUMBER_BURN)
            .bind(series)
            .bind(1_i32)
            .bind(0_i16)
            .execute(&mut *tx)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(burned, 1);
        assert_eq!(do_number_insert(&mut tx, series, 1, 1).await.unwrap(), 1);
        tx.commit().await.unwrap();
        let states = scalar(
            &mut app,
            &format!(
                "select count(*) filter (where rev = 0 and state = 'BURNED') * 10 \
                 + count(*) filter (where rev = 1 and state = 'ISSUED') \
                 from do_number where series_id = {series} and n = 1"
            ),
        )
        .await;
        assert_eq!(states, 11);
    })
    .await;
}

/// Note issue and cancel: allocate (twice, the second a no-op), `MAX_REV`, burn, the locked read.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr091_note_number_allocate_read_burn_join() {
    run("cr091_note_number", |db| async move {
        let mut su = db.su().await;
        let series = seed_series(&mut su, "DN").await;
        let note = dn(&mut su).await;
        let mut app = db.app().await;
        assert_eq!(
            note_number_insert(&mut app, series, 1, Some(note))
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            note_number_insert(&mut app, series, 1, Some(note))
                .await
                .unwrap(),
            0
        );
        let rev: i64 = sqlx::query_scalar(NOTE_MAX_REV)
            .bind(series)
            .bind(1_i64)
            .fetch_one(&mut app)
            .await
            .unwrap();
        assert_eq!(rev, 0);
        let row: (i64, Option<i64>, Option<i32>, Option<i16>) =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "select id, series_id, n, rev from ({NOTE_LOCKED_READ}) r"
            )))
            .bind(note)
            .fetch_one(&mut app)
            .await
            .unwrap();
        assert_eq!(row, (note, Some(series), Some(1), Some(0)));
        let burned = sqlx::query(NOTE_BURN)
            .bind(series)
            .bind(1_i64)
            .execute(&mut app)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(burned, 1);
        let burned = scalar(
            &mut app,
            "select count(*) from note_number where state = 'BURNED'",
        )
        .await;
        assert_eq!(burned, 1);
    })
    .await;
}

/// Settle: insert (a replay is a no-op), read by id and by ask, then the invoice path's FOR SHARE.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr091_settlement_insert_read_for_share() {
    run("cr091_settlement", |db| async move {
        let (trade, ask) = seed_trade_ask(&mut db.su().await).await;
        let mut app = db.app().await;
        let id = settlement_insert(&mut app, trade, ask, "aa01")
            .await
            .unwrap()
            .expect("first insert returns the id");
        let replay = settlement_insert(&mut app, trade, ask, "aa01")
            .await
            .unwrap();
        assert_eq!(replay, None);
        let (got, amount): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "select id, amount_rupee from ({SETTLEMENT_GET}) r"
        )))
        .bind(id)
        .fetch_one(&mut app)
        .await
        .unwrap();
        assert_eq!((got, amount), (id, 1000));
        let of_ask: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select id from ({SETTLEMENT_OF_ASK}) r"
        )))
        .bind(ask)
        .fetch_one(&mut app)
        .await
        .unwrap();
        assert_eq!(of_ask, id);
        assert_eq!(
            settlement_share(&mut app, &[trade]).await.unwrap(),
            vec![id]
        );
    })
    .await;
}

/// No DELETE, no TRUNCATE, and UPDATE only on the granted column of each table.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr091_delete_truncate_other_column_update_denied() {
    run("cr091_denied", |db| async move {
        let mut app = db.app().await;
        for table in ["do_number", "note_number", "settlement"] {
            expect_denied(exec(&mut app, &format!("delete from {table}")).await);
            expect_denied(exec(&mut app, &format!("truncate {table}")).await);
        }
        expect_denied(exec(&mut app, "update do_number set n = n + 1").await);
        expect_denied(exec(&mut app, "update do_number set doc_version_id = null").await);
        expect_denied(exec(&mut app, "update note_number set n = n + 1").await);
        expect_denied(exec(&mut app, "update note_number set note_id = null").await);
        expect_denied(exec(&mut app, "update settlement set amount_rupee = 0").await);
        expect_denied(exec(&mut app, "update settlement set trade_id = trade_id").await);
    })
    .await;
}

/// Before 0224 the three paths fail 42501; 0224 applied twice by the owner, they succeed.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr091_red_before_0224_green_after_twice() {
    run_before("cr091_red_green", Some("0224"), |db| async move {
        let mut su = db.su().await;
        let do_series = seed_series(&mut su, "DO").await;
        let dn_series = scalar(
            &mut su,
            "insert into series (issuer_id, kind, fy, next_no) values (1, 'DN', '2026-27', 1) \
             returning id",
        )
        .await;
        let (trade, ask) = seed_trade_ask(&mut su).await;
        let id = settlement_insert(&mut su, trade, ask, "bb02")
            .await
            .unwrap()
            .unwrap();
        let mut app = db.app().await;
        expect_denied(do_number_insert(&mut app, do_series, 1, 0).await);
        expect_denied(note_number_insert(&mut app, dn_series, 1, None).await);
        expect_denied(settlement_share(&mut app, &[trade]).await);
        drop(app);

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let sql = std::fs::read_to_string(dir.join(MIGRATION)).unwrap();
        for _ in 0..2 {
            exec(&mut su, &sql).await.unwrap();
        }
        let mut app = db.app().await;
        assert_eq!(
            do_number_insert(&mut app, do_series, 1, 0).await.unwrap(),
            1
        );
        assert_eq!(
            note_number_insert(&mut app, dn_series, 1, None)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            settlement_share(&mut app, &[trade]).await.unwrap(),
            vec![id]
        );
    })
    .await;
}
