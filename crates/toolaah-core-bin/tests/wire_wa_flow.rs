#![cfg(feature = "postgres")]
//! CR-158 (D-638): the wired `WaFlow` (`InboundFlow` over `wire/apply_deal.rs`) mounts `/v1/wa/*`.
//!
//! Each case runs on a `full_db` schema (silver seeded as the one peti commodity) with `Deps` on the
//! real `PgDb` (single_node, `standbys_needed = 0`, on a standalone PG16), the real M21 queue and the real `PgLedger` on that schema, and `MapSettings` holding
//! both FR-60 group jids. `wire::wa::wire` and `wire::wa_flow::wire` run on those `Deps`, the api's
//! `Read` / `Settings` mocks are added, and `app::router_with_bridge_token` serves the state with a
//! temp bridge token file. One party and its `party_alias` row ("Usha Jwels") are seeded by SQL.
//! Every request goes through that router, so every case fails (503 3004) with `WaFlow` unset. The
//! background deal task is awaited by polling `msg_claim` (wall time, bounded). Without
//! `TOOLAAH_TEST_DB_URL` each case prints `SKIP db` (a panic with `TOOLAAH_REQUIRE_PG=1`).
//!
//! CR-165: the `cr165_*` cases also run `wire::notes::wire` (the real M38 `Settle` on the schema,
//! reached by the WA flow through the late `SettleService`), with an issuer row and
//! `default_issuer` set, and seed one priced sell trade by SQL. A WA qty cut from X opens the
//! `settle_prem` ask; Y's reply then settles it or, when it is not a premium, writes nothing.
//!
//! CR-166 (D-646): the bridge's part is played through the router: `GET /v1/wa/outbox` hands the
//! question row out (`CLAIMED`) and `POST /v1/wa/outbox/{id}/ack` acks it with a known GOWA id,
//! which Y's reply then quotes. The `cr166_*` cases check that a reply settles only the ask whose
//! question was sent with the replied-to id, and that a reply posted before that ack still settles
//! it once the ack lands.
//!
//! CR-175: the `cr175_*` cases set `ai.chain.wa_intent` and, for the AI case, the ai-adapter URL to
//! a local TCP listener that answers one `POST /v1/extract` with a booking. With the URL, the
//! wired flow sends an unreadable text to it and applies the answer (one trade, 👀 and 👍); with
//! no URL the same text is chat.
//!
//! CR-176: the `cr176_*` cases set an issuer row and `default_issuer` (so the flow gets the M20
//! `Asks` through `with_asks`) and play the golden top-up, fix and bare-number shapes: `N more`
//! and `Total N` quoting a booking made through the same router, an MCX fix quoting one, and a bare
//! number. A case without `default_issuer` checks that the flow then opens no ask.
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
const DELIVERY_JID: &str = "120363000000000002@g.us";
/// CR-165 cut sender X and premium confirmer Y.
const X: &str = "919800000101@s.whatsapp.net";
const Y: &str = "919800000102@s.whatsapp.net";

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
        Harness::open(name, fail_ledger, false, false, None).await
    }

    /// `new` plus `wire::notes::wire` and an issuer as `default_issuer` (CR-165).
    async fn with_settle(name: &str) -> Option<Harness> {
        Harness::open(name, false, true, true, None).await
    }

    /// `new` with `ai.chain.wa_intent` set to the mock provider and, when `url` is set, the
    /// ai-adapter URL (CR-175).
    async fn with_ai(name: &str, url: Option<&str>) -> Option<Harness> {
        Harness::open(name, false, false, false, Some(url)).await
    }

    /// `new` plus an issuer as `default_issuer`, so the flow has `with_asks` (CR-176).
    async fn with_asks(name: &str) -> Option<Harness> {
        Harness::open(name, false, true, false, None).await
    }

    async fn open(
        name: &str,
        fail_ledger: bool,
        issuer: bool,
        settle: bool,
        ai: Option<Option<&str>>,
    ) -> Option<Harness> {
        let db = full_db(name).await?;
        let clock = clock();
        let mut cfg = DbConfig::new(scoped_url(&db.schema));
        cfg.standbys_needed = 0;
        let pg = Arc::new(PgDb::new(cfg, clock.clone()).unwrap());
        let mut settings = HashMap::from([
            ("fr60_bullion_jid", "\"120363000000000001@g.us\""),
            ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
        ]);
        if issuer {
            let mut c = db.connect().await;
            let issuer: i64 = sqlx::query_scalar(
                "INSERT INTO issuer (legal_co, gstin, fy_series) \
                 VALUES ('LKS', '24BBBBB0000B1Z5', '26-27') RETURNING id",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            settings.insert(
                "default_issuer",
                Box::leak(issuer.to_string().into_boxed_str()),
            );
        }
        if ai.is_some() {
            settings.insert("ai.chain.wa_intent", AI_CHAIN);
        }
        let settings = MapSettings(settings);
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
        if let Some(Some(url)) = ai {
            b.set_ai_adapter_url(url);
        }
        wire::wa::wire(&mut b, &deps);
        wire::wa_flow::wire(&mut b, &deps);
        if settle {
            wire::notes::wire(&mut b, &deps);
        }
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
        self.post_inbound(bearer, msg_id, text, SENDER, None).await
    }

    /// `POST /v1/wa/inbound` of `text` from `sender` in the bullion group as `msg_id`, replying
    /// to `reply_to` when set, with `bearer`.
    async fn post_inbound(
        &self,
        bearer: Option<&str>,
        msg_id: &str,
        text: &str,
        sender: &str,
        reply_to: Option<&str>,
    ) -> (u16, Value) {
        let auth = bearer.map(|b| format!("Bearer {b}"));
        let mut h = vec![
            ("Idempotency-Key", msg_id),
            ("X-Elapsed-Ms", "40"),
            ("X-Budget-Ms", "8000"),
        ];
        if let Some(auth) = &auth {
            h.push(("Authorization", auth.as_str()));
        }
        let mut body = json!({
            "msg_id": msg_id,
            "chat_jid": BULLION_JID,
            "sender": sender,
            "ts": "2027-01-15T03:00:00Z",
            "text": text,
            "edited": false,
        });
        if let Some(reply_to) = reply_to {
            body["reply_to_msg_id"] = json!(reply_to);
        }
        let body = body.to_string();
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
        self.done(msg_id)
            .await
            .expect("a DONE claim has an http_status")
    }

    /// The claim's `http_status`, which may be NULL, once `msg_claim` is DONE (polled for at most
    /// 10 s).
    async fn done(&self, msg_id: &str) -> Option<i32> {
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
                return *status;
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

/// AC6 to AC8: an unknown party and a `cancel` each write no trade, `wa_react` or event; the
/// claim is DONE 422 with one group note. CR-176: a `fix` that quotes nothing and names no party
/// is `AMBIGUOUS`; with no `Asks` (no `default_issuer`) it is DONE 200 with no write and no reply.
#[tokio::test]
async fn wire_wa_flow_unknown_party_fix_and_cancel_write_nothing() {
    let _g = DB.lock().await;
    let Some(h) = Harness::new("cr158_refuse", false).await else {
        return;
    };
    for (msg, text) in [
        ("m-cr158-nobody", "1 peti -400 Nobody Here"),
        ("m-cr158-cancel", "cancel Usha Jwels 2 peti"),
    ] {
        assert_eq!(h.inbound(msg, text).await, 422, "{text}");
        h.assert_wrote_only_note(msg).await;
    }
    let msg = "m-cr158-fix";
    assert_eq!(h.inbound(msg, "mcx price 151982").await, 200);
    assert_eq!(h.trades(msg).await, 0);
    assert_eq!(h.reacts(msg).await, 0);
    assert_eq!(h.events(msg).await, 0);
    assert_eq!(h.replies(msg).await, 0);
    assert_eq!(h.total("SELECT count(*) FROM ask").await, 0);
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

/// The chain the CR-175 cases set (the test stack's mock provider).
const AI_CHAIN: &str = r#"[{"provider":"mock","cap_ms":null}]"#;
/// A booking the code parser cannot read at all (`ParseErr::Unknown`).
const UNREADABLE: &str = "Usha Jwels ko ek peti, -400 lagao";

/// A one-shot ai-adapter: accepts one connection, reads one `POST /v1/extract` and answers it with
/// `answer` as `json` (status `ok`, provider `mock`). The request line and body come back on the
/// handle.
async fn one_extract(answer: Value) -> (String, tokio::task::JoinHandle<(String, String)>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let (head_end, len) = loop {
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "connection closed before the request was read");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..i]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                break (i + 4, len);
            }
        };
        while buf.len() < head_end + len {
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "connection closed before the body was read");
            buf.extend_from_slice(&chunk[..n]);
        }
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let line = head.lines().next().unwrap_or_default().to_owned();
        let body = String::from_utf8_lossy(&buf[head_end..head_end + len]).into_owned();
        let res = json!({
            "status": "ok",
            "json": answer,
            "provider": "mock",
            "model": "fixture",
            "latency_ms": 800,
            "queue_ms": 0,
            "attempts": [{"provider": "mock", "outcome": "ok", "ms": 800}],
        })
        .to_string();
        let out = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{res}",
            res.len()
        );
        sock.write_all(out.as_bytes()).await.unwrap();
        sock.shutdown().await.unwrap();
        (line, body)
    });
    (url, task)
}

