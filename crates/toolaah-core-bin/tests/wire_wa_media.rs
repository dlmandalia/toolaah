//! CR-177 (D-657): `PUT /v1/wa/media/{sha256}` (`wire/wa_media.rs`) and the WA file path the
//! wired `InboundFlow` gets through `with_files` (`wire/wa_flow.rs`).
//!
//! The route checks that need no database run on a test-mode state with no `PgDb`. The rest run on
//! a `full_db` schema with a real `PgDb` in the state (`TOOLAAH_TEST_DB_URL`; `SKIP db` without
//! it). The state clock is a `FakeClock`, so a multi-chunk upload waits `CHUNK_GAP` between chunk
//! commits until the test moves the clock. The wired cases build the state as `wire_wa_flow.rs`
//! does (`wire::wa` and `wire::wa_flow` on the real `PgDb`, the M06 snapshot loaded by `PgUnits`)
//! and send every request through `app::router_with_bridge_token`, so the media route is reached
//! exactly as it is mounted; their claim closes go through `Db::tx` on a single_node `PgDb`
//! (`standbys_needed = 0`) on a standalone PG16, as `wire_wa_flow.rs` does. The M28 readers run on
//! the gowa-stub's shipped media fixtures.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use common::*;
use serde_json::{Value, json};
use toolaah_clock::FakeClock;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_core_bin::wire::stock_alloc::PassIngest;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;
use tower::ServiceExt;

const TOKEN: &str = "cr177-bridge-token";
const GROUP: &str = "120363000000000001@g.us";
const SENDER: &str = "919800000001@s.whatsapp.net";
/// `docstore::MAX_BYTES`.
const MAX_BYTES: usize = 10_485_760;

/// Held by each database case: parallel `full_db` migrations on one database race on catalog rows.
static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A bridge bearer check that accepts only [`TOKEN`].
struct Token;

impl toolaah_api::routes::wa::BridgeAuth for Token {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// A gowa-stub media fixture's bytes.
fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../toolaah-gowa-stub/fixtures/media")
        .join(name);
    std::fs::read(path).unwrap()
}

/// Lowercase hex sha256 of `bytes`, from Postgres `sha256()`.
async fn pg_sha(db: &TestDb, bytes: &[u8]) -> String {
    let mut c = db.connect().await;
    sqlx::query_scalar("SELECT encode(sha256($1::bytea), 'hex')")
        .bind(bytes)
        .fetch_one(&mut c)
        .await
        .unwrap()
}

/// `PUT /v1/wa/media/{sha}` with `auth` (`None` = no header), `content_type` and `body`.
fn put(sha: &str, auth: Option<&str>, content_type: &str, body: Vec<u8>) -> Request<Body> {
    let mut req = Request::builder()
        .method("PUT")
        .uri(format!("/v1/wa/media/{sha}"))
        .header("Content-Type", content_type);
    if let Some(auth) = auth {
        req = req.header("Authorization", auth);
    }
    req.body(Body::from(body)).unwrap()
}

/// The status and JSON body (`Null` if none) of `req` through `router`.
async fn call(router: &Router, req: Request<Body>) -> (u16, Value) {
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// `call`, moving `clock` 50 ms at a time while the upload waits between chunk commits.
async fn call_paced(router: &Router, clock: &FakeClock, req: Request<Body>) -> (u16, Value) {
    let fut = call(router, req);
    tokio::pin!(fut);
    loop {
        tokio::select! {
            res = &mut fut => return res,
            () = tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(5)) => {
                clock.advance(Duration::from_millis(50));
            }
        }
    }
}

const BEARER: &str = "Bearer cr177-bridge-token";

