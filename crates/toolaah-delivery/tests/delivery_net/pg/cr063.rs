//! CR-063 on a real schema: the 0218 net branch of `event_extra_short_settlement_guard()` (q2 for a
//! net `EXTRA_BILLED`: a net invoice line or an ISSUED `NET_EXTRA` note, 12-delta-v061-api.md §6),
//! the 0212 rules for every other event, the guard run as `toolaah_app`, and an age
//! sweep built from `ASK_EXPIRY_EXCLUDE_CARRY_SETTLE`. Each event INSERT runs in its own txn and is
//! rolled back, so `ux_event_net` and the ledger seq never get in the way.

use sqlx::{AssertSqlSafe, PgPool};
use toolaah_delivery::carry_settle_ask::ASK_EXPIRY_EXCLUDE_CARRY_SETTLE;
use toolaah_delivery::net_ask::{
    NO_INVOICE, NetEventKeys, NetMember, net_extra_billed_event, net_short_carry_fwd_event,
};
use toolaah_types::{Money, TradeId, Version};

use super::support::{Masters, TestDb, masters, peti, test_db, trade};
use crate::{AT, PETI, ctx};

const RATE: i64 = 9_050_000;
const NET_E4: i64 = 2_000;
const EVENT_INSERT_SQL: &str = "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (1, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'cr063', 'system', 'extra_short_settlement', $1, $2, $3::jsonb, 1)";

/// A schema with masters, trade 1 and its live extra net (+0.2 kg, AWAIT_FIX, one member).
struct Fx {
    t: TestDb,
    m: Masters,
    t1: i64,
    net: i64,
}

async fn fixture(t: TestDb) -> Fx {
    let m = masters(&t.pool).await;
    let t1 = trade(&t.pool, &m, PETI, 1).await;
    peti(&t.pool, &m, t1, PETI + NET_E4, "RELEASED", Some(m.do_old)).await;
    let mut c = t.pool.begin().await.unwrap();
    let net: i64 = sqlx::query_scalar(
        "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
         VALUES ($1, $2, 'sell', $3, $4, 1, 300000, 'AWAIT_FIX') RETURNING id",
    )
    .bind(m.do_old)
    .bind(m.party)
    .bind(m.silver)
    .bind(NET_E4)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
         VALUES ($1, $2, 1, 300000, $3, 0)",
    )
    .bind(net)
    .bind(t1)
    .bind(NET_E4)
    .execute(&mut *c)
    .await
    .unwrap();
    c.commit().await.unwrap();
    Fx { t, m, t1, net }
}

/// An unissued invoice of the issuer numbered `no`; returns its id.
async fn invoice(pool: &PgPool, m: &Masters, no: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current) \
         VALUES ($1, $2, '2026-27', 'RECEIVED', false) RETURNING id",
    )
    .bind(m.issuer)
    .bind(no)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The net's one invoice line (`amount_p`, no rate).
async fn net_line(pool: &PgPool, m: &Masters, net: i64) {
    let inv = invoice(pool, m, "INV-N").await;
    sqlx::query("INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ($1, $2, 181000)")
        .bind(inv)
        .bind(net)
        .execute(pool)
        .await
        .unwrap();
}

/// A per-trade line of `trade` at `rate`; returns `(invoice_id, invoice_line_id)`.
async fn trade_line(pool: &PgPool, m: &Masters, trade: i64, rate: i64) -> (i64, i64) {
    let inv = invoice(pool, m, "INV-T").await;
    let line = sqlx::query_scalar(
        "INSERT INTO invoice_line (invoice_id, trade_id, rate_paise) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(inv)
    .bind(trade)
    .bind(rate)
    .fetch_one(pool)
    .await
    .unwrap();
    (inv, line)
}

/// A DN of the net with `net_kind` in `status`.
async fn net_note(pool: &PgPool, m: &Masters, net: i64, net_kind: &str, status: &str) {
    sqlx::query(
        "INSERT INTO note (issuer_id, fy, kind, status, net_id, net_kind) \
         VALUES ($1, '2026-27', 'DN', $2, $3, $4)",
    )
    .bind(m.issuer)
    .bind(status)
    .bind(net)
    .bind(net_kind)
    .execute(pool)
    .await
    .unwrap();
}

fn keys(net: i64) -> NetEventKeys<'static> {
    NetEventKeys {
        net_id: net,
        inv_no: NO_INVOICE,
        petis: 1,
        net_e4: NET_E4,
    }
}