/// A job A booking answer for 1 peti at -400 to "Usha Jwels".
fn usha_booking() -> Value {
    json!({
        "kind": "booking",
        "side": "sell",
        "party_raw": "Usha Jwels",
        "party_match": null,
        "commodity": "silver",
        "qty": null,
        "unit": null,
        "peti": 1,
        "premium": "-40000",
        "mcx": null,
        "gst_incl_price": null,
        "price_type": null,
        "fix_lines": [],
        "total_mode": null,
        "delivery_hint": null,
        "is_limit_order": false,
        "reply_to_msg_id": null,
        "confidence": 1.0,
        "unsure_fields": [],
    })
}

/// CR-175 AC3/AC5: with the ai-adapter URL set, the wired flow sends an unreadable bullion text to
/// `/v1/extract` (job `wa_intent`, the msg id as claim key) and applies the booking it gets back:
/// one trade, one 👀 and one 👍 `wa_react`, the claim DONE 200, no `wa_reply`.
#[tokio::test]
async fn cr175_wired_ai_fallback_applies_the_answer() {
    let _g = DB.lock().await;
    let (url, adapter) = one_extract(usha_booking()).await;
    let Some(h) = Harness::with_ai("cr175_ai", Some(&url)).await else {
        return;
    };
    let msg = "m-cr175-ai";
    assert_eq!(h.wa(msg, UNREADABLE, SENDER, None).await, Some(200));
    let (line, body) = adapter.await.unwrap();
    assert!(line.starts_with("POST /v1/extract "), "{line}");
    let req: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(req["job"], "wa_intent");
    assert_eq!(req["prompt_ver"], "p1");
    assert_eq!(req["schema_ver"], "s1");
    assert_eq!(req["input"], json!({"text": UNREADABLE}));
    assert_eq!(req["ctx"], json!({}));
    assert_eq!(req["chain"], json!([{"provider": "mock", "cap_ms": null}]));
    assert_eq!(req["claim_key"], msg);
    assert_eq!(req["attempt_id"], 1);

    let mut c = h.conn().await;
    let rows: Vec<(i64, i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT counterparty_id, qty, premium_paise, side FROM trade WHERE src_msg_id = $1",
    )
    .bind(msg)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(h.party, PETI, Some(-40_000), "sell".to_owned())]
    );
    let emojis: Vec<String> = sqlx::query_scalar(
        "SELECT payload->>'emoji' FROM outbox WHERE kind = 'wa_react' \
         AND payload->>'reply_to' = $1 ORDER BY id",
    )
    .bind(msg)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(emojis, ["👀", "👍"]);
    assert_eq!(h.replies(msg).await, 0, "no wa_reply");
    drop(c);
    h.close().await;
}