/// AC4: the checks before any store: bearer (401 / 1005), sha path (422 / 1001), no `PgDb`
/// (503 / 3004).
#[tokio::test]
async fn cr177_media_route_checks_without_a_db() {
    let state = test_state(clock());
    let router = wire::wa_media::router(Arc::new(Token), state);
    let sha = "a".repeat(64);
    for (auth, what) in [
        (None, "no header"),
        (Some("Bearer wrong"), "wrong token"),
        (Some("Basic cr177-bridge-token"), "wrong scheme"),
        (Some("Bearer "), "empty token"),
    ] {
        let (status, body) = call(&router, put(&sha, auth, "application/pdf", b"x".to_vec())).await;
        assert_eq!(status, 401, "{what}");
        assert_eq!(body["code_num"], 1005, "{what}");
    }
    for bad in [
        "A".repeat(64),
        "a".repeat(63),
        "a".repeat(65),
        format!("{}g", "a".repeat(63)),
        "..".to_owned(),
    ] {
        let (status, body) = call(
            &router,
            put(&bad, Some(BEARER), "application/pdf", b"x".to_vec()),
        )
        .await;
        assert_eq!(status, 422, "{bad}");
        assert_eq!(body["code_num"], 1001, "{bad}");
    }
    let (status, body) = call(
        &router,
        put(&sha, Some(BEARER), "application/pdf", b"x".to_vec()),
    )
    .await;
    assert_eq!(status, 503);
    assert_eq!(body["code_num"], 3004);
}

/// The same checks through the router `app.rs` serves: the mount must hand the route exactly one
/// path parameter (the live run's first build answered every upload 500 here).
#[tokio::test]
async fn cr177_media_route_checks_as_mounted() {
    let mut b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(MockSettings::new()));
    let state = b.build(Mode::Test).unwrap();
    let path = std::env::temp_dir().join(format!("cr177-mounted-{}", std::process::id()));
    std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
    let router = app::router_with_bridge_token(&state, &path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let (status, body) = call(
        &router,
        put("x", Some(BEARER), "application/pdf", b"x".to_vec()),
    )
    .await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["code_num"], 1001);
    let (status, body) = call(
        &router,
        put(
            &"a".repeat(64),
            Some(BEARER),
            "application/pdf",
            b"x".to_vec(),
        ),
    )
    .await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["code_num"], 3004);
}

/// A state with a real `PgDb` on `db`'s schema and the `FakeClock`; no wiring.
fn pg_state(db: &TestDb, clock: Arc<FakeClock>) -> (AppState, Arc<PgDb>) {
    let mut cfg = DbConfig::new(scoped_url(&db.schema));
    cfg.standbys_needed = 0;
    let pg = Arc::new(PgDb::new(cfg, clock.clone()).unwrap());
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    b.set_read(Arc::new(MockRead::new()));
    (b.build(Mode::Test).unwrap(), pg)
}

async fn asset(db: &TestDb, sha: &str) -> Option<(String, i32, i32, String, i64)> {
    let mut c = db.connect().await;
    sqlx::query_as(
        "SELECT a.state, a.size, a.chunks, a.mime, \
         (SELECT count(*) FROM asset_chunk k WHERE k.sha256 = a.sha256) \
         FROM asset a WHERE a.sha256 = decode($1, 'hex')",
    )
    .bind(sha)
    .fetch_optional(&mut c)
    .await
    .unwrap()
}

async fn chunk_xmins(db: &TestDb, sha: &str) -> Vec<String> {
    let mut c = db.connect().await;
    sqlx::query_scalar(
        "SELECT xmin::text FROM asset_chunk WHERE sha256 = decode($1, 'hex') ORDER BY seq",
    )
    .bind(sha)
    .fetch_all(&mut c)
    .await
    .unwrap()
}

