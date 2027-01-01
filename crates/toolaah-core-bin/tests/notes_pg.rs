#![cfg(feature = "postgres")]
//! CR-122 (D-602b): the real M38 slots. `wire::notes::wire` sets `NoteService` and `SettleService`
//! on a `PgDb` (evidence/U2.28/defects.md (b)-(d)).
//!
//! - Wiring, no database: on a lazy `PgDb` at an unreachable URL (as `pg_slots.rs`), both slots are
//!   set when both settle jids are good and no pool opens a connection; a missing or empty jid
//!   leaves `SettleService` unset and `NoteService` set.
//! - Router flow, test database: every `contracts/sql/NNNN_*.sql` on a fresh schema, `Deps` with
//!   the `PgDb`, `app::wire_all`, `Mode::Test` and the served `app::router`. `POST
//!   /v1/trades/{id}/qty-cut` opens the `settle_prem` ask, the ask is confirmed through the wired
//!   `SettleService` slot (no confirm route exists), then `GET /v1/settlements`, `GET /v1/notes` and
//!   SQL show the rows. Preconditions by bound SQL, each because no wired route creates it: legal
//!   entity, party, issuer, the priced trade with two unreleased allocations (receipt, bars) and the
//!   answer's `msg_claim`. Test doubles, each only where main has no impl: the `Read` port (marked
//!   mock), and in `Deps` the M04 settings (`MapSettings`; no Postgres `SettingRows`), the M21
//!   outbox mock and the M02 ledger double (no Postgres `Ledger`). The `PgDb` runs single_node
//!   (`standbys_needed = 0`) on a standalone PG16. Without `TOOLAAH_TEST_DB_URL` the flow prints
//!   `SKIP db`.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgConnection;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;
use toolaah_types::AskId;
use tower::ServiceExt;

const ACTOR: &str = "919800000001";
const BULLION: &str = "\"lks-bullion@g.us\"";
const DELIVERY: &str = "\"lks-delivery@g.us\"";

/// `default_issuer` and both settle jids; `None` leaves a key out.
fn settings(
    issuer: &'static str,
    bullion: Option<&'static str>,
    delivery: Option<&'static str>,
) -> MapSettings {
    let mut m = HashMap::from([("default_issuer", issuer)]);
    if let Some(v) = bullion {
        m.insert("fr60_bullion_jid", v);
    }
    if let Some(v) = delivery {
        m.insert("fr60_delivery_jid", v);
    }
    MapSettings(m)
}

/// `wire_all` on `pg` with `settings`, plus the `Read` mock, built in `Mode::Test`.
fn wired(pg: Arc<PgDb>, settings: MapSettings) -> AppState {
    let clock = clock();
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(settings),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(SeqLedger::default()),
        pg: Some(pg.clone()),
        units: None,
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg);
    app::wire_all(&mut b, &deps);
    b.set_read(Arc::new(MockRead::new()));
    b.mark_mock("Read");
    match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    }
}

/// A lazy `PgDb` on an unreachable URL: any connect at wire time would show as a pool connection.
fn lazy_pg() -> Arc<PgDb> {
    Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock(),
        )
        .unwrap(),
    )
}

