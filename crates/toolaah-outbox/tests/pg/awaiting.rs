//! CR-137 `PgAwaitingPremium` on the reads pool: the awaiting-premium rule (`not void`,
//! `premium_paise is null`, `mcx_paise is not null`), `waiting_since` = `created_at`, and
//! `reminded` = a `reminder` outbox row in any state whose payload `trade_id` is the trade
//! (contracts/sql/0003, 0012, 0203; scheduler/mod.rs). Each test mixes listed and unlisted trades,
//! so a stub that lists nothing or every non-void trade unreminded fails it.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::pg::{PgAwaitingPremium, PgOutboxStore};
use toolaah_outbox::queue::{Jitter, Queue};
use toolaah_outbox::scheduler::{AwaitingPremium, AwaitingTrade, PremiumReminder};
use toolaah_ports::{Error, ErrorCode, MockSettings, Param};
use toolaah_types::TradeId;

use crate::{TestDb, test_db};

/// 2027-01-15T08:00:00.123457Z: odd microseconds, so a rounded time would not match.
const T0: i64 = 1_800_000_000_123_457;
const MIN: i64 = 60 * 1_000_000;

/// Trade shape for `trade`; `Awaiting` is the only listed one.
#[derive(Clone, Copy)]
enum Shape {
    Awaiting,
    Void,
    Priced,
    NoMcx,
}

/// Inserts one legal entity and party; returns the party id.
async fn party(pool: &PgPool) -> i64 {
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind("LKS")
            .bind("24AAAAA0000A1Z5")
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("P1")
    .bind("Party One")
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Inserts a silver buy trade with ref `S-{serial}`, `created_at` at unix micros `created_at`.
async fn trade(pool: &PgPool, party: i64, serial: i32, shape: Shape, created_at: i64) -> i64 {
    let (void, premium, mcx) = match shape {
        Shape::Awaiting => (false, None, Some(7_500_000_i64)),
        Shape::Void => (true, None, Some(7_500_000)),
        Shape::Priced => (false, Some(12_000_i64), Some(7_500_000)),
        Shape::NoMcx => (false, None, None),
    };
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         premium_paise, mcx_paise, tax_profile, price_state, serial, ref, void, source, trade_day, \
         created_at) \
         VALUES ('buy', 'regular', 'UNFIXED_MCX_LATER', $1, \
         (SELECT id FROM commodity WHERE code = 'silver'), 300000, $2, $3, '{}'::jsonb, \
         'OPEN_UNPRICED', $4, $5, $6, 'wa', DATE '2027-01-15', \
         to_timestamp(0) + $7 * interval '1 microsecond') RETURNING id",
    )
    .bind(party)
    .bind(premium)
    .bind(mcx)
    .bind(serial)
    .bind(format!("S-{serial}"))
    .bind(void)
    .bind(created_at)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Inserts an `outbox` row of `kind` in `state` with payload `{"trade_id":<trade_id>}`.
async fn outbox_for(pool: &PgPool, kind: &str, state: &str, trade_id: i64) {
    sqlx::query(
        "INSERT INTO outbox (kind, payload, state) \
         VALUES ($1, jsonb_build_object('trade_id', $2::bigint), $3)",
    )
    .bind(kind)
    .bind(trade_id)
    .bind(state)
    .execute(pool)
    .await
    .unwrap();
}

/// Inserts an `outbox` row of `kind` with the raw JSON `payload`.
async fn outbox_raw(pool: &PgPool, kind: &str, payload: &str) {
    sqlx::query("INSERT INTO outbox (kind, payload) VALUES ($1, $2::jsonb)")
        .bind(kind)
        .bind(payload)
        .execute(pool)
        .await
        .unwrap();
}

