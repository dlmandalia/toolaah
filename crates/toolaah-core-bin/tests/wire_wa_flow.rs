#![cfg(feature = "postgres")]
//! CR-158 (D-638): the wired `WaFlow` (`InboundFlow` over `wire/apply_deal.rs`) mounts `/v1/wa/*`.
//!
//! Each case runs on a `full_db` schema (silver seeded as the one peti commodity) with `Deps` on the
//! real `PgDb`, the real M21 queue and the real `PgLedger` on that schema, and `MapSettings` holding
//! both FR-60 group jids. `wire::wa::wire` and `wire::wa_flow::wire` run on those `Deps`, the api's
//! `Read` / `Settings` mocks are added, and `app::router_with_bridge_token` serves the state with a
//! temp bridge token file. One party and its `party_alias` row ("Usha Jwels") are seeded by SQL.
//! Every request goes through that router, so every case fails (503 3004) with `WaFlow` unset. The
//! background deal task is awaited by polling `msg_claim` (wall time, bounded). Without
//! `TOOLAAH_TEST_DB_URL` each case prints `SKIP db` (a panic with `TOOLAAH_REQUIRE_PG=1`).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use common::*;
use serde_json::{Value, json};
use sqlx::PgConnection;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ledger::pg::PgLedger;
use toolaah_party::numbers_alias::normalize_alias;
use toolaah_ports::*;
use toolaah_types::EventSeq;
use tower::ServiceExt;

const TOKEN: &str = "cr158-bridge-token";
const BULLION_JID: &str = "120363000000000001@g.us";
const SENDER: &str = "919800000001@s.whatsapp.net";
const BOOKING: &str = "1 peti -400 Usha Jwels";

/// Held by each case: parallel `full_db` migrations on one database race on shared catalog rows.
static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A `Ledger` over `Deps.ledger` whose `append` is `INTERNAL` when `fail` is set.
struct FailLedger {
    inner: Arc<dyn Ledger>,
    fail: bool,
}

#[async_trait]
impl Ledger for FailLedger {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        if self.fail {
            return Err(Error::new(ErrorCode::Internal, "forced ledger failure"));
        }
        self.inner.append(tx, event).await
    }

    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        reverses: EventSeq,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        self.inner.reverse(tx, reverses, event).await
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        self.inner.verify_chain().await
    }
}

/// One wired, served app on its own schema.
struct Harness {
    db: TestDb,
    pg: Arc<PgDb>,
    router: Router,
    party: i64,
    silver: i64,
}