/// CR-175 AC5: with no ai-adapter URL (the chain is set) the same text is chat: DONE 200, no
/// trade, no reaction, no reply.
#[tokio::test]
async fn cr175_wired_without_ai_url_is_chat() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_ai("cr175_no_ai", None).await else {
        return;
    };
    let msg = "m-cr175-chat";
    assert_eq!(h.wa(msg, UNREADABLE, SENDER, None).await, Some(200));
    assert_eq!(h.trades(msg).await, 0);
    assert_eq!(h.reacts(msg).await, 0);
    assert_eq!(h.replies(msg).await, 0);
    h.close().await;
}

/// One silver peti.
const PETI: i64 = 300_000;
/// The sq-off MCX of the CR-165 cut, rupees per kg (GC-16).
const CUT_TEXT_TAIL: &str = "cut 35 kg, squared off mcx 152439";

impl Harness {
    /// A priced sell of 2 peti (sell net 153752 rupees/kg: MCX 153000 + premium 752) at version 3,
    /// with its `T-<id>` ref; the id and the ref.
    async fn seed_sale(&self) -> (i64, String) {
        let mut c = self.conn().await;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, \
             qty, qty_packages, premium_paise, mcx_paise, tax_profile, price_state, serial, ref, \
             source, trade_day, version) VALUES ('sell', 'NORMAL', 'FIXED_MCX', $1, $2, $3, 2, \
             75200, 15300000, '{}'::jsonb, 'OPEN_PRICED', 42, 'T-?', 'ui', '2027-01-14'::date, 3) \
             RETURNING id",
        )
        .bind(self.party)
        .bind(self.silver)
        .bind(2 * PETI)
        .fetch_one(&mut c)
        .await
        .unwrap();
        let reference: String = sqlx::query_scalar(
            "UPDATE trade SET ref = 'T-' || lpad(id::text, 4, '0') WHERE id = $1 RETURNING ref",
        )
        .bind(id)
        .fetch_one(&mut c)
        .await
        .unwrap();
        (id, reference)
    }

    /// `text` from `sender` (replying to `reply_to`) with the right bearer: 202 with no eyes, then
    /// the claim's `http_status` once it is DONE.
    async fn wa(
        &self,
        msg_id: &str,
        text: &str,
        sender: &str,
        reply_to: Option<&str>,
    ) -> Option<i32> {
        let (status, body) = self
            .post_inbound(Some(TOKEN), msg_id, text, sender, reply_to)
            .await;
        assert_eq!(status, 202, "{msg_id}: {body}");
        assert_eq!(
            body,
            json!({"state": "IN_PROGRESS", "eyes": false}),
            "{msg_id}"
        );
        self.done(msg_id).await
    }

    /// X's WA cut of `reference`: the claim DONE 200 and exactly one OPEN `settle_prem` ask in the
    /// bullion group, whose question row carries its `ask_id`; the ask id.
    async fn wa_cut(&self, reference: &str) -> i64 {
        let msg = "m-cr165-cut";
        let text = format!("{reference} {CUT_TEXT_TAIL}");
        assert_eq!(self.wa(msg, &text, X, None).await, Some(200), "{text}");
        let mut c = self.conn().await;
        let asks: Vec<(i64, String, String, String)> =
            sqlx::query_as("SELECT id, q_no, state, chat_jid FROM ask WHERE kind = 'settle_prem'")
                .fetch_all(&mut c)
                .await
                .unwrap();
        assert_eq!(asks.len(), 1, "one settle_prem ask: {asks:?}");
        let (ask, q_no, state, chat) = asks[0].clone();
        assert_eq!((state.as_str(), chat.as_str()), ("OPEN", BULLION_JID));
        let questions: Vec<String> = sqlx::query_scalar(
            "SELECT payload->>'text' FROM outbox WHERE kind = 'wa_reply' AND ask_id = $1",
        )
        .bind(ask)
        .fetch_all(&mut c)
        .await
        .unwrap();
        assert_eq!(questions.len(), 1, "{questions:?}");
        println!("cr165 question: {}", questions[0]);
        assert!(questions[0].starts_with(&q_no), "{questions:?} {q_no}");
        assert!(questions[0].contains(reference), "{questions:?}");
        assert_eq!(self.total("SELECT count(*) FROM settlement").await, 0);
        ask
    }

    async fn ask_state(&self, ask: i64) -> String {
        let mut c = self.conn().await;
        sqlx::query_scalar("SELECT state FROM ask WHERE id = $1")
            .bind(ask)
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    /// The outbox id of `ask`'s one question row.
    async fn question(&self, ask: i64) -> i64 {
        let mut c = self.conn().await;
        sqlx::query_scalar("SELECT id FROM outbox WHERE kind = 'wa_reply' AND ask_id = $1")
            .bind(ask)
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    /// The ids `GET /v1/wa/outbox?wait_ms=0` hands out.
    async fn hand_out(&self) -> Vec<i64> {
        let (status, body) = self.outbox_as(Some(TOKEN)).await;
        assert_eq!(status, 200, "{body}");
        let items = body["items"].as_array().unwrap();
        items.iter().map(|i| i["id"].as_i64().unwrap()).collect()
    }

    /// `POST /v1/wa/outbox/{id}/ack` as the bridge, sent as `gowa_msg_id`: 200 expected.
    async fn ack(&self, id: i64, gowa_msg_id: &str) {
        let ack = json!({
            "gowa_msg_id": gowa_msg_id,
            "sent_at": "2027-01-15T03:00:02Z",
            "t0": "2027-01-15T03:00:02Z",
            "t1": "2027-01-15T03:00:02Z",
            "t7": "2027-01-15T03:00:02Z",
        })
        .to_string();
        let auth = format!("Bearer {TOKEN}");
        let path = format!("/v1/wa/outbox/{id}/ack");
        let key = id.to_string();
        let hdrs = [
            ("Authorization", auth.as_str()),
            ("Idempotency-Key", key.as_str()),
        ];
        let (status, body) = self.send("POST", &path, &hdrs, &ack).await;
        assert_eq!(status, 200, "ack {id}: {body}");
    }

    async fn outbox_state(&self, id: i64) -> String {
        let mut c = self.conn().await;
        sqlx::query_scalar("SELECT state FROM outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&mut c)
            .await
            .unwrap()
    }

    /// The `(ask_id, amount_rupee)` of every settlement, by id.
    async fn settlements(&self) -> Vec<(i64, i64)> {
        let mut c = self.conn().await;
        sqlx::query_as("SELECT ask_id, amount_rupee FROM settlement ORDER BY id")
            .fetch_all(&mut c)
            .await
            .unwrap()
    }

    /// The `text` of every `wa_reply` row to LKS Delivery.
    async fn delivery_posts(&self) -> Vec<Option<String>> {
        let mut c = self.conn().await;
        sqlx::query_scalar(
            "SELECT payload->>'text' FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'chat_jid' = $1 ORDER BY id",
        )
        .bind(DELIVERY_JID)
        .fetch_all(&mut c)
        .await
        .unwrap()
    }
}

/// CR-165 AC7 and AC8: X's WA cut opens the ask (an unknown ref writes only its note); Y's `300`
/// reply settles it, and the one LKS Delivery post @mentions X, not Y.
#[tokio::test]
async fn cr165_wa_cut_then_answer_settles_and_posts_to_delivery() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_settle("cr165_settle").await else {
        return;
    };
    let (trade, reference) = h.seed_sale().await;
    let ask = h.wa_cut(&reference).await;

    let unknown = "m-cr165-unknown";
    let text = format!("T-9999 {CUT_TEXT_TAIL}");
    assert_eq!(h.wa(unknown, &text, X, None).await, Some(404));
    assert_eq!(
        h.total("SELECT count(*) FROM ask WHERE kind = 'settle_prem'")
            .await,
        1,
        "no ask for an unknown ref"
    );
    assert_eq!(h.replies(unknown).await, 1, "one wa_reply note");

    // CR-166: the bridge hands the question out and acks it with its sent GOWA id; Y answers by
    // replying to that id (never a claim key).
    let question = h.question(ask).await;
    assert!(h.hand_out().await.contains(&question));
    assert_eq!(h.outbox_state(question).await, "CLAIMED");
    h.ack(question, "gowa-q-165").await;
    assert_eq!(h.outbox_state(question).await, "DONE");
    let answer = "m-cr165-answer";
    h.wa(answer, "300", Y, Some("gowa-q-165")).await;
    assert_eq!(
        h.count(
            "SELECT count(*) FROM msg_claim WHERE key = $1 AND state = 'DONE'",
            answer
        )
        .await,
        1
    );
    let mut c = h.conn().await;
    let settled: Vec<(i64, i64)> =
        sqlx::query_as("SELECT ask_id, amount_rupee FROM settlement WHERE trade_id = $1")
            .bind(trade)
            .fetch_all(&mut c)
            .await
            .unwrap();
    assert_eq!(settled, vec![(ask, 35_455)], "35 x (153752 - 152739)");
    assert_eq!(h.ask_state(ask).await, "ANSWERED");
    let posts = h.delivery_posts().await;
    println!("cr165 delivery posts: {posts:?}");
    assert_eq!(posts.len(), 1, "{posts:?}");
    let post = posts[0].clone().unwrap_or_default();
    assert_eq!(
        post,
        format!("Qty cut settled on {reference}: 35 kg, ₹35455. @919800000101")
    );
    assert!(!post.contains("@919800000102"), "{post}");

    // CR-166 (defects row 3 of CR-165): the post-only Delivery row stays CLAIMED when handed out
    // and is DONE on the bridge's ack.
    let (status, body) = h.outbox_as(Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    let handed: Vec<&Value> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["chat_jid"] == DELIVERY_JID)
        .collect();
    assert_eq!(handed.len(), 1, "{body}");
    assert_eq!(handed[0]["text"], post.as_str());
    let delivery = handed[0]["id"].as_i64().unwrap();
    assert_eq!(h.outbox_state(delivery).await, "CLAIMED", "until its ack");
    h.ack(delivery, "gowa-delivery-165").await;
    assert_eq!(h.outbox_state(delivery).await, "DONE", "on its ack");
    let (status, body) = h.outbox_as(Some(TOKEN)).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["chat_jid"] != DELIVERY_JID),
        "not handed out again: {body}"
    );
    drop(c);
    h.close().await;
}

