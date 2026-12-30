#![cfg(feature = "postgres")]
//! U2.00q AC4: with a `PgDb` handle the registry's wire files set `StockService`, `AllocService`,
//! `DoService` and `DeliveryService` (the last two given the `Deps.units` snapshot `app::start`
//! loads), and wiring opens no connection. The handle is a lazy `PgDb` on an unreachable URL, so
//! any connect at wire time would show as an open pool connection.
//! CR-108: `Idem` (`PgClaimStore`) and `TradeService` are set too; CR-115: the api seams
//! `trade_reader` and `trade_events`. CR-212 (ADR-051 ruling 5): `VaultDelivery` (`PgVaultDelivery`) is set too.
//! CR-139: `Units` (the `Deps.units` snapshot) and `Ingest` (`PassIngest`) are set too.
//! No test database is needed.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::*;
use toolaah_commodity::units::CommodityUnits;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;

/// `wire_all` alone (no `wire_extra`) on a lazy `PgDb`, with `settings` and `units` in `Deps`.
async fn wired(settings: MapSettings, units: Option<Arc<CommodityUnits>>) -> (AppState, Arc<PgDb>) {
    let clock = clock();
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock.clone(),
        )
        .unwrap(),
    );
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(settings),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg.clone()),
        units,
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    (b.build(Mode::Test).unwrap(), pg)
}

/// A snapshot in place of the one `app::start` loads (CR-085 `PgUnits`); no test database here.
fn snapshot() -> Option<Arc<CommodityUnits>> {
    Some(Arc::new(
        CommodityUnits::new(Vec::new(), Vec::new(), Vec::new()).unwrap(),
    ))
}

#[tokio::test]
async fn pg_slots_set_with_no_io() {
    let (state, pg) = wired(MapSettings::issuer("1"), snapshot()).await;
    let p = &state.ports;
    assert!(p.stock_service.is_some(), "StockService");
    assert!(p.alloc_service.is_some(), "AllocService");
    assert!(p.do_service.is_some(), "DoService");
    assert!(p.delivery_service.is_some(), "DeliveryService");
    assert!(p.pricing.is_some(), "Pricing");
    // ADR-051 ruling 5 (CR-212): PgVaultDelivery whenever Deps.pg is present.
    assert!(
        p.vault_delivery.is_some(),
        "VaultDelivery: PgVaultDelivery (CR-212)"
    );
    assert!(
        p.trade_service.is_some(),
        "TradeService: PgTradeService over the Postgres Idem (CR-108)"
    );
    assert!(
        p.idem.is_some(),
        "Idem: IdemService over PgClaimStore (CR-108)"
    );
    assert!(
        state.trade_reader.is_some() && state.trade_events.is_some(),
        "trade_reader / trade_events: the api seams over PgTrade (CR-115)"
    );
    assert!(p.units.is_some(), "Units: the Deps.units snapshot (CR-139)");
    assert!(p.asks.is_some(), "Asks: OpenAnswer<PgAskStore> (CR-141)");
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

/// `PgAskStore` needs the `default_issuer`; without it `DoService` stays unset (fail closed).
#[tokio::test]
async fn do_service_unset_without_default_issuer() {
    let (state, _) = wired(MapSettings(HashMap::new()), snapshot()).await;
    assert!(
        state.ports.do_service.is_none(),
        "DoService needs default_issuer"
    );
    assert!(state.ports.stock_service.is_some(), "StockService");
}

/// Without a loaded `Units` snapshot `AllocService` and `DeliveryService` stay unset (fail closed).
#[tokio::test]
async fn alloc_and_delivery_unset_without_units() {
    let (state, _) = wired(MapSettings::issuer("1"), None).await;
    let p = &state.ports;
    assert!(p.alloc_service.is_none(), "AllocService needs units");
    assert!(p.delivery_service.is_none(), "DeliveryService needs units");
    assert!(p.stock_service.is_some() && p.do_service.is_some());
}

/// No `PgDb` handle (`FakeConnector`, `MockDb`): none of the U2.00q slots is set.
#[tokio::test]
async fn no_handle_leaves_u2_00q_slots_unset() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let p = &app.state.ports;
    assert!(app.state.pg.is_none());
    assert!(p.stock_service.is_none() && p.alloc_service.is_none());
    assert!(p.do_service.is_none() && p.delivery_service.is_none());
    assert!(p.vault_delivery.is_none() && p.trade_service.is_none());
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}
