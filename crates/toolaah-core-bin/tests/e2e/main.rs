#![cfg(feature = "postgres")]
//! U2.00q full DB boot e2e (spec requirement 8; U2.00z Req 9 / AC3 / AC10). On a fresh schema with
//! every `contracts/sql/NNNN_*.sql` applied in name order, the app starts through `app::start`
//! (`Mode::Test`, the real `PgConnector`, the registry's wire files) and the flow runs over HTTP:
//!
//! 1. `POST /v1/receipts` -> 2xx;
//! 2. `POST /v1/allotments/run` -> 2xx;
//! 3. `POST /v1/dos` -> 2xx;
//! 4. `POST /v1/deliveries` (the `DeliveryService::handover` slot) -> 200.
//!
//! Then SQL row checks, the EXTRA_BILLED leg through the `DeliveryService` slot (CR-069's fixed
//! fail-closed reason, no row written) and the 3004 sweep. Every step is checked and every failure
//! is reported; the test fails if any one did not reach its 2xx/`Ok`. No step is replaced by SQL.
//!
//! Preconditions inserted by SQL, each because no wired route creates it: the legal entity,
//! parties, buy and sell trades (`TradeService` is unset), the issuer, the vault and the sell
//! trade's invoice with its `invoice_bar` row (no `InvoiceApi` impl or mount). Test doubles
//! (mocks), each only where main has no impl: `Read` (marked mock; no Db-backed `ReadStore`), and
//! in `Deps` the M04 settings (no Postgres `SettingRows`; `default_issuer`, `fr60_delivery_jid` and
//! the seeded DO number default format) and the M02 ledger (no Postgres `Ledger` impl; U2.07
//! defect 6, #460). Step 3 presents the authority letter and a matching collector in the request
//! (ADR-026, CR-086). Without `TOOLAAH_TEST_DB_URL` the test prints `SKIP db`.

#[path = "../common/mod.rs"]
mod common;
mod kinds;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use async_trait::async_trait;
use common::*;
use sqlx::PgConnection;
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_clock::FakeClock;
use toolaah_core_bin::app::{PgConnector, Startup};
use toolaah_core_bin::state::{DepPorts, Mode, StateBuilder};
use toolaah_core_bin::workers::outbox::SeqJitter;
use toolaah_delivery::pg::EXTRA_BILLING_CLOSED;
use toolaah_do::issue::DO_NUMBER_DEFAULT_FORMAT_KEY;
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::Queue;
use toolaah_ports::*;
use toolaah_types::{EventSeq, Qty, TradeId};

/// `/v1` paths that still answer 503 `3004`, each with the slot it lacks
/// (crates/toolaah-api/src/router.rs; evidence/U2.00q/remaining.md).
const STILL_3004: &[(&str, &str)] = &[
    ("/trades", "TradeService, trade_reader, trade_events"),
    ("/trades/1", "TradeService, trade_reader, trade_events"),
    (
        "/trades/1/events",
        "TradeService, trade_reader, trade_events",
    ),
    ("/trades/1/fix", "TradeService, trade_reader, trade_events"),
    (
        "/trades/1/cancel",
        "TradeService, trade_reader, trade_events",
    ),
    (
        "/trades/1/side-fix",
        "TradeService, trade_reader, trade_events",
    ),
    (
        "/trades/1/premium",
        "TradeService, trade_reader, trade_events",
    ),
];

/// `/v1` paths whose router has every slot set: none may answer 3004. The `Read` routes
/// (`/dashboard`, `/events`, `/pending`, `/status`) are always mounted on the `Read` mock.
const LIVE: &[&str] = &[
    "/receipts",
    "/bars/1",
    "/bars/1/same-distinct",
    "/allotments/run",
    "/allotments/manual",
    "/allotments/impact",
    "/deliveries",
    "/dos",
    "/dos/1/approve",
    "/parties",
    "/parties/1",
    "/parties/1/aliases",
    "/parties/1/numbers",
    "/parties/1/gst-cos",
    "/docs/1/v/1/file",
    "/settings/x",
];

