//! CR-073 `GET /v1/reports/pending-delivery` mounted in the app (04-lld/10-delta-v053-api.md §1, §3;
//! FR-157): on a real `PgDb` the route serves the CR-056 Postgres report and answers 2026 for any
//! date or party param; without a Postgres handle it is 503 `3004`; it sits inside `edge::wrap`
//! (body cap 413). The real-DB tests print `SKIP db` and return without `TOOLAAH_TEST_DB_URL`.

mod common;

use std::net::SocketAddr;

use common::*;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_core_bin::wire::pending_delivery::PATH;

/// One HTTP/1.1 GET with extra `headers` and `body`; the status, content type and body. With no
/// status line in the answer it panics with the body write and response read results.
async fn request(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    for (name, value) in headers {
        req.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() {
        req.push_str(&format!(
            "content-type: application/json\r\ncontent-length: {}\r\n",
            body.len()
        ));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    // A rejected oversized body may close the socket before all of it is written.
    let wrote = s.write_all(body).await;
    let mut buf = Vec::new();
    let read = s.read_to_end(&mut buf).await;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| {
            panic!(
                "no status line from {path}: body write {wrote:?}, response read {read:?}, {} bytes read: {text:?}",
                buf.len()
            )
        });
    let ct = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-type")
                .then(|| v.trim().to_owned())
        })
        .unwrap_or_default();
    (status, ct, rest.to_owned())
}

/// 11c: booted on `MockDb` (no Postgres handle) the report path is 503 `3004` and health is 200.
#[tokio::test]
async fn pending_delivery_route_unset_slot_is_3004() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let (status, ct, body) = request(app.addr, PATH, &[], b"").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(ct, "application/problem+json");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["code_num"], 3004);
    let (status, _) = get(app.addr, "/v1/healthz").await;
    assert_eq!(status, 200);
    app.stop();
}

/// 11d: a body over the 512 KB edge cap is 413, so the route is inside `edge::wrap`.
#[tokio::test]
async fn pending_delivery_route_body_cap_is_413() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let big = vec![b' '; 512 * 1024 + 1];
    let (status, ct, body) = request(app.addr, PATH, &[], &big).await;
    assert_eq!(status, 413, "{body}");
    assert_eq!(ct, "application/problem+json", "content-type of the 413");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["code_num"], 1004);
    app.stop();
}

#[cfg(feature = "postgres")]
mod pg {
    use std::sync::Arc;

    use sqlx::PgConnection;
    use toolaah_core_bin::app::{PgConnector, Startup};
    use toolaah_core_bin::state::Mode;

    use super::*;