fn member(t1: i64) -> NetMember {
    NetMember {
        trade_id: TradeId::new(t1),
        version: Version::new(1),
    }
}

/// The U2.63 net `EXTRA_BILLED` `after` of member `t1`.
fn net_extra_after(t1: i64, net: i64) -> String {
    net_extra_billed_event(AT, &ctx(), member(t1), &keys(net), Money::from_paise(RATE))
        .unwrap()
        .after
        .unwrap()
}

/// Inserts one settlement event in its own txn and rolls it back; `Err((sqlstate, message))`.
async fn insert(
    pool: &PgPool,
    object_type: &str,
    object_id: &str,
    after: &str,
) -> Result<(), (String, String)> {
    let mut c = pool.begin().await.unwrap();
    let r = sqlx::query(EVENT_INSERT_SQL)
        .bind(object_type)
        .bind(object_id)
        .bind(after)
        .execute(&mut *c)
        .await;
    c.rollback().await.unwrap();
    match r {
        Ok(_) => Ok(()),
        Err(e) => {
            let db = e.as_database_error().unwrap();
            Err((db.code().unwrap().into_owned(), db.message().to_owned()))
        }
    }
}

async fn accepted(pool: &PgPool, trade: i64, after: &str) {
    if let Err(e) = insert(pool, "trade", &trade.to_string(), after).await {
        panic!("{after} rejected: {e:?}");
    }
}

/// P0001 with a message starting `prefix:`; returns the message.
async fn rejected(
    pool: &PgPool,
    object_type: &str,
    object_id: &str,
    after: &str,
    prefix: &str,
) -> String {
    let (code, msg) = insert(pool, object_type, object_id, after)
        .await
        .expect_err(after);
    assert_eq!(code, "P0001", "{after}: {msg}");
    assert!(msg.starts_with(&format!("{prefix}:")), "{after}: {msg}");
    msg
}

/// (a) A net `EXTRA_BILLED` with no net invoice line and no ISSUED `NET_EXTRA` note is P0001
/// `toolaah:fr162_net_extra_billed_line`.
#[tokio::test]
async fn cr063_net_extra_billed_without_proof_rejected() {
    let Some(t) = test_db("c63a").await else {
        return;
    };
    let f = fixture(t).await;
    let after = net_extra_after(f.t1, f.net);
    let msg = rejected(
        &f.t.pool,
        "trade",
        &f.t1.to_string(),
        &after,
        "toolaah:fr162_net_extra_billed_line",
    )
    .await;
    assert!(msg.contains(&format!("net {}", f.net)), "{msg}");
    f.t.drop_schema().await;
}

/// (b) Accepted when the net has its invoice line.
#[tokio::test]
async fn cr063_net_extra_billed_with_net_line_accepted() {
    let Some(t) = test_db("c63b").await else {
        return;
    };
    let f = fixture(t).await;
    net_line(&f.t.pool, &f.m, f.net).await;
    accepted(&f.t.pool, f.t1, &net_extra_after(f.t1, f.net)).await;
    f.t.drop_schema().await;
}

/// (c) Accepted when the only proof is an ISSUED `NET_EXTRA` note of the net.
#[tokio::test]
async fn cr063_net_extra_billed_with_issued_net_extra_note_accepted() {
    let Some(t) = test_db("c63c").await else {
        return;
    };
    let f = fixture(t).await;
    net_note(&f.t.pool, &f.m, f.net, "NET_EXTRA", "ISSUED").await;
    accepted(&f.t.pool, f.t1, &net_extra_after(f.t1, f.net)).await;
    f.t.drop_schema().await;
}

