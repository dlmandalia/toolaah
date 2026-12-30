//! CR-211 `wire/ledger.rs`: the Ledger (M02) slot is `Deps.ledger` itself in a `postgres` build
//! with a `PgDb` (where `Deps.ledger` is `deps_prod::prod_ledger`, the `PgLedger`), and stays
//! unset otherwise, so prod still exits 4 naming `Ledger (unset)`. No test needs a live database:
//! the `PgDb` is lazy and unreachable, and `MockDb` panics on any call.

mod common;

use std::sync::Arc;

use common::*;
#[cfg(feature = "postgres")]
use toolaah_core_bin::app;
#[cfg(feature = "postgres")]
use toolaah_core_bin::deps_prod;
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;

/// A lazy `PgDb` on an unreachable address; building it opens no connection.
fn lazy_pg() -> Arc<PgDb> {
    Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock(),
        )
        .unwrap(),
    )
}

fn builder(db: Arc<dyn Db>) -> StateBuilder {
    StateBuilder::new(clock(), db, Arc::new(FakeMon::healthy()))
}

/// CR-211 (5a): with a `PgDb`, the slot is the very `prod_ledger` `PgLedger` in `Deps.ledger`;
/// after `wire_all` prod exits 4 on other rows only, and wiring opened no connection.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn cr_211_pg_build_sets_ledger_from_deps() {
    let pg = lazy_pg();
    let ledger = deps_prod::prod_ledger(&pg).unwrap();
    let deps = Deps {
        db: pg.clone(),
        clock: clock(),
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: ledger.clone(),
        pg: Some(pg.clone()),
        units: None,
    };

    let mut b = builder(pg.clone());
    wire::ledger::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    let slot = state.ports.ledger.as_ref().expect("Ledger slot set");
    assert_eq!(
        Arc::as_ptr(slot) as *const (),
        Arc::as_ptr(&ledger) as *const (),
        "the slot holds the Deps.ledger Arc, not a new ledger"
    );
    drop(state);

    let mut b = builder(pg.clone());
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    let err = b
        .build(Mode::Prod)
        .err()
        .expect("prod refuses other open slots");
    assert_eq!(err.exit_code(), 4);
    let text = err.to_string();
    for row in ["Ledger (unset)", "Ledger (mock)"] {
        assert!(!text.contains(row), "{row} in: {text}");
    }
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

/// CR-211 (5b): without a `PgDb` the slot stays unset and prod exit 4 names `Ledger (unset)`.
#[cfg(feature = "postgres")]
#[test]
fn cr_211_no_pg_leaves_ledger_unset() {
    let dp = deps_ports();
    let deps = Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    };

    let mut b = builder(Arc::new(MockDb::new()));
    wire::ledger::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(state.ports.ledger.is_none(), "no PgDb, no Ledger");
    drop(state);

    let mut b = builder(Arc::new(MockDb::new()));
    app::wire_all(&mut b, &deps);
    let err = b.build(Mode::Prod).err().expect("prod refuses unset slots");
    assert_eq!(err.exit_code(), 4);
    let text = err.to_string();
    assert!(text.contains("Ledger (unset)"), "no Ledger row in: {text}");
}

/// CR-211 (5c): without the `postgres` feature the slot stays unset even with a `PgDb`, and prod
/// exit 4 names `Ledger (unset)`.
#[cfg(not(feature = "postgres"))]
#[tokio::test]
async fn cr_211_no_postgres_feature_leaves_ledger_unset() {
    let pg = lazy_pg();
    let dp = deps_ports();
    let deps = Deps {
        db: pg.clone(),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: Some(pg.clone()),
        units: None,
    };

    let mut b = builder(pg.clone());
    wire::ledger::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    assert!(
        state.ports.ledger.is_none(),
        "no postgres feature, no Ledger"
    );
    drop(state);

    let mut b = builder(pg.clone());
    wire::ledger::wire(&mut b, &deps);
    let err = b.build(Mode::Prod).err().expect("prod refuses unset slots");
    assert_eq!(err.exit_code(), 4);
    let text = err.to_string();
    assert!(text.contains("Ledger (unset)"), "no Ledger row in: {text}");
}
