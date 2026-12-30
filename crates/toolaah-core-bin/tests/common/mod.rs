//! Shared harness for the core-bin integration tests (U2.01; 04-lld/02-w2-wiring §1): a test-mode
//! `StateBuilder`/`AppState` on `FakeClock` with port mocks, an app spawner, readiness setters and
//! the test database. Later `tests/wire_<res>.rs` and `tests/workers.rs` reuse it.
#![allow(dead_code)]

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
pub mod require_pg;

use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::PgConnectOptions;
#[cfg(feature = "postgres")]
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use toolaah_clock::{Clock, FakeClock, UtcTime};
#[cfg(feature = "postgres")]
use toolaah_core_bin::app::PgConnector;
use toolaah_core_bin::app::{self, App, Connected, Connector, StartConfig, Startup};
use toolaah_core_bin::config::SyncMode;
use toolaah_core_bin::state::{
    AckGate, AppState, BoxFut, DepPorts, Deps, FenceProbe, Mode, Mon, Standby, StateBuilder,
};
#[cfg(feature = "postgres")]
use toolaah_core_bin::workers::outbox::SeqJitter;
#[cfg(feature = "postgres")]
use toolaah_do::issue::DO_NUMBER_DEFAULT_FORMAT_KEY;
#[cfg(feature = "postgres")]
use toolaah_outbox::pg::PgOutboxStore;
#[cfg(feature = "postgres")]
use toolaah_outbox::queue::Queue;
use toolaah_ports::*;
use toolaah_types::EventSeq;

/// 2027-01-15 03:00 UTC, an arbitrary fixed start.
pub const START: i64 = 1_800_000_000_000_000;

pub fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(UtcTime::from_unix_micros(START)))
}

/// Mon handle with scripted answers.
pub struct FakeMon {
    pub probe: Mutex<FenceProbe>,
    pub l0: u64,
}

impl FakeMon {
    /// A healthy primary: writable, WAL end ahead of the standby, L0 = 0x1000.
    pub fn healthy() -> FakeMon {
        FakeMon::with(
            FenceProbe {
                read_only: false,
                wal_end: 0x2000,
                standby_flush: Some(0x2000),
            },
            0x1000,
        )
    }

    pub fn with(probe: FenceProbe, l0: u64) -> FakeMon {
        FakeMon {
            probe: Mutex::new(probe),
            l0,
        }
    }
}

impl Mon for FakeMon {
    fn fence_probe(&self) -> BoxFut<'_, FenceProbe> {
        let p = self.probe.lock().unwrap().clone();
        Box::pin(async move { Ok(p) })
    }

    fn current_wal_lsn(&self) -> BoxFut<'_, u64> {
        let l0 = self.l0;
        Box::pin(async move { Ok(l0) })
    }

    fn standbys(&self) -> BoxFut<'_, Vec<Standby>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// Connector that hands out a `MockDb` and the given mon, or always fails.
pub struct FakeConnector {
    pub db: Arc<MockDb>,
    pub mon: Arc<FakeMon>,
    pub fail: bool,
}

impl FakeConnector {
    pub fn ok(mon: FakeMon) -> Arc<FakeConnector> {
        Arc::new(FakeConnector {
            db: Arc::new(MockDb::new()),
            mon: Arc::new(mon),
            fail: false,
        })
    }

    pub fn down() -> Arc<FakeConnector> {
        Arc::new(FakeConnector {
            db: Arc::new(MockDb::new()),
            mon: Arc::new(FakeMon::healthy()),
            fail: true,
        })
    }
}

impl Connector for FakeConnector {
    fn connect<'a>(&'a self, _cfg: &'a StartConfig) -> BoxFut<'a, Connected> {
        Box::pin(async move {
            if self.fail {
                return Err(Error::new(ErrorCode::Internal, "connection refused"));
            }
            Ok(Connected {
                db: self.db.clone(),
                pg: None,
                mon: self.mon.clone(),
            })
        })
    }
}

/// Ack gate that releases every wait at once.
pub struct OpenAck;