/// (d) A `NET_SHORT` note, or a `NET_EXTRA` note that is not ISSUED, is no proof.
#[tokio::test]
async fn cr063_net_short_or_unissued_note_is_not_proof() {
    let Some(t) = test_db("c63d").await else {
        return;
    };
    let f = fixture(t).await;
    let after = net_extra_after(f.t1, f.net);
    let oid = f.t1.to_string();
    net_note(&f.t.pool, &f.m, f.net, "NET_SHORT", "ISSUED").await;
    rejected(
        &f.t.pool,
        "trade",
        &oid,
        &after,
        "toolaah:fr162_net_extra_billed_line",
    )
    .await;
    for status in ["SUPERSEDED", "CANCELLED", "ADJUSTED"] {
        net_note(&f.t.pool, &f.m, f.net, "NET_EXTRA", status).await;
        rejected(
            &f.t.pool,
            "trade",
            &oid,
            &after,
            "toolaah:fr162_net_extra_billed_line",
        )
        .await;
    }
    f.t.drop_schema().await;
}

/// (e) Bad `rate_paise`, a string or negative `net_id`, or an invoice key on a net event is P0001
/// `toolaah:fr162_net_extra_billed_fields`, even with a net line present.
#[tokio::test]
async fn cr063_net_extra_billed_bad_fields_rejected() {
    let Some(t) = test_db("c63e").await else {
        return;
    };
    let f = fixture(t).await;
    net_line(&f.t.pool, &f.m, f.net).await;
    let n = f.net;
    let oid = f.t1.to_string();
    for after in [
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n}}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":0}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":-5}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":1.5}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":"{RATE}"}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":"{n}","rate_paise":{RATE}}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":-{n},"rate_paise":{RATE}}}"#),
        format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":{RATE},"invoice_id":1}}"#),
        format!(
            r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":{RATE},"invoice_line_id":1}}"#
        ),
    ] {
        rejected(
            &f.t.pool,
            "trade",
            &oid,
            &after,
            "toolaah:fr162_net_extra_billed_fields",
        )
        .await;
    }
    accepted(
        &f.t.pool,
        f.t1,
        &format!(r#"{{"kind":"EXTRA_BILLED","net_id":{n},"rate_paise":{RATE}}}"#),
    )
    .await;
    f.t.drop_schema().await;
}