impl Harness {
    /// The app on a fresh `full_db` schema; `fail_ledger` makes every `append` fail. `None` (after
    /// `SKIP db`) without a test database.
    async fn new(name: &str, fail_ledger: bool) -> Option<Harness> {
        let db = full_db(name).await?;
        let clock = clock();
        let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
        let settings = MapSettings(HashMap::from([
            ("fr60_bullion_jid", "\"120363000000000001@g.us\""),
            ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
        ]));
        let dp = dep_ports(&db, clock.clone(), settings);
        let ledger = Arc::new(FailLedger {
            inner: Arc::new(PgLedger::new(pg.reads().clone())),
            fail: fail_ledger,
        });
        let deps = Deps {
            db: pg.clone(),
            clock: clock.clone(),
            settings: dp.settings,
            outbox: dp.outbox,
            ledger,
            pg: Some(pg.clone()),
            units: None,
        };
        let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        wire::wa::wire(&mut b, &deps);
        wire::wa_flow::wire(&mut b, &deps);
        b.set_read(Arc::new(MockRead::new()));
        b.set_settings(Arc::new(MockSettings::new()));
        b.mark_mock("Read");
        b.mark_mock("Settings");
        let state = b.build(Mode::Test).unwrap();
        let path = token_file(name);
        let router = match app::router_with_bridge_token(&state, &path) {
            Ok(r) => r,
            Err(e) => panic!("router failed: exit {}: {e}", e.exit_code()),
        };
        std::fs::remove_file(&path).unwrap();

        let mut c = db.connect().await;
        let entity: i64 = sqlx::query_scalar(
            "INSERT INTO legal_entity (name, gstin) VALUES ('Usha Ltd', '27AAAAA0000A1Z5') \
             RETURNING id",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        let party: i64 = sqlx::query_scalar(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('USHA', 'Usha Jwels', $1) RETURNING id",
        )
        .bind(entity)
        .fetch_one(&mut c)
        .await
        .unwrap();
        sqlx::query("INSERT INTO party_alias (party_id, alias_norm) VALUES ($1, $2)")
            .bind(party)
            .bind(normalize_alias("Usha Jwels"))
            .execute(&mut c)
            .await
            .unwrap();
        let silver: i64 = sqlx::query_scalar("SELECT id FROM commodity WHERE code = 'silver'")
            .fetch_one(&mut c)
            .await
            .unwrap();
        Some(Harness {
            db,
            pg,
            router,
            party,
            silver,
        })
    }

    async fn conn(&self) -> PgConnection {
        self.db.connect().await
    }

    /// `method path` with `headers` and `body`; the status and the JSON body (`Null` if none).
    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, Value) {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let req = req.body(Body::from(body.to_owned())).unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// `POST /v1/wa/inbound` of `text` in the bullion group as `msg_id`, with `bearer`.
    async fn inbound_as(&self, bearer: Option<&str>, msg_id: &str, text: &str) -> (u16, Value) {
        let auth = bearer.map(|b| format!("Bearer {b}"));
        let mut h = vec![
            ("Idempotency-Key", msg_id),
            ("X-Elapsed-Ms", "40"),
            ("X-Budget-Ms", "8000"),
        ];
        if let Some(auth) = &auth {
            h.push(("Authorization", auth.as_str()));
        }
        let body = json!({
            "msg_id": msg_id,
            "chat_jid": BULLION_JID,
            "sender": SENDER,
            "ts": "2027-01-15T03:00:00Z",
            "text": text,
            "edited": false,
        })
        .to_string();
        self.send("POST", "/v1/wa/inbound", &h, &body).await
    }

    /// `inbound_as` with the right bearer: 202 with `eyes`, then the claim's `http_status` once
    /// it is DONE.
    async fn inbound(&self, msg_id: &str, text: &str) -> i32 {
        let (status, body) = self.inbound_as(Some(TOKEN), msg_id, text).await;
        assert_eq!(status, 202, "{msg_id}: {body}");
        assert_eq!(
            body,
            json!({"state": "IN_PROGRESS", "eyes": true}),
            "{msg_id}"
        );
        self.done_status(msg_id).await
    }

    /// `GET /v1/wa/outbox?wait_ms=0` with `bearer`.
    async fn outbox_as(&self, bearer: Option<&str>) -> (u16, Value) {
        let auth = bearer.map(|b| format!("Bearer {b}"));
        let h: Vec<(&str, &str)> = auth.iter().map(|a| ("Authorization", a.as_str())).collect();
        self.send("GET", "/v1/wa/outbox?wait_ms=0", &h, "").await
    }

    /// The claim's `http_status` once `msg_claim` is DONE (polled for at most 10 s).
    async fn done_status(&self, msg_id: &str) -> i32 {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let mut c = self.conn().await;
            let row: Option<(String, Option<i32>)> =
                sqlx::query_as("SELECT state, http_status FROM msg_claim WHERE key = $1")
                    .bind(msg_id)
                    .fetch_optional(&mut c)
                    .await
                    .unwrap();
            if let Some((state, status)) = &row
                && state == "DONE"
            {
                return status.expect("a DONE claim has an http_status");
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{msg_id}: claim not DONE: {row:?}"
            );
            tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(20)).await;
        }
    }

    async fn count(&self, sql: &'static str, msg_id: &str) -> i64 {
        let mut c = self.conn().await;
        sqlx::query_scalar(sql)
            .bind(msg_id)
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    async fn total(&self, sql: &'static str) -> i64 {
        let mut c = self.conn().await;
        sqlx::query_scalar(sql).fetch_one(&mut c).await.unwrap()
    }

    async fn trades(&self, msg_id: &str) -> i64 {
        self.count("SELECT count(*) FROM trade WHERE src_msg_id = $1", msg_id)
            .await
    }

    async fn reacts(&self, msg_id: &str) -> i64 {
        self.count(
            "SELECT count(*) FROM outbox WHERE kind = 'wa_react' AND payload->>'reply_to' = $1",
            msg_id,
        )
        .await
    }

    async fn replies(&self, msg_id: &str) -> i64 {
        self.count(
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' AND payload->>'reply_to' = $1",
            msg_id,
        )
        .await
    }

    async fn events(&self, msg_id: &str) -> i64 {
        self.count("SELECT count(*) FROM event WHERE msg_id = $1", msg_id)
            .await
    }

    /// No trade, `wa_react` or event for `msg_id`, and exactly one `wa_reply` group note.
    async fn assert_wrote_only_note(&self, msg_id: &str) {
        assert_eq!(self.trades(msg_id).await, 0, "{msg_id}: no trade");
        assert_eq!(self.reacts(msg_id).await, 0, "{msg_id}: no wa_react");
        assert_eq!(self.events(msg_id).await, 0, "{msg_id}: no event");
        assert_eq!(self.replies(msg_id).await, 1, "{msg_id}: one wa_reply note");
    }

    async fn close(self) {
        self.pg.writes().close().await;
        self.pg.reads().close().await;
        self.pg.outbox().close().await;
        self.db.drop_schema().await;
    }
}

