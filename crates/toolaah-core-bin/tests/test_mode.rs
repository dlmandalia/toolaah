//! CR-129 (D-609): the test-stack boot mode. A `Mode::Prod` start still exits 4 on an unset slot in
//! every build. With the cargo feature `test-clock`, `test_mode::fill_placeholders` fills exactly the
//! unset slots of `PLACEHOLDER_PORTS` (never a set one, nothing at all when another slot is unset),
//! each placeholder answers 3004 with its reason, and `app::start_test_stack` with `site = "test"`
//! boots in `Mode::Test` with the placeholders behind the routes; any other site exits 4 as prod.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use toolaah_core_bin::app::{self, Startup};
use toolaah_core_bin::state::{Mode, Ports};

use common::{FakeConnector, FakeMon, clock, config, deps_ports};

/// `(PORTS name, slot address)` for every slot of `p`, in `PORTS` order; `None` when unset.
fn slots(p: &Ports) -> Vec<(&'static str, Option<*const ()>)> {
    macro_rules! slots {
        ($($field:ident: $Name:ident;)*) => {
            vec![$((
                stringify!($Name),
                p.$field.as_ref().map(|a| Arc::as_ptr(a) as *const ()),
            )),*]
        };
    }
    slots! {
        ledger: Ledger;
        idem: Idem;
        settings: Settings;
        party_service: PartyService;
        alias_matcher: AliasMatcher;
        units: Units;
        pricing: Pricing;
        tax: Tax;
        trade_service: TradeService;
        stock_service: StockService;
        alloc_engine: AllocEngine;
        alloc_service: AllocService;
        excess_ledger: ExcessLedger;
        doc_store: DocStore;
        series: Series;
        render: Render;
        do_service: DoService;
        vault_delivery: VaultDelivery;
        template_store: TemplateStore;
        delivery_service: DeliveryService;
        recon: Recon;
        asks: Asks;
        outbox: Outbox;
        notify: Notify;
        wa_parse: WaParse;
        wa_flow: WaFlow;
        read: Read;
        sheet: Sheet;
        ingest: Ingest;
        ai_adapter: AiAdapter;
        metrics: Metrics;
        note_service: NoteService;
        settle_service: SettleService;
    }
}

/// The names of the unset slots of `p`, in `PORTS` order.
fn unset(p: &Ports) -> Vec<&'static str> {
    slots(p)
        .into_iter()
        .filter_map(|(name, ptr)| ptr.is_none().then_some(name))
        .collect()
}