/// Bridge paths: 401 before any 503 while `bridge_auth` is unset (U2.08 D7).
const NO_BRIDGE_AUTH: &[&str] = &[
    "/wa/inbound",
    "/wa/outbox",
    "/wa/outbox/1/ack",
    "/asks/1/answer",
];

/// The run day: `common::START` (2027-01-15 03:00 UTC) is 2027-01-15 in IST.
const DAY: &str = "2027-01-15";

/// Every `contracts/sql/NNNN_*.sql`, in name order.
pub fn all_sql() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| {
            n.len() > 5 && n.as_bytes()[..4].iter().all(u8::is_ascii_digit) && n.ends_with(".sql")
        })
        .collect();
    files.sort();
    files
}

/// A fresh schema with every migration, or `None` (and `SKIP db`) without a test database.
pub async fn full_db(name: &str) -> Option<TestDb> {
    let files = all_sql();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let db = test_db(name, &files).await;
    if db.is_none() {
        println!("SKIP db: TOOLAAH_TEST_DB_URL unset");
    }
    db
}

/// `TOOLAAH_TEST_DB_URL` with the search path on `schema`, for `PgConnector` / `PgDb`.
pub fn scoped_url(schema: &str) -> String {
    let url = std::env::var("TOOLAAH_TEST_DB_URL").unwrap();
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}options=-c%20search_path%3D{schema}")
}

/// M02 ledger double (mock): numbers each append; writes no row. No Postgres `Ledger` exists.
#[derive(Default)]
pub struct SeqLedger(AtomicI64);

#[async_trait]
impl Ledger for SeqLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, _event: NewEvent) -> Result<EventSeq, Error> {
        Ok(EventSeq::new(self.0.fetch_add(1, Ordering::Relaxed) + 1))
    }

    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        self.append(tx, event).await
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Ok(EventSeq::new(self.0.load(Ordering::Relaxed)))
    }
}

/// `Deps` ports: map settings and the ledger double, and the real M21 queue on the schema.
pub fn dep_ports(db: &TestDb, clock: Arc<FakeClock>, settings: MapSettings) -> DepPorts {
    let pool = PgPoolOptions::new().connect_lazy_with(db.opts.clone());
    DepPorts {
        settings: Arc::new(settings),
        outbox: Arc::new(Queue::new(
            Arc::new(PgOutboxStore::new(pool)),
            clock,
            Arc::new(SeqJitter::new(0)),
        )),
        ledger: Arc::new(SeqLedger::default()),
    }
}