/// AC4 with a database: 201 and a COMPLETE asset with `ceil(len/65536)` chunks written
/// `CHUNK_GAP` apart; a repeat is 200 and writes nothing; a mismatch, an empty body and an
/// over-cap body write nothing; a third concurrent upload is 503.
#[tokio::test]
async fn cr177_media_route_stores_a_complete_asset() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr177_media").await else {
        return;
    };
    let clock = clock();
    let (state, pg) = pg_state(&db, clock.clone());
    let router = wire::wa_media::router(Arc::new(Token), state);

    // 200 000 bytes: 4 chunks. The second chunk waits for the clock.
    let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let sha = pg_sha(&db, &body).await;
    let req = put(
        &sha,
        Some(BEARER),
        "application/pdf; charset=binary",
        body.clone(),
    );
    let pending = tokio::spawn({
        let router = router.clone();
        async move { call(&router, req).await }
    });
    let mut first = None;
    for _ in 0..500 {
        first = asset(&db, &sha).await;
        if first.as_ref().is_some_and(|a| a.4 == 1) {
            break;
        }
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(10)).await;
    }
    let first = first.unwrap();
    assert_eq!(first.0, "UPLOADING");
    assert_eq!(first.4, 1, "one chunk until CHUNK_GAP passes");
    clock.advance(Duration::from_millis(49));
    tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(100)).await;
    assert_eq!(
        asset(&db, &sha).await.unwrap().4,
        1,
        "49 ms is inside the gap"
    );
    let (status, out) = loop {
        clock.advance(Duration::from_millis(50));
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(20)).await;
        if pending.is_finished() {
            break pending.await.unwrap();
        }
    };
    assert_eq!(status, 201, "{out}");
    assert_eq!(out, json!({ "sha256": sha }));
    assert_eq!(
        asset(&db, &sha).await,
        Some((
            "COMPLETE".to_owned(),
            200_000,
            4,
            "application/pdf".to_owned(),
            4
        ))
    );
    assert_eq!(200_000usize.div_ceil(65_536), 4);

    // The same PUT again: 200, no chunk rewritten.
    let before = chunk_xmins(&db, &sha).await;
    let (status, out) = call(
        &router,
        put(&sha, Some(BEARER), "application/pdf", body.clone()),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(out, json!({ "sha256": sha }));
    assert_eq!(chunk_xmins(&db, &sha).await, before);

    // A one-chunk JPEG; an unknown Content-Type is stored as octet-stream.
    for (bytes, ct, mime) in [
        (fixture("photo.jpeg"), "image/jpeg", "image/jpeg"),
        (
            b"plain text".to_vec(),
            "text/plain",
            "application/octet-stream",
        ),
    ] {
        let sha = pg_sha(&db, &bytes).await;
        let len = bytes.len();
        let (status, _) = call(&router, put(&sha, Some(BEARER), ct, bytes)).await;
        assert_eq!(status, 201);
        let row = asset(&db, &sha).await.unwrap();
        assert_eq!(
            (row.0.as_str(), row.1 as usize, row.3.as_str(), row.4),
            ("COMPLETE", len, mime, 1)
        );
    }

    // A sha mismatch, an empty body and over-cap bodies: no asset row.
    let other = "b".repeat(64);
    let cases: Vec<(Request<Body>, u16, u16)> = vec![
        (
            put(
                &other,
                Some(BEARER),
                "application/pdf",
                b"not that file".to_vec(),
            ),
            422,
            1001,
        ),
        (
            put(&other, Some(BEARER), "application/pdf", Vec::new()),
            422,
            1001,
        ),
        (
            put(
                &other,
                Some(BEARER),
                "application/pdf",
                vec![7u8; MAX_BYTES + 1],
            ),
            413,
            1004,
        ),
        (
            Request::builder()
                .method("PUT")
                .uri(format!("/v1/wa/media/{other}"))
                .header("Authorization", BEARER)
                .header("Content-Length", (MAX_BYTES + 1).to_string())
                .body(Body::from(vec![7u8; 10]))
                .unwrap(),
            413,
            1004,
        ),
    ];
    for (req, status, code) in cases {
        let (got, body) = call(&router, req).await;
        assert_eq!(got, status, "{body}");
        assert_eq!(body["code_num"], code);
        assert_eq!(asset(&db, &other).await, None);
    }
    // Exactly at the cap is accepted.
    let at_cap = vec![3u8; MAX_BYTES];
    let cap_sha = pg_sha(&db, &at_cap).await;
    let (status, _) = call_paced(
        &router,
        &clock,
        put(&cap_sha, Some(BEARER), "application/pdf", at_cap),
    )
    .await;
    assert_eq!(status, 201);
    assert_eq!(asset(&db, &cap_sha).await.unwrap().4, 160);

    // Two uploads wait between chunks; a third is 503 BUSY at once.
    let mut waiting = Vec::new();
    for seed in [1u8, 2] {
        let bytes = vec![seed; 70_000];
        let sha = pg_sha(&db, &bytes).await;
        let req = put(&sha, Some(BEARER), "application/pdf", bytes);
        let router = router.clone();
        waiting.push(tokio::spawn(async move { call(&router, req).await }));
        for _ in 0..500 {
            if asset(&db, &sha).await.is_some_and(|a| a.4 == 1) {
                break;
            }
            tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(10)).await;
        }
    }
    let third = vec![9u8; 10];
    let third_sha = pg_sha(&db, &third).await;
    let (status, body) = call(
        &router,
        put(&third_sha, Some(BEARER), "application/pdf", third.clone()),
    )
    .await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["code_num"], 3004);
    assert!(body["retry_after_ms"].is_u64());
    assert_eq!(asset(&db, &third_sha).await, None);
    clock.advance(Duration::from_millis(50));
    for w in waiting {
        assert_eq!(w.await.unwrap().0, 201);
    }
    let (status, _) = call(
        &router,
        put(&third_sha, Some(BEARER), "application/pdf", third),
    )
    .await;
    assert_eq!(status, 201, "a permit is free again");

    pg.writes().close().await;
    pg.reads().close().await;
    pg.outbox().close().await;
    db.drop_schema().await;
}