async fn rows(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

fn store(db: &TestDb) -> PgAwaitingPremium {
    PgAwaitingPremium::new(db.pool.clone())
}

/// `list` in a fresh test txn (rolled back), sorted by id.
async fn list(db: &TestDb) -> Vec<AwaitingTrade> {
    let mut tx = db.tx().await;
    let mut out = store(db).list(&mut tx).await.unwrap();
    out.sort_by_key(|t| t.id);
    out
}

fn awaiting(id: i64, serial: i32, created_at: i64, reminded: bool) -> AwaitingTrade {
    AwaitingTrade::new(
        TradeId::new(id),
        format!("S-{serial}"),
        UtcTime::from_unix_micros(created_at),
        reminded,
    )
}

#[tokio::test]
async fn pg_awaiting_lists_unpriced_trade_with_id_and_ref() {
    let Some(db) = test_db("aw_listed").await else {
        return;
    };
    let p = party(&db.pool).await;
    let id = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    trade(&db.pool, p, 2, Shape::Priced, T0).await;

    assert_eq!(list(&db).await, vec![awaiting(id, 1, T0, false)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_excludes_void_trades() {
    let Some(db) = test_db("aw_void").await else {
        return;
    };
    let p = party(&db.pool).await;
    trade(&db.pool, p, 1, Shape::Void, T0).await;
    let id = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;
    trade(&db.pool, p, 3, Shape::Void, T0 + MIN).await;
    trade(&db.pool, p, 4, Shape::Priced, T0).await;

    assert_eq!(list(&db).await, vec![awaiting(id, 2, T0, false)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_excludes_trades_with_premium() {
    let Some(db) = test_db("aw_priced").await else {
        return;
    };
    let p = party(&db.pool).await;
    trade(&db.pool, p, 1, Shape::Priced, T0).await;
    let id = trade(&db.pool, p, 2, Shape::Awaiting, T0 + MIN).await;

    assert_eq!(list(&db).await, vec![awaiting(id, 2, T0 + MIN, false)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_excludes_trades_without_mcx() {
    let Some(db) = test_db("aw_no_mcx").await else {
        return;
    };
    let p = party(&db.pool).await;
    trade(&db.pool, p, 1, Shape::NoMcx, T0).await;
    let id = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;

    assert_eq!(list(&db).await, vec![awaiting(id, 2, T0, false)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_waiting_since_is_created_at_to_the_microsecond() {
    let Some(db) = test_db("aw_since").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let b = trade(&db.pool, p, 2, Shape::Awaiting, T0 + 1).await;
    trade(&db.pool, p, 3, Shape::Priced, T0).await;

    let got = list(&db).await;
    assert_eq!(
        got,
        vec![awaiting(a, 1, T0, false), awaiting(b, 2, T0 + 1, false)]
    );
    assert_eq!(got[0].waiting_since.unix_micros(), T0);
    assert_eq!(got[1].waiting_since.unix_micros(), T0 + 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_unreminded_without_reminder_row() {
    let Some(db) = test_db("aw_unreminded").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let b = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;
    let priced = trade(&db.pool, p, 3, Shape::Priced, T0).await;
    // A reminder for a trade that is no longer awaiting does not mark the others.
    outbox_for(&db.pool, "reminder", "DONE", priced).await;

    assert_eq!(
        list(&db).await,
        vec![awaiting(a, 1, T0, false), awaiting(b, 2, T0, false)]
    );
    db.drop_schema().await;
}

/// One awaiting trade with a `reminder` row in `state`, one without: only the first is reminded.
async fn reminded_in_state(state: &str) {
    let Some(db) = test_db(&format!("aw_state_{}", state.to_lowercase())).await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let b = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;
    outbox_for(&db.pool, "reminder", state, a).await;

    assert_eq!(
        list(&db).await,
        vec![awaiting(a, 1, T0, true), awaiting(b, 2, T0, false)],
        "state {state}"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_new_reminder() {
    reminded_in_state("NEW").await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_claimed_reminder() {
    reminded_in_state("CLAIMED").await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_done_reminder() {
    reminded_in_state("DONE").await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_dead_reminder() {
    reminded_in_state("DEAD").await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_held_gated_reminder() {
    reminded_in_state("HELD_GATED").await;
}

#[tokio::test]
async fn pg_awaiting_reminded_by_held_expired_reminder() {
    reminded_in_state("HELD_EXPIRED").await;
}

#[tokio::test]
async fn pg_awaiting_reminder_for_other_trade_does_not_mark() {
    let Some(db) = test_db("aw_other_trade").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let b = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;
    outbox_for(&db.pool, "reminder", "NEW", b).await;
    // The same number as text, and an id that matches no trade, mark nothing.
    outbox_raw(&db.pool, "reminder", &format!(r#"{{"trade_id":"{a}"}}"#)).await;
    outbox_for(&db.pool, "reminder", "NEW", a + b + 100).await;

    assert_eq!(
        list(&db).await,
        vec![awaiting(a, 1, T0, false), awaiting(b, 2, T0, true)]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_other_kinds_and_odd_payloads_do_not_mark_or_fail() {
    let Some(db) = test_db("aw_other_kind").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let b = trade(&db.pool, p, 2, Shape::Awaiting, T0).await;
    outbox_for(&db.pool, "wa_reply", "NEW", a).await;
    outbox_for(&db.pool, "digest", "DONE", a).await;
    outbox_for(&db.pool, "reminder", "DONE", b).await;
    for odd in [
        r#"{"trade_id":"abc"}"#,
        r#"{"trade_id":null}"#,
        r#"{"trade_id":1.5}"#,
        r#"{"trade_id":{"id":1}}"#,
        r#"{"n":1}"#,
        "[1, 2]",
        r#""text""#,
        "null",
    ] {
        outbox_raw(&db.pool, "wa_reply", odd).await;
        outbox_raw(&db.pool, "reminder", odd).await;
    }

    assert_eq!(
        list(&db).await,
        vec![awaiting(a, 1, T0, false), awaiting(b, 2, T0, true)]
    );
    db.drop_schema().await;
}

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

#[tokio::test]
async fn pg_awaiting_run_pass_payload_marks_reminded_and_second_pass_queues_none() {
    let Some(db) = test_db("aw_run_pass").await else {
        return;
    };
    let p = party(&db.pool).await;
    let due = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    let young = trade(&db.pool, p, 2, Shape::Awaiting, T0 + 50 * MIN).await;
    trade(&db.pool, p, 3, Shape::Priced, T0).await;

    let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(T0 + 60 * MIN)));
    let mut settings = MockSettings::new();
    settings
        .expect_get()
        .returning(|_| Err(Error::new(ErrorCode::NotFound, "unset")));
    let queue = Queue::new(
        Arc::new(PgOutboxStore::new(db.outbox_pool.clone())),
        clock.clone(),
        Arc::new(NoJitter),
    );
    let pass = PremiumReminder::new(
        Arc::new(db.db()),
        Arc::new(settings),
        Arc::new(queue),
        clock,
        Arc::new(store(&db)),
    );
    let reminders = "SELECT count(*) FROM outbox WHERE kind = 'reminder'";

    assert_eq!(pass.run_pass().await.unwrap().queued, 1);
    assert_eq!(rows(&db.pool, reminders).await, 1);
    assert_eq!(
        list(&db).await,
        vec![
            awaiting(due, 1, T0, true),
            awaiting(young, 2, T0 + 50 * MIN, false)
        ]
    );

    assert_eq!(pass.run_pass().await.unwrap().queued, 0);
    assert_eq!(rows(&db.pool, reminders).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_list_writes_nothing() {
    let Some(db) = test_db("aw_read_only").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    trade(&db.pool, p, 2, Shape::Priced, T0).await;
    outbox_for(&db.pool, "reminder", "NEW", a).await;
    outbox_for(&db.pool, "wa_reply", "NEW", a).await;
    let counts = "SELECT (SELECT count(*) FROM trade) * 1000 + (SELECT count(*) FROM outbox)";
    let changed = "SELECT count(*) FROM outbox WHERE xmax::text <> '0'";
    let before = rows(&db.pool, counts).await;

    assert_eq!(list(&db).await, vec![awaiting(a, 1, T0, true)]);
    assert_eq!(list(&db).await, vec![awaiting(a, 1, T0, true)]);
    assert_eq!(rows(&db.pool, counts).await, before);
    assert_eq!(rows(&db.pool, changed).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_list_reads_outside_open_tx_and_tx_still_commits() {
    let Some(db) = test_db("aw_open_tx").await else {
        return;
    };
    let p = party(&db.pool).await;
    let a = trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    trade(&db.pool, p, 2, Shape::Priced, T0).await;
    let src = store(&db);

    let mut tx = db.tx().await;
    let staged = tx
        .execute(
            "INSERT INTO outbox (kind, payload) VALUES ('reminder', jsonb_build_object('trade_id', $1::bigint))",
            &[Param::I64(a)],
        )
        .await
        .unwrap();
    assert_eq!(staged, 1);
    // The read runs on the pool, outside the open txn: the staged row is not visible yet.
    assert_eq!(
        src.list(&mut tx).await.unwrap(),
        vec![awaiting(a, 1, T0, false)]
    );
    tx.commit().await.unwrap();

    assert_eq!(list(&db).await, vec![awaiting(a, 1, T0, true)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_awaiting_closed_pool_error_is_generic() {
    let name = "aw_closed";
    let Some(db) = test_db(name).await else {
        return;
    };
    let p = party(&db.pool).await;
    trade(&db.pool, p, 1, Shape::Awaiting, T0).await;
    db.outbox_pool.close().await;
    let src = PgAwaitingPremium::new(db.outbox_pool.clone());

    let mut tx = db.tx().await;
    let err = src.list(&mut tx).await.unwrap_err();
    assert!(
        matches!(err.code, ErrorCode::Internal | ErrorCode::Busy),
        "{err:?}"
    );
    let schema = format!("u2_00j_{name}_{}", std::process::id());
    for leak in [
        schema.as_str(),
        "SELECT",
        "select",
        "trade",
        "outbox",
        "closed",
    ] {
        assert!(!err.detail.contains(leak), "{leak}: {err:?}");
    }
    assert!(err.fields.is_empty(), "{err:?}");
    drop(tx);
    db.drop_schema().await;
}