/// CR-165 AC8: a reply that is not a premium settles nothing, leaves the ask OPEN and posts
/// nothing to LKS Delivery.
#[tokio::test]
async fn cr165_wa_cut_then_chat_reply_writes_nothing() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_settle("cr165_chat").await else {
        return;
    };
    let (_, reference) = h.seed_sale().await;
    let ask = h.wa_cut(&reference).await;
    let outbox = h.total("SELECT count(*) FROM outbox").await;

    let reply = "m-cr165-chat";
    let text = "let me check with the party first";
    assert_eq!(
        h.wa(reply, text, Y, Some("gowa-ask-question")).await,
        Some(200)
    );
    assert_eq!(h.total("SELECT count(*) FROM settlement").await, 0);
    assert_eq!(h.ask_state(ask).await, "OPEN");
    assert!(h.delivery_posts().await.is_empty());
    assert_eq!(h.total("SELECT count(*) FROM outbox").await, outbox);
    h.close().await;
}

/// CR-166 AC7: two WA cuts open two OPEN `settle_prem` asks in the bullion group; both questions
/// are handed out and acked with their own GOWA ids. Y's `300` to an unrelated bot message id
/// settles nothing (claim 200, both asks OPEN); Y's `300` to the older question's id settles the
/// older ask only.
#[tokio::test]
async fn cr166_reply_settles_only_the_ask_whose_question_it_quotes() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_settle("cr166_exact").await else {
        return;
    };
    let (trade, reference) = h.seed_sale().await;
    let older = h.wa_cut(&reference).await;
    let text = format!("{reference} cut 10 kg, squared off mcx 152439");
    assert_eq!(h.wa("m-cr166-cut-2", &text, X, None).await, Some(200));
    let mut c = h.conn().await;
    let asks: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, state FROM ask WHERE kind = 'settle_prem' AND chat_jid = $1 ORDER BY id",
    )
    .bind(BULLION_JID)
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert_eq!(asks.len(), 2, "{asks:?}");
    let newer = asks[1].0;
    assert!(newer > older);
    assert!(asks.iter().all(|(_, s)| s == "OPEN"), "{asks:?}");

    let (q_old, q_new) = (h.question(older).await, h.question(newer).await);
    let handed = h.hand_out().await;
    assert!(
        handed.contains(&q_old) && handed.contains(&q_new),
        "{handed:?}"
    );
    h.ack(q_old, "gowa-q-old").await;
    h.ack(q_new, "gowa-q-new").await;

    let unrelated = "m-cr166-unrelated";
    assert_eq!(
        h.wa(unrelated, "300", Y, Some("gowa-q-unrelated")).await,
        Some(200),
        "a reply to no sent question closes as chat"
    );
    assert!(h.settlements().await.is_empty());
    assert_eq!(h.ask_state(older).await, "OPEN");
    assert_eq!(h.ask_state(newer).await, "OPEN");

    let answer = "m-cr166-answer-old";
    h.wa(answer, "300", Y, Some("gowa-q-old")).await;
    assert_eq!(h.settlements().await, [(older, 35_455)], "the older ask");
    assert_eq!(h.ask_state(older).await, "ANSWERED");
    assert_eq!(h.ask_state(newer).await, "OPEN");
    let on_trade: i64 = sqlx::query_scalar("SELECT count(*) FROM settlement WHERE trade_id = $1")
        .bind(trade)
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(on_trade, 1);
    drop(c);
    h.close().await;
}