/// A temp bridge token file for `name` holding [`TOKEN`].
fn token_file(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("cr158-{name}-{}", std::process::id()));
    std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
    path
}

/// AC3: the outbox answers 200 (not 503 3004) with the right bearer, hands out a due `wa_reply`
/// reminder row, and its ack sets it DONE; a missing or wrong bearer is 401 on both routes.
#[tokio::test]
async fn wire_wa_flow_outbox_reminder_and_ack() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_outbox", false).await else {
        return;
    };
    let (status, body) = h.outbox_as(Some(TOKEN)).await;
    assert_eq!((status, &body["items"]), (200, &json!([])), "{body}");

    let mut c = h.conn().await;
    let text = "Premium pending for T-0001: waiting 30 min.";
    let reminder: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, due_at) \
         VALUES ('wa_reply', $1::jsonb, now() - interval '1 s') RETURNING id",
    )
    .bind(json!({"chat_jid": BULLION_JID, "reply_to": null, "text": text}).to_string())
    .fetch_one(&mut c)
    .await
    .unwrap();
    let (status, body) = h.outbox_as(Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    let items = body["items"].as_array().unwrap();
    let item = items
        .iter()
        .find(|i| i["id"] == json!(reminder))
        .unwrap_or_else(|| panic!("reminder row {reminder} not handed out: {body}"));
    assert_eq!(item["kind"], "reply");
    assert_eq!(item["chat_jid"], BULLION_JID);
    assert_eq!(item["text"], text);

    let ack = json!({
        "gowa_msg_id": "gowa-1",
        "sent_at": "2027-01-15T03:00:02Z",
        "t0": "2027-01-15T03:00:00Z",
        "t1": "2027-01-15T03:00:00.100Z",
        "t7": "2027-01-15T03:00:02Z",
    })
    .to_string();
    let auth = format!("Bearer {TOKEN}");
    let path = format!("/v1/wa/outbox/{reminder}/ack");
    let hdrs = [
        ("Authorization", auth.as_str()),
        ("Idempotency-Key", "ack-cr158"),
    ];
    let (status, body) = h.send("POST", &path, &hdrs, &ack).await;
    assert_eq!(status, 200, "{body}");
    let state: String = sqlx::query_scalar("SELECT state FROM outbox WHERE id = $1")
        .bind(reminder)
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(state, "DONE");

    for bearer in [None, Some("wrong-token")] {
        let (status, body) = h.outbox_as(bearer).await;
        assert_eq!(status, 401, "outbox, bearer {bearer:?}: {body}");
        let (status, body) = h.inbound_as(bearer, "m-cr158-auth", BOOKING).await;
        assert_eq!(status, 401, "inbound, bearer {bearer:?}: {body}");
    }
    assert_eq!(
        h.count(
            "SELECT count(*) FROM msg_claim WHERE key = $1",
            "m-cr158-auth"
        )
        .await,
        0
    );
    drop(c);
    h.close().await;
}

/// AC4: a peti booking writes one trade, the 👍 `wa_react` row, the `trade.create` event and the
/// claim DONE 200 together, and no `wa_reply`.
#[tokio::test]
async fn wire_wa_flow_booking_writes_trade_react_event_and_done() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_booking", false).await else {
        return;
    };
    let msg = "m-cr158-book";
    assert_eq!(h.inbound(msg, BOOKING).await, 200);

    let mut c = h.conn().await;
    type Row = (
        i64,
        i64,
        i64,
        i64,
        Option<i64>,
        String,
        String,
        String,
        String,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, commodity_id, counterparty_id, qty, premium_paise, side, pricing_type, \
             trade_type, source FROM trade WHERE src_msg_id = $1",
    )
    .bind(msg)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "exactly one trade: {rows:?}");
    let (id, commodity, party, qty, premium, side, pricing, trade_type, source) = rows[0].clone();
    assert_eq!(
        (commodity, party, qty, premium),
        (h.silver, h.party, 300_000, Some(-40_000))
    );
    assert_eq!(
        (
            side.as_str(),
            pricing.as_str(),
            trade_type.as_str(),
            source.as_str()
        ),
        ("sell", "UNFIXED_MCX_LATER", "NORMAL", "wa")
    );
    assert_eq!(
        h.total("SELECT count(*) FROM trade").await,
        1,
        "no other trade"
    );

    let payloads: Vec<String> = sqlx::query_scalar(
        "SELECT payload::text FROM outbox WHERE kind = 'wa_react' AND payload->>'reply_to' = $1",
    )
    .bind(msg)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(payloads.len(), 1, "{payloads:?}");
    let react: Value = serde_json::from_str(&payloads[0]).unwrap();
    assert_eq!(
        react,
        json!({"chat_jid": BULLION_JID, "reply_to": msg, "emoji": "👍"})
    );

    let events: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT action, object_type, msg_id FROM event WHERE object_id = $1::bigint::text",
    )
    .bind(id)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(
        events,
        [("trade.create".into(), "trade".into(), Some(msg.into()))]
    );
    assert_eq!(h.replies(msg).await, 0, "no wa_reply");
    drop(c);
    h.close().await;
}