#[tokio::test]
async fn notes_pg_both_jids_set_both_slots_with_no_io() {
    let pg = lazy_pg();
    let state = wired(pg.clone(), settings("1", Some(BULLION), Some(DELIVERY)));
    assert!(state.ports.note_service.is_some(), "NoteService");
    assert!(state.ports.settle_service.is_some(), "SettleService");
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

#[tokio::test]
async fn notes_pg_missing_bullion_jid_leaves_settle_unset() {
    let state = wired(lazy_pg(), settings("1", None, Some(DELIVERY)));
    assert!(state.ports.note_service.is_some(), "NoteService");
    assert!(state.ports.settle_service.is_none(), "SettleService");
}

#[tokio::test]
async fn notes_pg_empty_delivery_jid_leaves_settle_unset() {
    for bad in ["\"\"", "\"  \"", "", "42", "lks-delivery@g.us"] {
        let state = wired(lazy_pg(), settings("1", Some(BULLION), Some(bad)));
        assert!(state.ports.note_service.is_some(), "NoteService ({bad:?})");
        assert!(
            state.ports.settle_service.is_none(),
            "SettleService with fr60_delivery_jid {bad:?}"
        );
    }
}

/// No `PgDb` handle: both slots stay unset.
#[tokio::test]
async fn notes_pg_no_handle_leaves_both_unset() {
    let clock = clock();
    let deps = Deps {
        db: Arc::new(MockDb::new()),
        clock: clock.clone(),
        settings: Arc::new(settings("1", Some(BULLION), Some(DELIVERY))),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(SeqLedger::default()),
        pg: None,
        units: None,
    };
    let mut b = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    app::wire_all(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(state.ports.note_service.is_none());
    assert!(state.ports.settle_service.is_none());
}

// ---------------------------------------------------------------- router flow

/// Sends one request; the status and the JSON body (`Null` when empty).
async fn send(
    app: Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(b) => req
            .header("Content-Type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

async fn scalar(c: &mut PgConnection, sql: &'static str, bind: i64) -> i64 {
    sqlx::query_scalar(sql)
        .bind(bind)
        .fetch_one(c)
        .await
        .unwrap()
}

/// 30 kg at 1e-4 kg.
const PETI: i64 = 300_000;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notes_pg_qty_cut_confirm_settlement_and_note_through_the_router() {
    let Some(db) = full_db("cr122_notes").await else {
        return;
    };
    let mut c = db.connect().await;

    // Preconditions (bound SQL; no wired route creates these rows).
    let silver: i64 = sqlx::query_scalar("SELECT id FROM commodity WHERE code = $1")
        .bind("silver")
        .fetch_one(&mut c)
        .await
        .unwrap();
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind("CR-122 Pvt Ltd")
            .bind("24AAAAA0000A1Z5")
            .fetch_one(&mut c)
            .await
            .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("USHA")
    .bind("Usha Jewellers")
    .bind(le)
    .fetch_one(&mut c)
    .await
    .unwrap();
    let issuer: i64 = sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("LKS")
    .bind("24BBBBB0000B1Z5")
    .bind("26-27")
    .fetch_one(&mut c)
    .await
    .unwrap();
    // Sell 2 peti, sell net 153752 rupees/kg (MCX 153000 + premium 752), at version 3.
    let trade: i64 = sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         qty_packages, premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, \
         trade_day, version) VALUES ('sell', 'NORMAL', 'FIXED_MCX', $1, $2, $3, 2, $4, $5, \
         '{}'::jsonb, 'OPEN_PRICED', 42, 'T-42', 'ui', '2027-01-14'::date, 3) RETURNING id",
    )
    .bind(party)
    .bind(silver)
    .bind(2 * PETI)
    .bind(75_200_i64)
    .bind(15_300_000_i64)
    .fetch_one(&mut c)
    .await
    .unwrap();
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(&mut c)
    .await
    .unwrap();
    let mut allocs = Vec::new();
    for seq in 1..=2_i32 {
        let bar: i64 = sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, bar_no, brand, \
             supplier_party_id) VALUES ($1, 'L1', $2, $3, $4, $5, 'MMTC', $6) RETURNING id",
        )
        .bind(silver)
        .bind(seq)
        .bind(PETI)
        .bind(receipt)
        .bind(format!("CR122-{seq}"))
        .bind(party)
        .fetch_one(&mut c)
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
             VALUES ($1, $2, 'COMMITTED', '2027-01-16'::date) RETURNING id",
        )
        .bind(bar)
        .bind(trade)
        .fetch_one(&mut c)
        .await
        .unwrap();
        allocs.push(id);
    }
    let seq0 = scalar(&mut c, "SELECT last_seq FROM ledger_head WHERE id = $1", 1).await;

    let mut cfg = DbConfig::new(scoped_url(&db.schema));
    cfg.standbys_needed = 0;
    let pg = Arc::new(PgDb::new(cfg, clock()).unwrap());
    let issuer_text: &'static str = Box::leak(issuer.to_string().into_boxed_str());
    let state = wired(
        pg.clone(),
        settings(issuer_text, Some(BULLION), Some(DELIVERY)),
    );
    let router = app::router(&state).unwrap();

    // 1. Qty-cut 1 peti over HTTP: 202 with the settle_prem ask.
    let headers = [
        ("X-Source", "ui"),
        ("X-Actor", ACTOR),
        ("Idempotency-Key", "cr122-cut-1"),
    ];
    let (st, body) = send(
        router.clone(),
        "POST",
        &format!("/v1/trades/{trade}/qty-cut"),
        &headers,
        Some(json!({"qty": PETI.to_string(), "sqoff_mcx_paise": "15200000"})),
    )
    .await;
    println!("qty-cut: {st} {body}");
    assert_eq!(st, StatusCode::ACCEPTED, "{body}");
    let ask: i64 = body["ask"]["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(body["ask"]["q_no"], "Q-001", "{body}");

    // 2. Confirm through the wired slot; the answer's claim is the precondition the M27 Idem
    //    path would have written.
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ($1, 'IN_PROGRESS', 1, 1, now() + interval '60 seconds')",
    )
    .bind("cr122-confirm-1")
    .execute(&mut c)
    .await
    .unwrap();
    let mut ctx = WriteCtx::new(Source::Ui, ACTOR);
    ctx.msg_id = Some("cr122-confirm-1".to_owned());
    let svc = state.ports.settle_service.clone().unwrap();
    let (s, n) = svc
        .confirm(&ctx, AskId::new(ask), "73900".to_owned())
        .await
        .unwrap();
    let n = n.expect("diff 1013 rupees/kg x 30 kg gives a DN");
    println!(
        "confirm: settlement {} amount_rupee {}; note {} {:?} {:?} {:?}",
        s.id.get(),
        s.amount_rupee,
        n.id.get(),
        n.kind,
        n.status,
        n.note_number
    );
    assert_eq!(s.amount_rupee, 30_390);
    assert_eq!(n.kind, NoteKind::Dn);
    assert_eq!(n.status, NoteStatus::Issued);

    // 3. The reads over HTTP.
    let (st, body) = send(router.clone(), "GET", "/v1/settlements", &[], None).await;
    println!("GET /v1/settlements: {st} {body}");
    assert_eq!(st, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["id"], s.id.get());
    assert_eq!(rows[0]["trade_id"], trade);
    let (st, body) = send(router, "GET", "/v1/notes", &[], None).await;
    println!("GET /v1/notes: {st} {body}");
    assert_eq!(st, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["status"], "ISSUED");
    assert_eq!(rows[0]["settlement_id"], s.id.get());
    assert!(rows[0]["note_number"].as_str().is_some(), "{body}");

    // 4. SQL row checks.
    let checks: [(&str, &'static str, i64, i64); 9] = [
        (
            "settlement row",
            "SELECT count(*) FROM settlement WHERE trade_id = $1 AND amount_rupee = 30390",
            trade,
            1,
        ),
        (
            "ISSUED note with its number",
            "SELECT count(*) FROM note n JOIN note_number nn ON nn.note_id = n.id \
             WHERE n.settlement_id = $1 AND n.status = 'ISSUED' AND nn.state = 'ISSUED' \
             AND n.note_number IS NOT NULL",
            s.id.get(),
            1,
        ),
        (
            "trade.qty lowered, version + 1",
            "SELECT count(*) FROM trade WHERE id = $1 AND qty = 300000 AND version = 4",
            trade,
            1,
        ),
        (
            "newest allocation REVERSED, version + 1",
            "SELECT count(*) FROM allocation WHERE id = $1 AND state = 'REVERSED' AND version = 2",
            allocs[1],
            1,
        ),
        (
            "oldest allocation untouched",
            "SELECT count(*) FROM allocation WHERE id = $1 AND state = 'COMMITTED' AND version = 1",
            allocs[0],
            1,
        ),
        (
            "events settled + issued",
            "SELECT count(*) FROM event WHERE seq > $1 \
             AND action IN ('settlement.settled', 'note.issued')",
            seq0,
            2,
        ),
        (
            "wa_reply outbox row to LKS Delivery",
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'chat_jid' = 'lks-delivery@g.us' AND (payload->>'settlement_id')::bigint = $1",
            s.id.get(),
            1,
        ),
        (
            "ask ANSWERED",
            "SELECT count(*) FROM ask WHERE id = $1 AND state = 'ANSWERED' AND kind = 'settle_prem' \
             AND chat_jid = 'lks-bullion@g.us'",
            ask,
            1,
        ),
        (
            "answer claim DONE",
            "SELECT count(*) FROM msg_claim WHERE key = 'cr122-confirm-1' AND state = 'DONE' \
             AND (result->>'settlement_id')::bigint = $1",
            s.id.get(),
            1,
        ),
    ];
    for (what, sql, bind, want) in checks {
        let got = scalar(&mut c, sql, bind).await;
        println!("sql: {what}: {got}");
        assert_eq!(got, want, "{what}");
    }
    // The new events chain to the head: each prev_hash is the row before's hash, and the head
    // holds the last seq and hash.
    let rows: Vec<(i64, Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT seq, prev_hash, hash FROM event WHERE seq >= $1 ORDER BY seq")
            .bind(seq0)
            .fetch_all(&mut c)
            .await
            .unwrap();
    for pair in rows.windows(2) {
        assert_eq!(pair[1].1, pair[0].2, "event {} prev_hash", pair[1].0);
    }
    let (last_seq, last_hash): (i64, Vec<u8>) =
        sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1")
            .fetch_one(&mut c)
            .await
            .unwrap();
    let last = rows.last().unwrap();
    assert_eq!((last_seq, &last_hash), (last.0, &last.2));
    assert_eq!(last_seq, seq0 + 2);
    println!("sql: events chained to ledger_head: last_seq {last_seq}");

    drop(state);
    pg.writes().close().await;
    pg.reads().close().await;
    drop(c);
    db.drop_schema().await;
}