/// One HTTP/1.1 request with the write headers; status and body.
async fn send(addr: SocketAddr, method: &str, path: &str, key: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nIdempotency-Key: {key}\r\n\
         X-Source: ui\r\nX-Actor: ui\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

fn code_num(body: &str) -> Option<u16> {
    let rest = body.split_once("\"code_num\":")?.1.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn json_i64(body: &str, key: &str) -> Option<i64> {
    let rest = body.split_once(&format!("\"{key}\":"))?.1.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

async fn id(c: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .fetch_one(c)
        .await
        .unwrap()
}

async fn count(c: &mut PgConnection, sql: &str, bind: i64) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(bind)
        .fetch_one(c)
        .await
        .unwrap()
}

/// Every step's failure, so one run reports them all; the test fails if any is recorded.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn check(&mut self, ok: bool, what: impl Into<String>) -> bool {
        if !ok {
            self.0.push(what.into());
        }
        ok
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_boot_flow() {
    let Some(db) = full_db("e2e").await else {
        return;
    };
    let mut c = db.connect().await;

    // Preconditions (SQL; no wired route creates these rows).
    let le = id(
        &mut c,
        "INSERT INTO legal_entity (name, gstin) VALUES ('E2E Pvt Ltd', '24AAAAA0000A1Z5') RETURNING id",
    )
    .await;
    let supplier = id(
        &mut c,
        &format!(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('MOHAN', 'Mohan Bullion', {le}) RETURNING id"
        ),
    )
    .await;
    let client = id(
        &mut c,
        &format!(
            "INSERT INTO party (code, display_name, legal_entity_id) \
             VALUES ('USHA', 'Usha Jewellers', {le}) RETURNING id"
        ),
    )
    .await;
    let silver = id(&mut c, "SELECT id FROM commodity WHERE code = 'silver'").await;
    // Trades: `/trades*` still answer 3004 (no api trade_reader / trade_events seams; `TradeService`
    // is set since CR-108), so they cannot come over HTTP.
    let trade = |side: &str, party: i64, serial: i32, qty: i64| {
        format!(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             qty_packages, tax_profile, promised_date, price_state, serial, ref, void, source, \
             trade_day) VALUES ('{side}', 'NORMAL', 'OUTRIGHT', {party}, {silver}, {qty}, 1, \
             '{{}}'::jsonb, '{DAY}'::date, 'OPEN_PRICED', {serial}, 'T-{side}-{serial}', false, \
             'ui', '2027-01-14'::date) RETURNING id"
        )
    };
    let buy = id(&mut c, &trade("buy", supplier, 1, 300_000)).await;
    let sell = id(&mut c, &trade("sell", client, 2, 300_000)).await;
    // Issuer and vault: no wired route creates either.
    let issuer = id(
        &mut c,
        "INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('E2E Pvt Ltd', '24AAAAA0000A1Z5', '26-27') RETURNING id",
    )
    .await;
    let vault = id(
        &mut c,
        "INSERT INTO vault (name, delivery_method) VALUES ('E2E vault', 'manual') RETURNING id",
    )
    .await;

    let clock = clock();
    let issuer_text: &'static str = Box::leak(issuer.to_string().into_boxed_str());
    // Settings (precondition; no Postgres `SettingRows`): the wiring keys plus the DO number default
    // format the Settings seed writes (FR-100), which `pack` reads when no custom format is set.
    let mut settings = MapSettings::issuer(issuer_text);
    settings
        .0
        .insert(DO_NUMBER_DEFAULT_FORMAT_KEY, "\"{inv_no}\"");
    let mut config = config();
    config.db_url = scoped_url(&db.schema);
    config.mon_url = config.db_url.clone();
    config.standbys_needed = 0;
    let st = Startup {
        mode: Mode::Test,
        clock: clock.clone(),
        config,
        connector: Arc::new(PgConnector::new(clock.clone())),
        deps: Some(dep_ports(&db, clock.clone(), settings)),
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &_| {
            b.set_read(Arc::new(MockRead::new()));
            b.mark_mock("Read");
        })),
    };
    let app = spawn_app(st).await;
    let addr = app.addr;
    let mut f = Failures::default();

    // AC4 on the booted app.
    let p = &app.state.ports;
    for (name, set) in [
        ("StockService", p.stock_service.is_some()),
        ("AllocService", p.alloc_service.is_some()),
        ("DoService", p.do_service.is_some()),
        ("DeliveryService", p.delivery_service.is_some()),
    ] {
        f.check(set, format!("{name} slot is unset"));
    }

    // 1. Receipt.
    let body = format!(
        r#"{{"trade_id":{buy},"bars":[{{"bar_no":"E2E-1","weight":{{"value":"300100","unit_code":"kg"}},"brand":"MMTC","declared_weight":{{"value":"300100","unit_code":"kg"}}}}]}}"#
    );
    let (status, res) = send(addr, "POST", "/v1/receipts", "e2e-receipt", &body).await;
    f.check(
        (200..300).contains(&status),
        format!("step 1 POST /v1/receipts: {status} {res}"),
    );
    let receipt = json_i64(&res, "receipt_id");

    // 2. Allotment run for the client on the run day.
    let body = format!(r#"{{"date":"{DAY}","party":{client},"peti":1}}"#);
    let (status, res) = send(addr, "POST", "/v1/allotments/run", "e2e-run", &body).await;
    f.check(
        (200..300).contains(&status),
        format!("step 2 POST /v1/allotments/run: {status} {res}"),
    );

    // Invoice of the sell trade (CR-082 link by `booking_id`): no wired route writes an invoice
    // (`InvoiceApi` has no impl and is not mounted, evidence/U2.53/defects.md D3). Seeded as the
    // CR-082 tests do: RECEIVED, its `invoice_bar` row for the received bar while unissued, then the
    // first-CURRENT update. `net_paise` 0 is the CR-082 fixture value; the DO facts have no allotment
    // amount yet (evidence/CR-082/defects.md (b), money ruling open), so no real net is guessed here.
    let invoice = id(
        &mut c,
        &format!(
            "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, \
             booking_id, payload) VALUES ({issuer}, 'E2E/26-27/1', '2026-27', 'RECEIVED', false, \
             {client}, {sell}, '{{\"net_paise\":0}}'::jsonb) RETURNING id"
        ),
    )
    .await;
    sqlx::query(
        "INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) \
         SELECT $1, bar_no, weight FROM bar WHERE bar_no = 'E2E-1'",
    )
    .bind(invoice)
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, \
         issued_at = clock_timestamp(), version = version + 1 WHERE id = $1",
    )
    .bind(invoice)
    .execute(&mut c)
    .await
    .unwrap();

    // 3. DO for the sell trade. ADR-026 / CR-086: the request presents the party's authority letter
    // for this DO and the collector at the counter, whose name and last 4 match it (rule 9). Both
    // come from the request only; nothing is read from past DOs.
    let body = format!(
        r#"{{"trade_ids":[{sell}],"vault_id":{vault},"collector":{{"name":"Ramesh Patel","aadhaar_last4":"4321"}},"authority_letter":{{"collector_name":"Ramesh Patel","aadhaar_last4":"4321","letter_ref":"E2E-AL-1"}}}}"#
    );
    let (status, res) = send(addr, "POST", "/v1/dos", "e2e-do", &body).await;
    f.check(
        (200..300).contains(&status),
        format!("step 3 POST /v1/dos: {status} {res}"),
    );
    let do_doc = json_i64(&res, "id").filter(|_| (200..300).contains(&status));

    // 4. Handover of the sell trade's allocations.
    let allocs: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM allocation WHERE trade_id = $1 ORDER BY id")
            .bind(sell)
            .fetch_all(&mut c)
            .await
            .unwrap();
    let ids: Vec<String> = allocs.iter().map(i64::to_string).collect();
    let body = format!(
        r#"{{"allocations":[{}],"delivery_date":"{DAY}"}}"#,
        ids.join(",")
    );
    let (status, res) = send(addr, "POST", "/v1/deliveries", "e2e-handover", &body).await;
    f.check(
        status == 200,
        format!("step 4 POST /v1/deliveries: {status} {res}"),
    );

    // Row checks: each step's rows exist and belong to the seeded trades.
    let n = count(
        &mut c,
        "SELECT count(*) FROM receipt WHERE trade_id = $1",
        buy,
    )
    .await;
    f.check(n == 1, format!("receipt rows for the buy trade: {n}"));
    if let Some(r) = receipt {
        let n = count(
            &mut c,
            &format!(
                "SELECT count(*) FROM bar WHERE receipt_id = $1 AND supplier_party_id = {supplier} \
                 AND bar_no = 'E2E-1'"
            ),
            r,
        )
        .await;
        f.check(n == 1, format!("bar rows of receipt {r}: {n}"));
    }
    let n = count(
        &mut c,
        "SELECT count(*) FROM allocation a JOIN bar b ON b.id = a.bar_id \
         WHERE a.trade_id = $1 AND b.bar_no = 'E2E-1'",
        sell,
    )
    .await;
    f.check(n == 1, format!("allocation rows for the sell trade: {n}"));
    let n = count(
        &mut c,
        &format!(
            "SELECT count(*) FROM doc d JOIN doc_version v ON v.doc_id = d.id \
             JOIN do_number n ON n.doc_version_id = v.id \
             WHERE d.id = $1 AND d.kind = 'DO' AND d.vault_id = {vault} AND d.issuer_id = {issuer}"
        ),
        do_doc.unwrap_or(0),
    )
    .await;
    f.check(n >= 1, format!("DO doc and do_number rows: {n}"));
    // CR-082 pack stamp: the linked invoice carries the DO's id.
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM invoice WHERE id = $1 AND do_id = $2")
        .bind(invoice)
        .bind(do_doc.unwrap_or(0))
        .fetch_one(&mut c)
        .await
        .unwrap();
    f.check(
        n == 1,
        format!("invoice {invoice} stamped with the DO: {n}"),
    );
    // CR-086 pack row: the DO's collector from the presented authority letter.
    let n = count(
        &mut c,
        "SELECT count(*) FROM do_collector WHERE doc_id = $1 AND collector_name = 'Ramesh Patel' \
         AND aadhaar_last4 = '4321' AND letter_ref = 'E2E-AL-1'",
        do_doc.unwrap_or(0),
    )
    .await;
    f.check(n == 1, format!("do_collector rows of the DO: {n}"));
    let n = count(
        &mut c,
        &format!(
            "SELECT count(*) FROM allocation WHERE trade_id = $1 AND state = 'RELEASED' \
             AND delivery_date = '{DAY}'::date"
        ),
        sell,
    )
    .await;
    f.check(
        n == 1,
        format!("RELEASED allocations of the sell trade: {n}"),
    );

    // EXTRA_BILLED leg through the wired slot: CR-069's fixed fail-closed reason, no row written.
    let asks = count(&mut c, "SELECT count(*) FROM ask WHERE $1 = $1", 0).await;
    let outbox = count(&mut c, "SELECT count(*) FROM outbox WHERE $1 = $1", 0).await;
    match &app.state.ports.delivery_service {
        Some(svc) => {
            let got = svc
                .extra_short(
                    &WriteCtx::new(Source::Ui, "e2e"),
                    TradeId::new(sell),
                    UnitQty::new(Qty::from_e4(310_000), "kg"),
                    true,
                )
                .await;
            f.check(
                matches!(&got, Err(e) if e.code == ErrorCode::Validation
                    && e.detail == EXTRA_BILLING_CLOSED),
                format!("extra-billed leg: want VALIDATION {EXTRA_BILLING_CLOSED:?}, got {got:?}"),
            );
        }
        None => {
            f.check(false, "extra-billed leg: DeliveryService slot is unset");
        }
    }
    let n = count(&mut c, "SELECT count(*) FROM ask WHERE $1 = $1", 0).await;
    f.check(n == asks, format!("extra-billed leg wrote ask rows: {n}"));
    let n = count(&mut c, "SELECT count(*) FROM outbox WHERE $1 = $1", 0).await;
    f.check(
        n == outbox,
        format!("extra-billed leg wrote outbox rows: {n}"),
    );

    // 3004 sweep: exactly the pinned paths answer 503 3004.
    let mut got = Vec::new();
    for path in STILL_3004
        .iter()
        .map(|(p, _)| *p)
        .chain(LIVE.iter().copied())
        .chain(NO_BRIDGE_AUTH.iter().copied())
    {
        let (status, body) = get(addr, &format!("/v1{path}")).await;
        if status == 503 && code_num(&body) == Some(3004) {
            got.push(path);
        }
        if NO_BRIDGE_AUTH.contains(&path) {
            f.check(
                status == 401,
                format!("{path} without bridge_auth: {status}"),
            );
        }
    }
    let want: Vec<&str> = STILL_3004.iter().map(|(p, _)| *p).collect();
    f.check(got == want, format!("paths answering 503 3004: {got:?}"));

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    drop(c);
    db.drop_schema().await;
    assert!(f.0.is_empty(), "e2e failures:\n{}", f.0.join("\n"));
}