/// CR-159: a 1 and a 3 peti booking store their peti count in `trade.qty_packages` and
/// `peti × 30 kg` in `qty`; the `trade.create` after-image carries the same count.
#[tokio::test]
async fn wire_wa_flow_booking_stores_peti_count() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr159_pkgs", false).await else {
        return;
    };
    let mut c = h.conn().await;
    for (msg, text, pkgs, qty) in [
        ("m-cr159-one", BOOKING, 1, 300_000),
        ("m-cr159-three", "3 peti -400 Usha Jwels", 3, 900_000),
    ] {
        assert_eq!(h.inbound(msg, text).await, 200, "{text}");
        let rows: Vec<(i64, Option<i64>, i64)> =
            sqlx::query_as("SELECT id, qty_packages, qty FROM trade WHERE src_msg_id = $1")
                .bind(msg)
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert_eq!(rows.len(), 1, "{text}: exactly one trade: {rows:?}");
        let (id, stored, stored_qty) = rows[0];
        assert_eq!((stored, stored_qty), (Some(pkgs), qty), "{text}");
        let after: String = sqlx::query_scalar(
            "SELECT after->>'qty_packages' FROM event \
             WHERE action = 'trade.create' AND object_id = $1::bigint::text",
        )
        .bind(id)
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert_eq!(after, pkgs.to_string(), "{text}: after-image");
    }
    drop(c);
    h.close().await;
}

/// AC5: the ledger `append` fails after the trade INSERT and the outbox row: nothing of the deal
/// is committed, and `InboundFlow` closes the claim with 500 and one group note.
#[tokio::test]
async fn wire_wa_flow_forced_failure_commits_nothing() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_fail", true).await else {
        return;
    };
    let msg = "m-cr158-fail";
    assert_eq!(h.inbound(msg, BOOKING).await, 500);
    h.assert_wrote_only_note(msg).await;
    h.close().await;
}

/// AC6 to AC8: an unknown party, a `fix` and a `cancel` each write no trade, `wa_react` or event;
/// the claim is DONE 422 with one group note.
#[tokio::test]
async fn wire_wa_flow_unknown_party_fix_and_cancel_write_nothing() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_refuse", false).await else {
        return;
    };
    for (msg, text) in [
        ("m-cr158-nobody", "1 peti -400 Nobody Here"),
        ("m-cr158-fix", "mcx price 151982"),
        ("m-cr158-cancel", "cancel Usha Jwels 2 peti"),
    ] {
        assert_eq!(h.inbound(msg, text).await, 422, "{text}");
        h.assert_wrote_only_note(msg).await;
    }
    assert_eq!(h.total("SELECT count(*) FROM trade").await, 0);
    h.close().await;
}

/// AC9: the same booking again on the same trade day under a new msg_id is `DUPLICATE_HELD`: still
/// one trade, no new `wa_react` or event, the claim DONE 409 with one group note.
#[tokio::test]
async fn wire_wa_flow_duplicate_writes_nothing() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_dup", false).await else {
        return;
    };
    assert_eq!(h.inbound("m-cr158-first", BOOKING).await, 200);
    let msg = "m-cr158-again";
    assert_eq!(h.inbound(msg, BOOKING).await, 409);
    h.assert_wrote_only_note(msg).await;
    assert_eq!(h.total("SELECT count(*) FROM trade").await, 1);
    assert_eq!(
        h.total("SELECT count(*) FROM outbox WHERE kind = 'wa_react'")
            .await,
        1
    );
    assert_eq!(
        h.total("SELECT count(*) FROM event WHERE action = 'trade.create'")
            .await,
        1
    );
    h.close().await;
}