impl AckGate for OpenAck {
    fn wait(&self, _lsn: u64) -> BoxFut<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// `Deps` ports: map settings with the `default_issuer` the U2.00q wiring reads, and port mocks.
pub fn deps_ports() -> DepPorts {
    DepPorts {
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
    }
}

pub fn config() -> StartConfig {
    StartConfig {
        db_url: "postgres://toolaah_app@127.0.0.1:1/none".into(),
        mon_url: "postgres://toolaah_mon@127.0.0.1:1/none".into(),
        listen: SocketAddr::from(([127, 0, 0, 1], 0)),
        standbys_needed: 1,
        sync_mode: SyncMode::Vps,
        sync_standbys: vec!["vps".into()],
        ai_adapter_url: None,
    }
}

/// Sets the two ports the api router needs (`Read`, `Settings`) as marked mocks.
pub fn api_mocks(b: &mut StateBuilder, _d: &Deps) {
    b.set_read(Arc::new(MockRead::new()));
    b.set_settings(Arc::new(not_found_settings()));
    b.mark_mock("Read");
    b.mark_mock("Settings");
}

/// A `MockSettings` whose `get` answers NOT_FOUND for every key, like `PgSettingRows` and
/// `MapSettings` do for a missing key; the outbox worker reads `features.sheet` (CR-212).
#[allow(clippy::result_large_err)]
pub fn not_found_settings() -> MockSettings {
    let mut s = MockSettings::new();
    s.expect_get()
        .returning(|_| Err(Error::new(ErrorCode::NotFound, "setting key not found")));
    s
}

/// A test-mode startup on `clock` with the api mocks, plus `extra` wiring after them.
pub fn startup(
    clock: Arc<FakeClock>,
    connector: Arc<dyn Connector>,
    extra: impl FnOnce(&mut StateBuilder, &Deps) + Send + 'static,
) -> Startup {
    Startup {
        mode: Mode::Test,
        clock,
        config: config(),
        connector,
        deps: Some(deps_ports()),
        wire_extra: Some(Box::new(move |b: &mut StateBuilder, d: &Deps| {
            api_mocks(b, d);
            extra(b, d);
        })),
    }
}

/// A bound app: base URL, its state, and the task that runs it until shutdown.
pub struct TestApp {
    pub addr: SocketAddr,
    pub base: String,
    pub state: AppState,
    pub done: JoinHandle<u8>,
}

impl TestApp {
    /// Programmatic shutdown (test mode).
    pub fn stop(&self) {
        self.state.trigger_shutdown();
    }
}

/// Starts the app (steps 3-10) and runs it in a task.
pub async fn spawn_app(st: Startup) -> TestApp {
    let app: App = match app::start(st).await {
        Ok(app) => app,
        Err(e) => panic!("start failed: exit {}: {e}", e.exit_code()),
    };
    let addr = app.addr();
    let state = app.state().clone();
    let done = tokio::spawn(app.run());
    TestApp {
        addr,
        base: format!("http://{addr}"),
        state,
        done,
    }
}

/// A test-mode state with no server: `MockDb`, a healthy mon and the api mocks.
pub fn test_state(clock: Arc<FakeClock>) -> AppState {
    let mut b = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    b.set_read(Arc::new(MockRead::new()));
    match b.build(Mode::Test) {
        Ok(s) => s,
        Err(e) => panic!("test build failed: {e}"),
    }
}

/// Readiness inputs all good (quorum read now, streaming, lag 0, not fenced, workers healthy);
/// the `ack` slot is left as it is.
pub fn set_inputs_good(state: &AppState, clock: &FakeClock) {
    let r = &state.ready;
    r.set_db_ok(true);
    r.set_quorum_ok_at(clock.monotonic());
    r.set_standbys_needed(1);
    r.set_streaming(true);
    r.set_flush_lag_ms(0);
    r.set_fenced(false);
    r.set_unhealthy_workers(0);
}

/// One HTTP/1.1 GET over a fresh connection; the status and the body.
pub async fn get(addr: SocketAddr, path: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text.split(' ').nth(1).map_or(0, |c| c.parse().unwrap_or(0));
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

/// Lets spawned tasks on a current-thread runtime run.
pub async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// Moves `clock` forward in `step`s up to `total`, letting tasks run after each step.
pub async fn advance(clock: &FakeClock, total: Duration, step: Duration) {
    let mut done = Duration::ZERO;
    while done < total {
        let d = step.min(total - done);
        clock.advance(d);
        done += d;
        settle().await;
    }
}

/// A fresh schema on the test database with the named `contracts/sql` files applied.
#[derive(Clone)]
pub struct TestDb {
    pub opts: PgConnectOptions,
    pub schema: String,
}

impl TestDb {
    pub async fn connect(&self) -> PgConnection {
        PgConnection::connect_with(&self.opts).await.unwrap()
    }

    pub async fn drop_schema(self) {
        let mut c = self.connect().await;
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then `files` from `contracts/sql`;
/// `None` when the variable is unset.
pub async fn test_db(name: &str, files: &[&str]) -> Option<TestDb> {
    let url = std::env::var("TOOLAAH_TEST_DB_URL").unwrap_or_default();
    if url.is_empty() {
        return None;
    }
    let schema = format!("u2_01_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in files {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    Some(TestDb { opts, schema })
}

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
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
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
#[cfg(feature = "postgres")]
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

/// The app on `db` (a `full_db` schema) booted as `e2e_boot_flow` boots it: `Mode::Test`, the real
/// `PgConnector` on the schema with no standby, `dep_ports` with the seeded `issuer` and the DO
/// number default format, and only the `Read` port set as a marked mock.
#[cfg(feature = "postgres")]
pub async fn pg_app(db: &TestDb, issuer: i64) -> TestApp {
    let clock = clock();
    let issuer_text: &'static str = Box::leak(issuer.to_string().into_boxed_str());
    let mut settings = MapSettings::issuer(issuer_text);
    settings
        .0
        .insert(DO_NUMBER_DEFAULT_FORMAT_KEY, "\"{inv_no}\"");
    let db_url = scoped_url(&db.schema);
    let config = StartConfig {
        mon_url: db_url.clone(),
        db_url,
        standbys_needed: 0,
        ..config()
    };
    spawn_app(Startup {
        mode: Mode::Test,
        clock: clock.clone(),
        config,
        connector: Arc::new(PgConnector::new(clock.clone())),
        deps: Some(dep_ports(db, clock.clone(), settings)),
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &_| {
            b.set_read(Arc::new(MockRead::new()));
            b.mark_mock("Read");
        })),
    })
    .await
}

/// Waits (wall time, bounded) until `f` holds, yielding between checks.
pub async fn eventually(mut f: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !f() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

/// Every port slot set with a fresh mock except `skip`.
pub fn fill_except(b: &mut StateBuilder, skip: &str) {
    macro_rules! fill {
        ($($name:literal => $setter:ident($mock:ident);)*) => {
            $(if $name != skip {
                b.$setter(Arc::new($mock::new()));
            })*
        };
    }
    fill! {
        "Ledger" => set_ledger(MockLedger);
        "Idem" => set_idem(MockIdem);
        "Settings" => set_settings(MockSettings);
        "PartyService" => set_party_service(MockPartyService);
        "AliasMatcher" => set_alias_matcher(MockAliasMatcher);
        "Units" => set_units(MockUnits);
        "Pricing" => set_pricing(MockPricing);
        "Tax" => set_tax(MockTax);
        "TradeService" => set_trade_service(MockTradeService);
        "StockService" => set_stock_service(MockStockService);
        "AllocEngine" => set_alloc_engine(MockAllocEngine);
        "AllocService" => set_alloc_service(MockAllocService);
        "ExcessLedger" => set_excess_ledger(MockExcessLedger);
        "DocStore" => set_doc_store(MockDocStore);
        "Series" => set_series(MockSeries);
        "Render" => set_render(MockRender);
        "DoService" => set_do_service(MockDoService);
        "VaultDelivery" => set_vault_delivery(MockVaultDelivery);
        "TemplateStore" => set_template_store(MockTemplateStore);
        "DeliveryService" => set_delivery_service(MockDeliveryService);
        "Recon" => set_recon(MockRecon);
        "Asks" => set_asks(MockAsks);
        "Outbox" => set_outbox(MockOutbox);
        "Notify" => set_notify(MockNotify);
        "WaParse" => set_wa_parse(MockWaParse);
        "WaFlow" => set_wa_flow(MockWaFlow);
        "Read" => set_read(MockRead);
        "Sheet" => set_sheet(MockSheet);
        "Ingest" => set_ingest(MockIngest);
        "AiAdapter" => set_ai_adapter(MockAiAdapter);
        "Metrics" => set_metrics(MockMetrics);
        "NoteService" => set_note_service(MockNoteService);
        "SettleService" => set_settle_service(MockSettleService);
    }
}

/// M04 settings over a fixed map; there is no Postgres `SettingRows` (evidence/U2.07/defects.md).
pub struct MapSettings(pub std::collections::HashMap<&'static str, &'static str>);

impl MapSettings {
    /// The keys the U2.00q wiring reads: `default_issuer` (issuer 1) and `fr60_delivery_jid`.
    pub fn issuer(issuer: &'static str) -> MapSettings {
        MapSettings(std::collections::HashMap::from([
            ("default_issuer", issuer),
            ("fr60_delivery_jid", "\"lks-delivery@g.us\""),
        ]))
    }
}

#[async_trait::async_trait]
impl Settings for MapSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match self.0.get(key) {
            Some(v) => Ok(Setting::new(key, toolaah_types::Version::INITIAL, *v)),
            None => Err(Error::new(ErrorCode::NotFound, "setting key not found")),
        }
    }

    async fn set(
        &self,
        _: &WriteCtx,
        _: &str,
        _: toolaah_types::Version,
        _: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "read-only test settings"))
    }
}

/// Shared order log for the shutdown tests.
pub type Log = Arc<Mutex<Vec<String>>>;