/// CR-166 AC8: Y's `300` reaches core before the bridge has acked the question (handed out,
/// `CLAIMED`); the ack with the quoted id lands about 1 s later, inside the re-check window, and
/// the ask is settled once.
#[tokio::test]
async fn cr166_reply_before_its_question_ack_still_settles() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_settle("cr166_late").await else {
        return;
    };
    let (_, reference) = h.seed_sale().await;
    let ask = h.wa_cut(&reference).await;
    let question = h.question(ask).await;
    assert!(h.hand_out().await.contains(&question));
    assert_eq!(h.outbox_state(question).await, "CLAIMED");

    let late_ack = async {
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_secs(1)).await;
        h.ack(question, "gowa-q-late").await;
    };
    // The settle closes the claim in M38's txn (no `http_status`), as in the cr165 case.
    tokio::join!(
        h.wa("m-cr166-late", "300", Y, Some("gowa-q-late")),
        late_ack
    );
    assert_eq!(h.outbox_state(question).await, "DONE");
    assert_eq!(h.settlements().await, [(ask, 35_455)]);
    assert_eq!(h.ask_state(ask).await, "ANSWERED");
    h.close().await;
}

// ---------------------------------------------------------------- CR-176 top-ups, fixes, asks

impl Harness {
    /// `text` from SENDER replying to `reply_to`, with the right bearer: 202 with eyes, then the
    /// claim's `http_status` once it is DONE.
    async fn eyes(&self, msg_id: &str, text: &str, reply_to: Option<&str>) -> i32 {
        let (status, body) = self
            .post_inbound(Some(TOKEN), msg_id, text, SENDER, reply_to)
            .await;
        assert_eq!(status, 202, "{msg_id}: {body}");
        assert_eq!(
            body,
            json!({"state": "IN_PROGRESS", "eyes": true}),
            "{msg_id}"
        );
        self.done_status(msg_id).await
    }

