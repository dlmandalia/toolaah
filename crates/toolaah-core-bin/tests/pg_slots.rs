#![cfg(feature = "postgres")]
//! U2.00q AC4: with a `PgDb` handle the registry's wire files set `StockService`, `AllocService`,
//! `DoService` and `DeliveryService`, and wiring opens no connection. The handle is a lazy `PgDb`
//! on an unreachable URL, so any connect at wire time would show as an open pool connection.
//! `VaultDelivery` and `TradeService` stay unset (evidence/U2.00q/remaining.md). No test database
//! is needed.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::*;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;

/// `wire_all` alone (no `wire_extra`) on a lazy `PgDb`, with `settings` in `Deps`.
async fn wired(settings: MapSettings) -> (AppState, Arc<PgDb>) {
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
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    (b.build(Mode::Test).unwrap(), pg)
}

#[tokio::test]
async fn pg_slots_set_with_no_io() {
    let (state, pg) = wired(MapSettings::issuer("1")).await;
    let p = &state.ports;
    assert!(p.stock_service.is_some(), "StockService");
    assert!(p.alloc_service.is_some(), "AllocService");
    assert!(p.do_service.is_some(), "DoService");
    assert!(p.delivery_service.is_some(), "DeliveryService");
    // Listed as undelivered in evidence/U2.00q/remaining.md.
    assert!(
        p.vault_delivery.is_none(),
        "VaultDelivery: no MailTransport"
    );
    assert!(
        p.trade_service.is_none(),
        "TradeService: no Postgres ClaimStore"
    );
    assert!(p.pricing.is_none(), "Pricing: no M07 impl");
    assert!(p.idem.is_none(), "Idem: never the in-memory MemStore");
    assert!(p.units.is_none(), "Units: no loader");
    assert!(p.asks.is_none(), "Asks: U2.07 owns the slot");
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

/// `PgAskStore` needs the `default_issuer`; without it `DoService` stays unset (fail closed).
#[tokio::test]
async fn do_service_unset_without_default_issuer() {
    let (state, _) = wired(MapSettings(HashMap::new())).await;
    assert!(
        state.ports.do_service.is_none(),
        "DoService needs default_issuer"
    );
    assert!(state.ports.stock_service.is_some(), "StockService");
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