/// The M28 readers accept the gowa-stub media fixtures the live run sends.
#[test]
fn cr177_stub_fixtures_read_by_m28() {
    let doc = PassIngest
        .doc_extract(&fixture("packing_list.pdf"))
        .unwrap();
    assert_eq!(doc.doc_type.as_deref(), Some("packing_list"));
    assert_eq!(doc.bars.len(), 3);
    assert!(doc.unsure_fields.is_empty(), "{:?}", doc.unsure_fields);
    let sheet = PassIngest
        .allot_extract(&fixture("allotment.xlsx"))
        .unwrap();
    assert_eq!(sheet.allocations.len(), 2);
    assert!(sheet.unsure_fields.is_empty());
}

/// The wired app on a fresh schema: `wire::wa` and `wire::wa_flow` with the M06 snapshot, served
/// through `app::router_with_bridge_token`.
struct Wired {
    db: TestDb,
    pg: Arc<PgDb>,
    clock: Arc<FakeClock>,
    router: Router,
}

impl Wired {
    async fn new(name: &str) -> Option<Wired> {
        let db = full_db(name).await?;
        let clock = clock();
        let mut cfg = DbConfig::new(scoped_url(&db.schema));
        cfg.standbys_needed = 0;
        let pg = Arc::new(PgDb::new(cfg, clock.clone()).unwrap());
        let settings = MapSettings(HashMap::from([
            ("fr60_bullion_jid", "\"120363000000000001@g.us\""),
            ("fr60_delivery_jid", "\"120363000000000002@g.us\""),
        ]));
        let dp = dep_ports(&db, clock.clone(), settings);
        let units = toolaah_commodity::pg::PgUnits::new(pg.reads().clone());
        units.load().await.unwrap();
        let deps = Deps {
            db: pg.clone(),
            clock: clock.clone(),
            settings: dp.settings,
            outbox: dp.outbox,
            ledger: dp.ledger,
            pg: Some(pg.clone()),
            units: units.snapshot(),
        };
        let mut b = StateBuilder::new(clock.clone(), pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        wire::wa::wire(&mut b, &deps);
        wire::wa_flow::wire(&mut b, &deps);
        b.set_read(Arc::new(MockRead::new()));
        b.set_settings(Arc::new(MockSettings::new()));
        b.mark_mock("Read");
        b.mark_mock("Settings");
        let state = b.build(Mode::Test).unwrap();
        let path = std::env::temp_dir().join(format!("cr177-{name}-{}", std::process::id()));
        std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
        let router = app::router_with_bridge_token(&state, &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        Some(Wired {
            db,
            pg,
            clock,
            router,
        })
    }

    /// `POST /v1/wa/inbound` of a message with `media_ref` and/or `text`.
    async fn inbound(
        &self,
        msg_id: &str,
        media_ref: Option<&str>,
        text: Option<&str>,
    ) -> (u16, Value) {
        let mut body = json!({
            "msg_id": msg_id,
            "chat_jid": GROUP,
            "sender": SENDER,
            "ts": "2027-01-15T03:00:00Z",
            "edited": false,
        });
        if let Some(m) = media_ref {
            body["media_ref"] = json!(m);
        }
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        let req = Request::builder()
            .method("POST")
            .uri("/v1/wa/inbound")
            .header("Authorization", BEARER)
            .header("Idempotency-Key", msg_id)
            .header("X-Elapsed-Ms", "40")
            .header("X-Budget-Ms", "8000")
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        call(&self.router, req).await
    }

    /// The claim's `http_status` once `msg_claim` is DONE (polled for at most 10 s).
    async fn done(&self, msg_id: &str) -> Option<i32> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let mut c = self.db.connect().await;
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
            assert!(tokio::time::Instant::now() < deadline, "{msg_id}: {row:?}");
            tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(20)).await;
        }
    }

    /// The `wa_reply` texts for `msg_id`.
    async fn replies(&self, msg_id: &str) -> Vec<String> {
        let mut c = self.db.connect().await;
        sqlx::query_scalar(
            "SELECT payload->>'text' FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'reply_to' = $1 ORDER BY id",
        )
        .bind(msg_id)
        .fetch_all(&mut c)
        .await
        .unwrap()
    }

    async fn total(&self, sql: &'static str) -> i64 {
        let mut c = self.db.connect().await;
        sqlx::query_scalar(sql).fetch_one(&mut c).await.unwrap()
    }

    async fn close(self) {
        self.pg.writes().close().await;
        self.pg.reads().close().await;
        self.pg.outbox().close().await;
        self.db.drop_schema().await;
    }
}