    /// `(id, qty_packages, qty, premium_paise, version)` of every trade, by id.
    async fn all_trades(&self) -> Vec<(i64, Option<i64>, i64, Option<i64>, i32)> {
        let mut c = self.conn().await;
        sqlx::query_as(
            "SELECT id, qty_packages, qty, premium_paise, version FROM trade ORDER BY id",
        )
        .fetch_all(&mut c)
        .await
        .unwrap()
    }

    /// The `action` of every event on trade `id`, by seq.
    async fn trade_events(&self, id: i64) -> Vec<String> {
        let mut c = self.conn().await;
        sqlx::query_scalar(
            "SELECT action FROM event WHERE object_type = 'trade' \
             AND object_id = $1::bigint::text ORDER BY seq",
        )
        .bind(id)
        .fetch_all(&mut c)
        .await
        .unwrap()
    }

    /// The `text` of every `wa_reply` to `msg_id`.
    async fn reply_texts(&self, msg_id: &str) -> Vec<String> {
        let mut c = self.conn().await;
        sqlx::query_scalar(
            "SELECT payload->>'text' FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'reply_to' = $1 ORDER BY id",
        )
        .bind(msg_id)
        .fetch_all(&mut c)
        .await
        .unwrap()
    }

    /// `(kind, claim_key, q_no, state)` of every ask, by id.
    async fn asks(&self) -> Vec<(String, Option<String>, String, String)> {
        let mut c = self.conn().await;
        sqlx::query_as("SELECT kind, claim_key, q_no, state FROM ask ORDER BY id")
            .fetch_all(&mut c)
            .await
            .unwrap()
    }
}