/// (f) Per-trade `EXTRA_BILLED` keeps the 0212 rule and messages: accepted with its matching line,
/// otherwise `toolaah:fr162_extra_billed_line` / `_fields` with the 0212 text.
#[tokio::test]
async fn cr063_per_trade_extra_billed_keeps_0212_rule() {
    let Some(t) = test_db("c63f").await else {
        return;
    };
    let f = fixture(t).await;
    let (inv, line) = trade_line(&f.t.pool, &f.m, f.t1, RATE).await;
    let oid = f.t1.to_string();
    let per_trade = |rate: i64| {
        format!(
            r#"{{"kind":"EXTRA_BILLED","rate_paise":{rate},"invoice_id":{inv},"invoice_line_id":{line}}}"#
        )
    };
    accepted(&f.t.pool, f.t1, &per_trade(RATE)).await;
    let msg = rejected(
        &f.t.pool,
        "trade",
        &oid,
        &per_trade(RATE + 1),
        "toolaah:fr162_extra_billed_line",
    )
    .await;
    assert_eq!(
        msg,
        format!(
            "toolaah:fr162_extra_billed_line: no invoice line {line} of trade {} at rate {}",
            f.t1,
            RATE + 1
        )
    );
    let msg = rejected(
        &f.t.pool,
        "trade",
        &oid,
        &format!(r#"{{"kind":"EXTRA_BILLED","rate_paise":{RATE}}}"#),
        "toolaah:fr162_extra_billed_fields",
    )
    .await;
    assert_eq!(
        msg,
        "toolaah:fr162_extra_billed_fields: EXTRA_BILLED needs rate_paise > 0, invoice_id and invoice_line_id"
    );
    f.t.drop_schema().await;
}

/// (g) A net `SHORT_CARRY_FWD` shaped by `net_short_carry_fwd_event` is still accepted, with no
/// net proof; the other non-net-branch events keep their 0212 messages with or without `net_id`.
#[tokio::test]
async fn cr063_net_short_carry_fwd_and_other_kinds_keep_0212_rules() {
    let Some(t) = test_db("c63g").await else {
        return;
    };
    let f = fixture(t).await;
    let n = f.net;
    let oid = f.t1.to_string();
    let carry = net_short_carry_fwd_event(AT, &ctx(), member(f.t1), &keys(n), 2_000)
        .unwrap()
        .after
        .unwrap();
    accepted(&f.t.pool, f.t1, &carry).await;
    let msg = rejected(
        &f.t.pool,
        "trade",
        &oid,
        &format!(r#"{{"kind":"SHORT_CARRY_FWD","net_id":{n},"rate_paise":{RATE}}}"#),
        "toolaah:fr162_short_carry_fwd_fields",
    )
    .await;
    assert_eq!(
        msg,
        "toolaah:fr162_short_carry_fwd_fields: SHORT_CARRY_FWD has no rate_paise or invoice keys"
    );
    accepted(
        &f.t.pool,
        f.t1,
        &format!(r#"{{"kind":"SHORT_PRICE_DIFF","net_id":{n},"rate_paise":{RATE}}}"#),
    )
    .await;
    let msg = rejected(
        &f.t.pool,
        "trade",
        &oid,
        &format!(
            r#"{{"kind":"SHORT_PRICE_DIFF","net_id":{n},"rate_paise":{RATE},"invoice_id":1}}"#
        ),
        "toolaah:fr162_short_price_diff_fields",
    )
    .await;
    assert_eq!(
        msg,
        "toolaah:fr162_short_price_diff_fields: SHORT_PRICE_DIFF needs rate_paise > 0 and no invoice keys"
    );
    let msg = rejected(
        &f.t.pool,
        "trade",
        &oid,
        &format!(r#"{{"kind":"NET_BILLED","net_id":{n}}}"#),
        "toolaah:fr162_kind",
    )
    .await;
    assert_eq!(
        msg,
        "toolaah:fr162_kind: unknown extra_short_settlement kind NET_BILLED"
    );
    let msg = rejected(
        &f.t.pool,
        "delivery_net",
        &n.to_string(),
        &net_extra_after(f.t1, n),
        "toolaah:fr162_object",
    )
    .await;
    assert_eq!(
        msg,
        format!(
            "toolaah:fr162_object: an extra_short_settlement event is on a trade id (got delivery_net {n})"
        )
    );
    f.t.drop_schema().await;
}

/// (h) An age sweep built from the Rust exclusion leaves a 30-day-old OPEN `net_fix` (net-keyed) and
/// `carry_settle` ask OPEN and expires a 30-day-old OPEN `alias` ask.
#[tokio::test]
async fn cr063_age_sweep_leaves_net_fix_and_carry_settle_open() {
    let Some(t) = test_db("c63h").await else {
        return;
    };
    let f = fixture(t).await;
    for (q_no, kind, payload) in [
        ("Q-001", "net_fix", format!(r#"{{"net_id":{}}}"#, f.net)),
        (
            "Q-002",
            "carry_settle",
            format!(r#"{{"trade_id":{}}}"#, f.t1),
        ),
        ("Q-003", "alias", "{}".to_owned()),
    ] {
        sqlx::query(
            "INSERT INTO ask (q_no, kind, chat_jid, payload, state, created_at, updated_at) \
             VALUES ($1, $2, 'jid', $3::jsonb, 'OPEN', now() - interval '30 days', now() - interval '30 days')",
        )
        .bind(q_no)
        .bind(kind)
        .bind(payload)
        .execute(&f.t.pool)
        .await
        .unwrap();
    }
    let sweep = format!(
        "UPDATE ask SET state = 'EXPIRED', version = version + 1, updated_at = now() WHERE state = 'OPEN' AND created_at < now() - interval '1 day' {ASK_EXPIRY_EXCLUDE_CARRY_SETTLE}"
    );
    let n = sqlx::query(AssertSqlSafe(sweep))
        .execute(&f.t.pool)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 1);
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT kind, state FROM ask ORDER BY q_no")
        .fetch_all(&f.t.pool)
        .await
        .unwrap();
    assert_eq!(
        rows,
        [
            ("net_fix".to_owned(), "OPEN".to_owned()),
            ("carry_settle".to_owned(), "OPEN".to_owned()),
            ("alias".to_owned(), "EXPIRED".to_owned()),
        ]
    );
    f.t.drop_schema().await;
}

/// The guard as `toolaah_app`, which since 0220 holds SELECT, INSERT, UPDATE on `note` but not
/// DELETE. The guard is SECURITY DEFINER and reads as its owner, so the note proof does not depend
/// on the caller's grant on `note`, and a missing proof is the guard's P0001, not a privilege
/// error. Its `search_path` is pinned to its schema, `pg_temp` last. The URL's role (the
/// superuser) may `SET ROLE`; the test grants the app schema USAGE and `event` SELECT, INSERT.
#[tokio::test]
async fn cr063_note_proof_as_toolaah_app() {
    let Some(t) = test_db("c63app").await else {
        return;
    };
    let f = fixture(t).await;
    let (definer, config): (bool, Vec<String>) = sqlx::query_as(
        "SELECT prosecdef, proconfig FROM pg_proc WHERE oid = 'event_extra_short_settlement_guard'::regproc",
    )
    .fetch_one(&f.t.pool)
    .await
    .unwrap();
    assert!(definer);
    assert_eq!(config, [format!("search_path={}, pg_temp", f.t.schema)]);
    sqlx::raw_sql(AssertSqlSafe(format!(
        "GRANT USAGE ON SCHEMA {s} TO toolaah_app; GRANT SELECT, INSERT ON {s}.event TO toolaah_app",
        s = f.t.schema
    )))
    .execute(&f.t.pool)
    .await
    .unwrap();
    let after = net_extra_after(f.t1, f.net);
    let as_app = |after: String| {
        let pool = f.t.pool.clone();
        let oid = f.t1.to_string();
        async move {
            let mut c = pool.begin().await.unwrap();
            sqlx::query("SET LOCAL ROLE toolaah_app")
                .execute(&mut *c)
                .await
                .unwrap();
            let select: bool = sqlx::query_scalar("SELECT has_table_privilege('note', 'SELECT')")
                .fetch_one(&mut *c)
                .await
                .unwrap();
            assert!(select, "0220 grants toolaah_app SELECT on note");
            let delete: bool = sqlx::query_scalar("SELECT has_table_privilege('note', 'DELETE')")
                .fetch_one(&mut *c)
                .await
                .unwrap();
            assert!(!delete, "toolaah_app is not granted DELETE on note");
            let r = sqlx::query(EVENT_INSERT_SQL)
                .bind("trade")
                .bind(oid)
                .bind(after)
                .execute(&mut *c)
                .await
                .map(|_| ())
                .map_err(|e| {
                    let db = e.as_database_error().unwrap();
                    (db.code().unwrap().into_owned(), db.message().to_owned())
                });
            c.rollback().await.unwrap();
            r
        }
    };
    let (code, msg) = as_app(after.clone()).await.unwrap_err();
    assert_eq!(code, "P0001", "{msg}");
    assert!(
        msg.starts_with("toolaah:fr162_net_extra_billed_line:"),
        "{msg}"
    );
    net_note(&f.t.pool, &f.m, f.net, "NET_EXTRA", "ISSUED").await;
    as_app(after).await.unwrap();
    f.t.drop_schema().await;
}