/// AC5: the wired flow has the file path. An unknown sha and the `unavailable` marker are 202
/// with no eyes and end with the VALIDATION note; a 600 KB upload through the mounted route is
/// stored (over the 512 KB edge cap, so it is not edge-wrapped); a PDF uploaded the same way is
/// read by M28 and answered with the summary, writing no business record; a text message is
/// still chat.
#[tokio::test]
async fn cr177_wired_flow_has_the_file_path() {
    let _db = DB.lock().await;
    let Some(w) = Wired::new("cr177_flow").await else {
        return;
    };
    let note = toolaah_notify::confirm::group_note(ErrorCode::Validation).unwrap();
    for (id, media_ref) in [
        ("m-unknown", "c".repeat(64)),
        ("m-marker", "unavailable".to_owned()),
    ] {
        let (status, body) = w
            .inbound(id, Some(&media_ref), Some("s 1 kg ram 150"))
            .await;
        assert_eq!(status, 202, "{body}");
        assert_eq!(body, json!({"state": "IN_PROGRESS", "eyes": false}));
        assert_eq!(w.done(id).await, Some(422));
        assert_eq!(w.replies(id).await, vec![note.clone()]);
    }

    // A 600 KB upload through the full router is stored: the mount is not under the 512 KB edge
    // cap. (Padded, the PDF no longer reads, so the file path below uses the plain fixture.)
    let mut big = fixture("packing_list.pdf");
    big.resize(600 * 1024, b' ');
    let big_sha = pg_sha(&w.db, &big).await;
    let (status, body) = call_paced(
        &w.router,
        &w.clock,
        put(&big_sha, Some(BEARER), "application/pdf", big),
    )
    .await;
    assert_eq!(status, 201, "{body}");

    // The packing list, uploaded through the full router, is read by M28 and summarised.
    let pdf = fixture("packing_list.pdf");
    let sha = pg_sha(&w.db, &pdf).await;
    let (status, body) = call(&w.router, put(&sha, Some(BEARER), "application/pdf", pdf)).await;
    assert_eq!(status, 201, "{body}");
    let (status, _) = w.inbound("m-pdf", Some(&sha), None).await;
    assert_eq!(status, 202);
    assert_eq!(w.done("m-pdf").await, Some(200));
    assert_eq!(
        w.replies("m-pdf").await,
        vec!["File read: packing list, 3 bars. Checks passed.".to_owned()]
    );
    assert_eq!(w.total("SELECT count(*) FROM allocation").await, 0);
    assert_eq!(w.total("SELECT count(*) FROM event").await, 0);
    assert_eq!(
        w.total("SELECT count(*) FROM outbox WHERE kind = 'wa_react'")
            .await,
        0
    );

    // A text message behaves as before: chat, closed 200 with no reply.
    let (status, body) = w.inbound("m-text", None, Some("good morning")).await;
    assert_eq!(status, 202);
    assert_eq!(body, json!({"state": "IN_PROGRESS", "eyes": false}));
    assert_eq!(w.done("m-text").await, Some(200));
    assert!(w.replies("m-text").await.is_empty());
    w.close().await;
}