/// AC6, AC12: `10 more` quoting a 6-peti booking writes one new trade of 10 peti at the opener's
/// premium (its `src_msg_id` the `10 more` message), with the 👍 and one event; the same message
/// id again is a replay and writes no second trade.
#[tokio::test]
async fn cr176_more_writes_one_new_trade_once() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_more").await else {
        return;
    };
    let open = "m-cr176-open";
    assert_eq!(h.inbound(open, "6 peti -150 Usha Jwels").await, 200);
    let more = "m-cr176-more";
    assert_eq!(h.eyes(more, "10 more", Some(open)).await, 200);

    let trades = h.all_trades().await;
    assert_eq!(trades.len(), 2, "{trades:?}");
    assert_eq!(
        (trades[0].1, trades[0].2, trades[0].3, trades[0].4),
        (Some(6), 6 * PETI, Some(-15_000), 1)
    );
    assert_eq!(
        (trades[1].1, trades[1].2, trades[1].3, trades[1].4),
        (Some(10), 10 * PETI, Some(-15_000), 1)
    );
    assert_eq!(
        h.trades(more).await,
        1,
        "src_msg_id is the `10 more` message"
    );
    let mut c = h.conn().await;
    let party: Vec<i64> = sqlx::query_scalar("SELECT counterparty_id FROM trade ORDER BY id")
        .fetch_all(&mut c)
        .await
        .unwrap();
    assert_eq!(party, [h.party, h.party]);
    drop(c);
    assert_eq!(h.reacts(more).await, 1, "one 👍");
    assert_eq!(h.events(more).await, 1, "one event");
    assert_eq!(h.replies(more).await, 0);
    assert_eq!(h.total("SELECT count(*) FROM ask").await, 0);

    let (status, body) = h
        .post_inbound(Some(TOKEN), more, "10 more", SENDER, Some(open))
        .await;
    assert_eq!(status, 200, "a replay of the DONE claim: {body}");
    assert_eq!(h.all_trades().await.len(), 2, "no second trade");
    assert_eq!(h.reacts(more).await, 1);
    assert_eq!(h.events(more).await, 1);
    h.close().await;
}

/// AC7, AC8: `Total 10` quoting a 6-peti booking raises it to 10 (version + 1, one `trade.total`
/// event, the 👍); `Total 6` and `Total 5` on another 6-peti booking change nothing and reply
/// "Already 6".
#[tokio::test]
async fn cr176_total_adds_only_the_balance_or_says_already() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_total").await else {
        return;
    };
    let open = "m-cr176-open10";
    assert_eq!(h.inbound(open, "6 peti -150 Usha Jwels").await, 200);
    let total = "m-cr176-total10";
    assert_eq!(h.eyes(total, "Total 10", Some(open)).await, 200);
    let trades = h.all_trades().await;
    assert_eq!(trades.len(), 1, "{trades:?}");
    let (id, pkgs, qty, _, version) = trades[0];
    assert_eq!((pkgs, qty, version), (Some(10), 10 * PETI, 2));
    assert_eq!(h.trade_events(id).await, ["trade.create", "trade.total"]);
    assert_eq!(h.reacts(total).await, 1);
    assert_eq!(h.replies(total).await, 0);

    let open = "m-cr176-open6";
    assert_eq!(h.inbound(open, "6 peti -250 Usha Jwels").await, 200);
    let opener = h.all_trades().await[1];
    for (msg, text) in [("m-cr176-total6", "Total 6"), ("m-cr176-total5", "Total 5")] {
        assert_eq!(h.eyes(msg, text, Some(open)).await, 200, "{text}");
        assert_eq!(h.all_trades().await[1], opener, "{text}: unchanged");
        assert_eq!(h.trade_events(opener.0).await, ["trade.create"], "{text}");
        assert_eq!(h.reacts(msg).await, 0, "{text}: no 👍");
        let replies = h.reply_texts(msg).await;
        assert_eq!(replies.len(), 1, "{text}: {replies:?}");
        let low = replies[0].to_lowercase();
        let already = low
            .find("already")
            .map(|i| low[i + 7..].trim_start().starts_with('6'));
        assert_eq!(already, Some(true), "{text}: {replies:?}");
    }
    assert_eq!(h.total("SELECT count(*) FROM ask").await, 0);
    h.close().await;
}

/// GC-02e: `Total 10` with no quote writes nothing and opens one ask with its question.
#[tokio::test]
async fn cr176_total_without_quote_asks() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_total_ask").await else {
        return;
    };
    let msg = "m-cr176-total-none";
    assert_eq!(h.eyes(msg, "Total 10", None).await, 200);
    assert_eq!(h.total("SELECT count(*) FROM trade").await, 0);
    let asks = h.asks().await;
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        (asks[0].0.as_str(), asks[0].1.as_deref(), asks[0].3.as_str()),
        ("ambiguous", Some(msg), "OPEN")
    );
    let replies = h.reply_texts(msg).await;
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert!(replies[0].starts_with(&asks[0].2), "{replies:?}");
    assert_eq!(h.reacts(msg).await, 0);
    h.close().await;
}