/// The slots `app::wire_all` leaves unset over `common::deps_ports` on a `MockDb` (no `PgDb`).
fn unset_after_wire_all() -> Vec<&'static str> {
    use toolaah_core_bin::state::{Deps, StateBuilder};
    use toolaah_ports::MockDb;

    let c = clock();
    let dp = deps_ports();
    let deps = Deps {
        db: Arc::new(MockDb::new()),
        clock: c.clone(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    };
    let mut b = StateBuilder::new(c, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    app::wire_all(&mut b, &deps);
    match b.build(Mode::Test) {
        Ok(s) => unset(&s.ports),
        Err(e) => panic!("test build failed: {e}"),
    }
}

/// A `Mode::Prod` startup on a `FakeConnector` with injected deps and no extra wiring.
fn prod_startup() -> Startup {
    Startup {
        mode: Mode::Prod,
        clock: clock(),
        config: config(),
        connector: FakeConnector::ok(FakeMon::healthy()),
        deps: Some(deps_ports()),
        wire_extra: None,
    }
}

/// The exit 4 text `StateBuilder::build(Mode::Prod)` gives for `unset` slots.
fn prod_message(unset: &[&str]) -> String {
    let named: Vec<String> = unset.iter().map(|n| format!("{n} (unset)")).collect();
    format!(
        "prod needs a real impl for every port: {}",
        named.join(", ")
    )
}

#[tokio::test]
async fn prod_start_with_unset_slots_exits_4_naming_each() {
    let unset = unset_after_wire_all();
    assert!(!unset.is_empty());
    let Err(e) = app::start(prod_startup()).await else {
        panic!("prod start with unset slots must fail");
    };
    assert_eq!(e.exit_code(), 4);
    let msg = e.to_string();
    assert!(
        msg.starts_with("prod needs a real impl for every port:"),
        "{msg}"
    );
    assert_eq!(msg, prod_message(&unset));
}

#[cfg(feature = "test-clock")]
mod feature {
    use std::net::SocketAddr;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use toolaah_api::routes::wa::WaOutboxSource;
    use toolaah_clock::UtcTime;
    use toolaah_core_bin::state::{PORTS, StateBuilder};
    use toolaah_core_bin::test_mode::{
        PLACEHOLDER_PORTS, SLOTS, Unwired, fill_placeholders, reason,
    };
    use toolaah_ports::*;
    use toolaah_types::{AskId, CommodityId, DocId, VaultId};

    use super::*;
    use crate::common::get;

    /// A `Ports` with a fresh mock in every slot whose name is not in `skip`.
    fn mocks_except(skip: &[&str]) -> Ports {
        let mut p = Ports::default();
        macro_rules! fill {
            ($($field:ident: $Name:literal => $mock:ident;)*) => {
                $(if !skip.contains(&$Name) {
                    p.$field = Some(Arc::new($mock::new()));
                })*
            };
        }
        fill! {
            ledger: "Ledger" => MockLedger;
            idem: "Idem" => MockIdem;
            settings: "Settings" => MockSettings;
            party_service: "PartyService" => MockPartyService;
            alias_matcher: "AliasMatcher" => MockAliasMatcher;
            units: "Units" => MockUnits;
            pricing: "Pricing" => MockPricing;
            tax: "Tax" => MockTax;
            trade_service: "TradeService" => MockTradeService;
            stock_service: "StockService" => MockStockService;
            alloc_engine: "AllocEngine" => MockAllocEngine;
            alloc_service: "AllocService" => MockAllocService;
            excess_ledger: "ExcessLedger" => MockExcessLedger;
            doc_store: "DocStore" => MockDocStore;
            series: "Series" => MockSeries;
            render: "Render" => MockRender;
            do_service: "DoService" => MockDoService;
            vault_delivery: "VaultDelivery" => MockVaultDelivery;
            template_store: "TemplateStore" => MockTemplateStore;
            delivery_service: "DeliveryService" => MockDeliveryService;
            recon: "Recon" => MockRecon;
            asks: "Asks" => MockAsks;
            outbox: "Outbox" => MockOutbox;
            notify: "Notify" => MockNotify;
            wa_parse: "WaParse" => MockWaParse;
            wa_flow: "WaFlow" => MockWaFlow;
            read: "Read" => MockRead;
            sheet: "Sheet" => MockSheet;
            ingest: "Ingest" => MockIngest;
            ai_adapter: "AiAdapter" => MockAiAdapter;
            metrics: "Metrics" => MockMetrics;
            note_service: "NoteService" => MockNoteService;
            settle_service: "SettleService" => MockSettleService;
        }
        // Shutdown calls `Idem::release_own` on whatever is in the slot.
        if p.idem.is_some() {
            let mut idem = MockIdem::new();
            idem.expect_release_own().returning(|_| Ok(()));
            p.idem = Some(Arc::new(idem));
        }
        p
    }

    #[test]
    fn slot_list_is_ports_and_placeholders_are_a_subset_in_order() {
        assert_eq!(SLOTS, PORTS);
        assert_eq!(PLACEHOLDER_PORTS.len(), 15);
        let in_order: Vec<&str> = PORTS
            .iter()
            .copied()
            .filter(|p| PLACEHOLDER_PORTS.contains(p))
            .collect();
        assert_eq!(in_order, PLACEHOLDER_PORTS);
        assert_eq!(
            PLACEHOLDER_PORTS,
            [
                "Ledger",
                "Units",
                "DoService",
                "VaultDelivery",
                "Recon",
                "Asks",
                "Notify",
                "WaParse",
                "WaFlow",
                "Read",
                "Sheet",
                "Ingest",
                "AiAdapter",
                "Metrics",
                "SettleService",
            ]
        );
    }

    #[test]
    fn fill_placeholders_fills_exactly_the_unset_slots() {
        let mut ports = mocks_except(PLACEHOLDER_PORTS);
        let before = slots(&ports);
        let expected: Vec<&str> = PORTS
            .iter()
            .copied()
            .filter(|p| unset(&ports).contains(p))
            .collect();
        assert_eq!(expected, PLACEHOLDER_PORTS);

        let filled = fill_placeholders(&mut ports).unwrap();
        assert_eq!(filled, expected);
        assert!(unset(&ports).is_empty(), "{:?}", unset(&ports));
        for ((name, was), (_, now)) in before.into_iter().zip(slots(&ports)) {
            if was.is_some() {
                assert_eq!(was, now, "{name}: a set slot was replaced");
            }
        }
    }

    #[test]
    fn unset_slot_without_placeholder_exits_4_and_fills_nothing() {
        let mut skip = PLACEHOLDER_PORTS.to_vec();
        skip.push("Tax");
        let mut ports = mocks_except(&skip);
        let before = slots(&ports);

        let e = fill_placeholders(&mut ports).unwrap_err();
        assert_eq!(e.exit_code(), 4);
        assert_eq!(
            e.to_string(),
            "test stack: no placeholder for unset port(s): Tax"
        );
        assert_eq!(slots(&ports), before, "nothing may be filled");
    }

    fn assert_reason(name: &str, e: Error) {
        assert_eq!(e.code, ErrorCode::Busy, "{name}");
        assert_eq!(e.code.num(), 3004, "{name}");
        assert_eq!(e.detail, reason(name), "{name}");
    }

    #[tokio::test]
    async fn each_placeholder_answers_busy_with_its_reason() {
        assert_eq!(reason("Read"), "port Read not wired in the test stack");
        let p = Unwired;
        let ctx = WriteCtx::new(Source::Ui, "test");

        assert_reason("Ledger", Ledger::verify_chain(&p).await.unwrap_err());
        assert_reason(
            "Units",
            Units::commodity(&p, CommodityId::new(1)).unwrap_err(),
        );
        assert_reason(
            "DoService",
            DoService::approve(&p, &ctx, DocId::new(1))
                .await
                .unwrap_err(),
        );
        assert_reason(
            "VaultDelivery",
            VaultDelivery::deliver(&p, VaultPack::new(VaultId::new(1), Vec::new()))
                .await
                .unwrap_err(),
        );
        assert_reason("Recon", Recon::nightly(&p).await.unwrap_err());
        assert_reason(
            "Asks",
            Asks::answer(&p, &ctx, AskId::new(1), "{}".into())
                .await
                .unwrap_err(),
        );
        assert_reason(
            "Notify",
            Notify::group_note(&p, ErrorCode::Busy).unwrap_err(),
        );
        assert_eq!(
            WaParse::parse(&p, "x", &ParseCtx::default()).unwrap_err(),
            ParseErr::Unknown
        );
        let msg = WaInbound::new("m1", "g@g.us", "s", UtcTime::from_unix_micros(0), false);
        assert_reason("WaFlow", WaFlow::inbound(&p, msg, 0, 0).await.unwrap_err());
        assert_reason(
            "Read",
            Read::dashboard(&p, PageReq::new(1)).await.unwrap_err(),
        );
        assert_reason("Sheet", Sheet::shadow_diff(&p).await.unwrap_err());
        assert_eq!(
            Ingest::doc_extract(&p, &[]).unwrap_err(),
            IngestErr::Corrupt
        );
        assert_reason(
            "AiAdapter",
            AiAdapter::extract(&p, ExtractRequest::default())
                .await
                .unwrap_err(),
        );
        assert_reason(
            "Metrics",
            Metrics::rss(&p, "core".into(), 1).await.unwrap_err(),
        );
        assert_reason(
            "SettleService",
            SettleService::settlement_list(&p).await.unwrap_err(),
        );
        assert_reason(
            "wa_outbox",
            WaOutboxSource::outbox(&p, None, 0).await.unwrap_err(),
        );
    }

    #[tokio::test]
    async fn other_site_exits_4_as_prod() {
        let unset = unset_after_wire_all();
        let c = clock();
        let Err(e) = app::start_test_stack(prod_startup(), "prod", (*c).clone()).await else {
            panic!("a non-test site must start as prod");
        };
        assert_eq!(e.exit_code(), 4);
        assert_eq!(e.to_string(), prod_message(&unset));
    }

    /// One HTTP/1.1 POST of a JSON `body` over a fresh connection; the status and the body.
    async fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text.split(' ').nth(1).map_or(0, |c| c.parse().unwrap_or(0));
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
        (status, body)
    }

    #[tokio::test]
    async fn test_site_boots_with_placeholders_behind_the_routes() {
        // Mocks only where wire_all leaves a slot outside the placeholder list unset.
        let skip: Vec<&str> = PORTS
            .iter()
            .copied()
            .filter(|p| PLACEHOLDER_PORTS.contains(p) || !unset_after_wire_all().contains(p))
            .collect();
        let c = clock();
        let st = Startup {
            mode: Mode::Test,
            clock: c.clone(),
            config: config(),
            connector: FakeConnector::ok(FakeMon::healthy()),
            deps: Some(deps_ports()),
            wire_extra: Some(Box::new(move |b: &mut StateBuilder, _: &_| {
                let mocks = mocks_except(&skip);
                macro_rules! set {
                    ($($field:ident, $setter:ident;)*) => {
                        $(if let Some(m) = mocks.$field.clone() {
                            b.$setter(m);
                        })*
                    };
                }
                set! {
                    ledger, set_ledger; idem, set_idem; settings, set_settings;
                    party_service, set_party_service; alias_matcher, set_alias_matcher;
                    units, set_units; pricing, set_pricing; tax, set_tax;
                    trade_service, set_trade_service; stock_service, set_stock_service;
                    alloc_engine, set_alloc_engine; alloc_service, set_alloc_service;
                    excess_ledger, set_excess_ledger; doc_store, set_doc_store;
                    series, set_series; render, set_render; do_service, set_do_service;
                    vault_delivery, set_vault_delivery; template_store, set_template_store;
                    delivery_service, set_delivery_service; recon, set_recon; asks, set_asks;
                    outbox, set_outbox; notify, set_notify; wa_parse, set_wa_parse;
                    wa_flow, set_wa_flow; read, set_read; sheet, set_sheet; ingest, set_ingest;
                    ai_adapter, set_ai_adapter; metrics, set_metrics;
                    note_service, set_note_service; settle_service, set_settle_service;
                }
            })),
        };
        let started = match app::start_test_stack(st, "test", (*c).clone()).await {
            Ok(a) => a,
            Err(e) => panic!("test stack start failed: exit {}: {e}", e.exit_code()),
        };
        let addr = started.addr();
        let state = started.state().clone();
        assert!(unset(&state.ports).is_empty(), "{:?}", unset(&state.ports));
        let done = tokio::spawn(started.run());

        let (status, body) = get(addr, "/v1/dashboard").await;
        assert_eq!(status, 503, "{body}");
        assert!(body.contains(r#""code_num":3004"#), "{body}");
        assert!(
            body.contains("port Read not wired in the test stack"),
            "{body}"
        );

        let (status, body) = post(addr, "/v1/test/clock", r#"{"advance_ms":1500}"#).await;
        assert_eq!(status, 200, "{body}");

        state.trigger_shutdown();
        assert_eq!(done.await.unwrap(), 0);
    }

    /// The test stack on a real Postgres schema: `PgConnector`, `deps: None` (so `stack_deps`), the
    /// placeholders fill exactly the slots `wire_all` leaves unset there, and `/v1/readyz` is 200.
    #[cfg(feature = "postgres")]
    #[tokio::test]
    #[ignore = "needs TOOLAAH_TEST_DB_URL (a test Postgres)"]
    async fn test_stack_boots_on_postgres_and_is_ready() {
        use toolaah_core_bin::app::{PgConnector, StartConfig};
        use toolaah_core_bin::state::Deps;
        use toolaah_core_bin::test_mode::stack_deps;
        use toolaah_db::db::{DbConfig, PgDb};

        use crate::common::{full_db, scoped_url};

        let Some(db) = full_db("cr129").await else {
            return;
        };
        let c = clock();
        let url = scoped_url(&db.schema);

        // What wire_all leaves unset on this schema, built the way start does.
        let pg = Arc::new(PgDb::new(DbConfig::new(url.clone()), c.clone()).unwrap());
        let dp = stack_deps(&pg, c.clone()).await.unwrap();
        let units = toolaah_commodity::pg::PgUnits::new(pg.reads().clone());
        units.load().await.unwrap();
        let deps = Deps {
            db: pg.clone(),
            clock: c.clone(),
            settings: dp.settings,
            outbox: dp.outbox,
            ledger: dp.ledger,
            pg: Some(pg.clone()),
            units: units.snapshot(),
        };
        let mut b = StateBuilder::new(c.clone(), pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        app::wire_all(&mut b, &deps);
        let expected = unset(&b.build(Mode::Test).unwrap().ports);
        println!("unset after wire_all: {expected:?}");

        let config = StartConfig {
            mon_url: url.clone(),
            db_url: url,
            standbys_needed: 0,
            ..config()
        };
        let st = Startup {
            mode: Mode::Test,
            clock: c.clone(),
            config,
            connector: Arc::new(PgConnector::new(c.clone())),
            deps: None,
            wire_extra: None,
        };
        let started = match app::start_test_stack(st, "test", (*c).clone()).await {
            Ok(a) => a,
            Err(e) => panic!("test stack start failed: exit {}: {e}", e.exit_code()),
        };
        let addr = started.addr();
        let state = started.state().clone();
        let done = tokio::spawn(started.run());
        assert!(unset(&state.ports).is_empty(), "{:?}", unset(&state.ports));

        // A slot holds a placeholder when its probe answers that port's reason.
        let p = &state.ports;
        let ctx = WriteCtx::new(Source::Ui, "test");
        let is_place = |name: &str, e: Option<Error>| e.is_some_and(|e| e.detail == reason(name));
        let mut filled = Vec::new();
        for name in PLACEHOLDER_PORTS {
            let hit = match *name {
                "Ledger" => is_place(name, p.ledger.as_ref().unwrap().verify_chain().await.err()),
                "Units" => is_place(
                    name,
                    p.units
                        .as_ref()
                        .unwrap()
                        .commodity(CommodityId::new(1))
                        .err(),
                ),
                "DoService" => is_place(
                    name,
                    p.do_service
                        .as_ref()
                        .unwrap()
                        .approve(&ctx, DocId::new(1))
                        .await
                        .err(),
                ),
                "VaultDelivery" => is_place(
                    name,
                    p.vault_delivery
                        .as_ref()
                        .unwrap()
                        .deliver(VaultPack::new(VaultId::new(1), Vec::new()))
                        .await
                        .err(),
                ),
                "Recon" => is_place(name, p.recon.as_ref().unwrap().nightly().await.err()),
                "Asks" => is_place(
                    name,
                    p.asks
                        .as_ref()
                        .unwrap()
                        .answer(&ctx, AskId::new(1), "{}".into())
                        .await
                        .err(),
                ),
                "Notify" => is_place(
                    name,
                    p.notify.as_ref().unwrap().group_note(ErrorCode::Busy).err(),
                ),
                "WaParse" => p
                    .wa_parse
                    .as_ref()
                    .unwrap()
                    .parse("", &ParseCtx::default())
                    .is_err_and(|e| e == ParseErr::Unknown),
                "WaFlow" => {
                    let msg =
                        WaInbound::new("m", "g@g.us", "s", UtcTime::from_unix_micros(0), false);
                    is_place(
                        name,
                        p.wa_flow.as_ref().unwrap().inbound(msg, 0, 0).await.err(),
                    )
                }
                "Read" => is_place(
                    name,
                    p.read
                        .as_ref()
                        .unwrap()
                        .dashboard(PageReq::new(1))
                        .await
                        .err(),
                ),
                "Sheet" => is_place(name, p.sheet.as_ref().unwrap().shadow_diff().await.err()),
                "Ingest" => p
                    .ingest
                    .as_ref()
                    .unwrap()
                    .doc_extract(&[])
                    .is_err_and(|e| e == IngestErr::Corrupt),
                "AiAdapter" => is_place(
                    name,
                    p.ai_adapter
                        .as_ref()
                        .unwrap()
                        .extract(ExtractRequest::default())
                        .await
                        .err(),
                ),
                "Metrics" => is_place(
                    name,
                    p.metrics
                        .as_ref()
                        .unwrap()
                        .rss("core".into(), 1)
                        .await
                        .err(),
                ),
                "SettleService" => is_place(
                    name,
                    p.settle_service
                        .as_ref()
                        .unwrap()
                        .settlement_list()
                        .await
                        .err(),
                ),
                other => panic!("no probe for {other}"),
            };
            if hit {
                filled.push(*name);
            }
        }
        println!("placeholders: {filled:?}");
        assert_eq!(filled, expected);

        let mut last = (0, String::new());
        let ready = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                last = get(addr, "/v1/readyz").await;
                if last.0 == 200 {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(ready.is_ok(), "/v1/readyz never 200: {last:?}");
        println!("/v1/readyz: {}", last.0);

        state.trigger_shutdown();
        assert_eq!(done.await.unwrap(), 0);
        db.drop_schema().await;
    }
}