/// The Settings `FileCodec`: a request only with a valid chain, input `{"media_ref"}`; answers
/// mapped strictly.
#[test]
fn cr177_settings_file_codec() {
    use toolaah_wa_flow::inbound_flow::{FileCodec, FileJob};
    let chain = "[{\"provider\":\"mock\",\"cap_ms\":null}]";
    let codec = wire::wa_flow::SettingsFileCodec::new(Arc::new(MapSettings(HashMap::from([(
        "ai.chain.doc_extract",
        chain,
    )]))));
    let req = codec
        .request(FileJob::Doc, &"d".repeat(64), "m1", 2, 5_000, 12_000)
        .unwrap();
    assert_eq!(req.job, "doc_extract");
    assert_eq!(req.prompt_ver, "p1");
    assert_eq!(req.schema_ver, "s1");
    assert_eq!(
        req.input,
        format!("{{\"media_ref\":\"{}\"}}", "d".repeat(64))
    );
    assert_eq!(req.ctx, "{}");
    assert_eq!((req.claim_key.as_str(), req.attempt_id), ("m1", 2));
    assert_eq!(
        (req.cloud_window_ms, req.local_deadline_ms),
        (5_000, 12_000)
    );
    assert!(
        codec.request(FileJob::Allot, "x", "m1", 1, 0, 0).is_none(),
        "no allot chain"
    );

    let doc = codec
        .doc(r#"{"doc_type":"invoice","invoice_no":null,"bars":[{"bar_no":"007","weight":"10005"}],"confidence":0.9,"unsure_fields":[]}"#)
        .unwrap();
    assert_eq!(doc.doc_type.as_deref(), Some("invoice"));
    assert_eq!(
        doc.bars,
        vec![ExtractBar::new("007", toolaah_types::Qty::from_e4(10_005))]
    );
    for bad in [
        r#"{"doc_type":null,"invoice_no":null,"bars":[],"confidence":0.9}"#,
        r#"{"doc_type":null,"invoice_no":null,"bars":[],"confidence":0.9,"unsure_fields":[],"x":1}"#,
        r#"{"doc_type":null,"invoice_no":null,"bars":[{"bar_no":"1","weight":"1.5"}],"confidence":0.9,"unsure_fields":[]}"#,
        r#"{"doc_type":null,"invoice_no":null,"bars":[],"confidence":2,"unsure_fields":[]}"#,
        r#"{"doc_type":null,"invoice_no":null,"bars":[],"confidence":0.5,"unsure_fields":["a","a"]}"#,
        "[]",
    ] {
        assert_eq!(
            codec.doc(bad).unwrap_err().code,
            ErrorCode::Validation,
            "{bad}"
        );
    }
    let sheet = codec
        .allot(r#"{"allocations":[{"party":"Ramesh","bar_no":"1","weight":"20000"}],"confidence":1,"unsure_fields":["party"]}"#)
        .unwrap();
    assert_eq!(sheet.allocations.len(), 1);
    assert_eq!(sheet.unsure_fields, vec!["party".to_owned()]);
    assert!(
        codec
            .allot(
                r#"{"allocations":[{"party":"R","bar_no":"1"}],"confidence":1,"unsure_fields":[]}"#
            )
            .is_err()
    );
}