/// AC10: `Mcx price 159320` quoting a 1-peti `UNFIXED_MCX_LATER` booking sets its MCX and
/// `OPEN_PRICED` with one `trade.fix` event and one 👍.
#[tokio::test]
async fn cr176_clear_fix_applies() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_fix").await else {
        return;
    };
    let open = "m-cr176-fix-open";
    assert_eq!(h.inbound(open, "1 peti -300 Usha Jwels").await, 200);
    let msg = "m-cr176-fix";
    assert_eq!(h.eyes(msg, "Mcx price 159320", Some(open)).await, 200);
    let mut c = h.conn().await;
    let row: (i64, Option<i64>, String, String, i32) =
        sqlx::query_as("SELECT id, mcx_paise, pricing_type, price_state, version FROM trade")
            .fetch_one(&mut c)
            .await
            .unwrap();
    drop(c);
    assert_eq!(
        (row.1, row.2.as_str(), row.3.as_str(), row.4),
        (Some(15_932_000), "UNFIXED_MCX_LATER", "OPEN_PRICED", 2)
    );
    assert_eq!(h.trade_events(row.0).await, ["trade.create", "trade.fix"]);
    assert_eq!(h.reacts(msg).await, 1);
    assert_eq!(h.replies(msg).await, 0);
    assert_eq!(h.total("SELECT count(*) FROM ask").await, 0);
    h.close().await;
}

/// AC11 (GC-04b): open trades of the party at -1100 and -1000 make the part-line fix ambiguous:
/// no write, one ask and one question.
#[tokio::test]
async fn cr176_ambiguous_fix_asks() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_fix_ask").await else {
        return;
    };
    let first = "m-cr176-1100";
    assert_eq!(h.inbound(first, "2 peti -1100 Usha Jwels").await, 200);
    assert_eq!(
        h.inbound("m-cr176-1000", "2 peti -1000 Usha Jwels").await,
        200
    );
    let before = h.all_trades().await;
    let msg = "m-cr176-fix-amb";
    let text = "Mcx price 3 peti - 177008 , 1 peti - 176500";
    assert_eq!(h.eyes(msg, text, Some(first)).await, 200);
    assert_eq!(h.all_trades().await, before, "no write");
    assert_eq!(
        h.total("SELECT count(*) FROM event WHERE action = 'trade.fix'")
            .await,
        0
    );
    let asks = h.asks().await;
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        (asks[0].0.as_str(), asks[0].1.as_deref()),
        ("ambiguous", Some(msg))
    );
    let replies = h.reply_texts(msg).await;
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert!(replies[0].starts_with(&asks[0].2), "{replies:?}");
    assert_eq!(h.reacts(msg).await, 0);
    h.close().await;
}

/// AC13: with `default_issuer`, `149450` opens one `ambiguous` ask keyed by the message id and
/// queues one MCX-or-net question; a redelivery is a replay with no second ask. Without
/// `default_issuer` it is chat: no ask, DONE 200, no reply.
#[tokio::test]
async fn cr176_bare_number_asks_only_with_asks() {
    let _g = DB.lock().await;
    let Some(h) = Harness::with_asks("cr176_bare").await else {
        return;
    };
    let msg = "m-cr176-bare";
    assert_eq!(h.eyes(msg, "149450", None).await, 200);
    let asks = h.asks().await;
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        (asks[0].0.as_str(), asks[0].1.as_deref(), asks[0].3.as_str()),
        ("ambiguous", Some(msg), "OPEN")
    );
    let replies = h.reply_texts(msg).await;
    assert_eq!(replies.len(), 1, "{replies:?}");
    println!("cr176 question: {}", replies[0]);
    assert!(replies[0].starts_with(&asks[0].2), "{replies:?}");
    assert!(replies[0].contains("MCX or net?"), "{replies:?}");
    assert_eq!(h.total("SELECT count(*) FROM trade").await, 0);
    let (status, _) = h
        .post_inbound(Some(TOKEN), msg, "149450", SENDER, None)
        .await;
    assert_eq!(status, 200, "replay");
    assert_eq!(h.asks().await.len(), 1, "no second ask");
    assert_eq!(h.replies(msg).await, 1);
    h.close().await;

    let Some(h) = Harness::new("cr176_bare_no_asks", false).await else {
        return;
    };
    let msg = "m-cr176-bare-chat";
    let (status, body) = h
        .post_inbound(Some(TOKEN), msg, "149450", SENDER, None)
        .await;
    assert_eq!(status, 202, "{body}");
    assert_eq!(body, json!({"state": "IN_PROGRESS", "eyes": false}));
    assert_eq!(h.done_status(msg).await, 200);
    assert_eq!(h.total("SELECT count(*) FROM ask").await, 0);
    assert_eq!(h.replies(msg).await, 0);
    h.close().await;
}