    /// Every `contracts/sql/NNNN_*.sql`, in name order: since CR-062 the report also reads the 0216
    /// view and `delivery_net_alloc_v` (0214-0217), which need 0204-0208. The test database URL
    /// must be a role that can apply them all, not `toolaah_app` (evidence/U2.00z/defects.md D6).
    fn sql() -> Vec<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.as_bytes().iter().take(4).all(u8::is_ascii_digit) && n.ends_with(".sql"))
            .collect();
        files.sort();
        files
    }

    /// Extra request headers.
    type Headers = Vec<(&'static str, &'static str)>;

    const NAME_A: &str = "Asha Silver Traders";
    const NAME_B: &str = "Bala Gold House";

    async fn scalar(c: &mut PgConnection, sql: &'static str, binds: &[&str]) -> i64 {
        let mut q = sqlx::query_scalar(sql);
        for b in binds {
            q = q.bind(*b);
        }
        q.fetch_one(&mut *c).await.unwrap()
    }

    async fn party(c: &mut PgConnection, code: &str, name: &str) -> i64 {
        let le: i64 = sqlx::query_scalar(
            "INSERT INTO legal_entity (name, gstin) VALUES ($1, '27AAAAA0000A1Z5') RETURNING id",
        )
        .bind(name)
        .fetch_one(&mut *c)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(code)
        .bind(name)
        .bind(le)
        .fetch_one(&mut *c)
        .await
        .unwrap()
    }

    async fn trade(
        c: &mut PgConnection,
        party: i64,
        side: &str,
        commodity: i64,
        qty: i64,
        reference: &str,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             tax_profile, promised_date, price_state, serial, ref, source, trade_day, void) \
             VALUES ($1, 'regular', 'FIXED_MCX', $2, $3, $4, '{}'::jsonb, date '2026-12-10', \
             'OPEN_UNPRICED', 1, $5, 'ui', date '2026-12-05', false) RETURNING id",
        )
        .bind(side)
        .bind(party)
        .bind(commodity)
        .bind(qty)
        .bind(reference)
        .fetch_one(&mut *c)
        .await
        .unwrap()
    }

    /// One bar of `weight` received and RELEASED to `trade`: a partial delivery.
    async fn deliver(c: &mut PgConnection, trade: i64, commodity: i64, weight: i64) {
        let receipt: i64 = sqlx::query_scalar(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade)
        .fetch_one(&mut *c)
        .await
        .unwrap();
        let bar: i64 = sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
             SELECT $1, 'L1', 1, $2, $3, 'MMTC', counterparty_id FROM trade WHERE id = $4 \
             RETURNING id",
        )
        .bind(commodity)
        .bind(weight)
        .bind(receipt)
        .bind(trade)
        .fetch_one(&mut *c)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
             VALUES ($1, $2, 'RELEASED', date '2026-12-05')",
        )
        .bind(bar)
        .bind(trade)
        .execute(&mut *c)
        .await
        .unwrap();
    }

    /// Party A buys 100000 silver with 40000 delivered; party B sells 20000 gold.
    async fn seed(db: &TestDb) -> (i64, i64) {
        let mut c = db.connect().await;
        let silver = scalar(
            &mut c,
            "SELECT id FROM commodity WHERE code = $1",
            &["silver"],
        )
        .await;
        let gold = scalar(
            &mut c,
            "SELECT id FROM commodity WHERE code = $1",
            &["gold"],
        )
        .await;
        let a = party(&mut c, "A", NAME_A).await;
        let b = party(&mut c, "B", NAME_B).await;
        let t1 = trade(&mut c, a, "buy", silver, 100_000, "T-1").await;
        deliver(&mut c, t1, silver, 40_000).await;
        trade(&mut c, b, "sell", gold, 20_000, "T-2").await;
        (a, b)
    }

    /// The app through the real `PgConnector` on a fresh seeded schema, with no report wiring
    /// beyond the registry. `None` without a test database.
    async fn boot(name: &str) -> Option<(TestApp, TestDb, (i64, i64))> {
        let files = sql();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let Some(db) = test_db(name, &files).await else {
            require_pg::skip("SKIP db: no test database");
            return None;
        };
        let parties = seed(&db).await;
        let url = std::env::var("TOOLAAH_TEST_DB_URL").ok()?;
        let sep = if url.contains('?') { '&' } else { '?' };
        let scoped = format!("{url}{sep}options=-c%20search_path%3D{}", db.schema);
        let mut config = config();
        config.db_url = scoped.clone();
        config.mon_url = scoped;
        config.standbys_needed = 0;
        let clock = clock();
        let st = Startup {
            mode: Mode::Test,
            clock: clock.clone(),
            config,
            connector: Arc::new(PgConnector::new(clock)),
            deps: Some(deps_ports()),
            wire_extra: Some(Box::new(api_mocks)),
        };
        Some((spawn_app(st).await, db, parties))
    }

    /// 11a: the seeded report as `application/json`, both parties, grand per side.
    #[tokio::test]
    async fn pending_delivery_route_real_pg_report() {
        let Some((app, db, (a, b))) = boot("cr073_report").await else {
            return;
        };
        let (status, ct, body) = request(app.addr, PATH, &[], b"").await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(ct, "application/json");
        let v: Value = serde_json::from_str(&body).unwrap();
        let sections = v["sections"].as_array().unwrap();
        assert_eq!(sections.len(), 2, "{body}");
        assert_eq!(sections[0]["party_id"], a);
        assert_eq!(sections[0]["side"], "buy");
        assert_eq!(sections[0]["booked"], "100000");
        assert_eq!(sections[0]["delivered"], "40000");
        assert_eq!(sections[0]["pending"], "60000");
        assert_eq!(sections[1]["party_id"], b);
        assert_eq!(sections[1]["side"], "sell");
        assert_eq!(sections[1]["pending"], "20000");
        let grand = v["grand"].as_array().unwrap();
        assert_eq!(grand.len(), 2, "{body}");
        assert_eq!(grand[0]["side"], "buy");
        assert_eq!(grand[0]["pending"], "60000");
        assert_eq!(grand[1]["side"], "sell");
        assert_eq!(grand[1]["pending"], "20000");
        assert!(!body.contains(NAME_A) && !body.contains(NAME_B));
        app.stop();
        db.drop_schema().await;
    }

    /// 11b: date and party params in the query, a header or the body are 400 2026, no names.
    #[tokio::test]
    async fn pending_delivery_route_real_pg_2026() {
        let Some((app, db, _)) = boot("cr073_2026").await else {
            return;
        };
        let q = |p: &str| format!("{PATH}?{p}");
        let cases: Vec<(String, Headers, &[u8])> = vec![
            (q("date=2026-12-01"), vec![], b""),
            (q("party_id=1"), vec![], b""),
            (q("counterparty_id=1"), vec![], b""),
            (PATH.to_owned(), vec![("as_of", "2026-12-01")], b""),
            (PATH.to_owned(), vec![], br#"{"from":"2026-12-01"}"#),
        ];
        for (path, headers, body) in cases {
            let (status, ct, text) = request(app.addr, &path, &headers, body).await;
            assert_eq!(status, 400, "{path} {headers:?}: {text}");
            assert_eq!(ct, "application/problem+json");
            let v: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(v["code_num"], 2026, "{text}");
            assert_eq!(v["code"], "PENDING_DELIVERY_PARAM");
            assert!(!v["trace_id"].as_str().unwrap().is_empty());
            assert!(!text.contains(NAME_A) && !text.contains(NAME_B), "{text}");
        }
        app.stop();
        db.drop_schema().await;
    }
}
