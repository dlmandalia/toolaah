//! CR-141: the `Asks` slot from `wire/asks.rs`. With a `PgDb` handle and a valid Settings
//! `default_issuer` it is `OpenAnswer<PgAskStore>`; without the handle, the issuer or the
//! `postgres` feature it stays unset. `Recon` and `Sheet` stay unset (evidence/CR-141/defects.md).
//! The slot tests wire a lazy `PgDb` on an unreachable URL, as `pg_slots.rs` does, so any connect
//! at wire time would show as an open pool connection. The live-DB case needs
//! `TOOLAAH_TEST_DB_URL` and prints `SKIP db` without it.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::*;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;

/// `wire_all` alone on a lazy `PgDb` with `settings`; `with_pg` puts the handle in `Deps.pg`.
fn wired(settings: MapSettings, with_pg: bool) -> (AppState, Arc<PgDb>) {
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
        pg: with_pg.then(|| pg.clone()),
        units: None,
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    if with_pg {
        b.set_pg(pg.clone());
    }
    app::wire_all(&mut b, &deps);
    (b.build(Mode::Test).unwrap(), pg)
}

/// Settings with only `default_issuer` set to `value` (raw JSON text).
fn issuer_setting(value: &'static str) -> MapSettings {
    MapSettings(HashMap::from([("default_issuer", value)]))
}

/// (a) A `PgDb` and issuer 1: `Asks` is set and no pool connection is opened.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn asks_set_with_pg_and_issuer_no_io() {
    let (state, pg) = wired(MapSettings::issuer("1"), true);
    assert!(
        state.ports.asks.is_some(),
        "Asks: OpenAnswer<PgAskStore> (CR-141)"
    );
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
}

/// (b) No `PgDb` handle: `Asks` stays unset even with a valid issuer.
#[tokio::test]
async fn asks_unset_without_pg() {
    let (state, _) = wired(MapSettings::issuer("1"), false);
    assert!(state.ports.asks.is_none(), "Asks needs Deps.pg");
}

/// (c) A missing `default_issuer` or one that is not an issuer id leaves `Asks` unset.
#[tokio::test]
async fn asks_unset_without_valid_issuer() {
    let (state, _) = wired(MapSettings(HashMap::new()), true);
    assert!(state.ports.asks.is_none(), "default_issuer missing");
    for bad in ["0", "-3", "abc"] {
        let (state, _) = wired(issuer_setting(bad), true);
        assert!(state.ports.asks.is_none(), "default_issuer {bad}");
    }
}

/// (c) The JSON string form of an issuer id is accepted.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn asks_set_with_string_issuer() {
    let (state, _) = wired(issuer_setting("\"7\""), true);
    assert!(state.ports.asks.is_some(), "default_issuer \"7\"");
}

/// (d) `Recon` and `Sheet` have no impl buildable from `Deps` (evidence/CR-141/defects.md): both
/// stay unset, so a later stand-in shows up here, while `Asks` is set in the same setup.
#[tokio::test]
async fn recon_and_sheet_unset() {
    let (state, _) = wired(MapSettings::issuer("1"), true);
    assert_eq!(
        state.ports.asks.is_some(),
        cfg!(feature = "postgres"),
        "Asks in the (a) setup"
    );
    assert!(
        state.ports.recon.is_none(),
        "Recon: no UploadReader, no Sheet"
    );
    assert!(state.ports.sheet.is_none(), "Sheet: no seam stores");
}

/// Without the `postgres` feature there is no `PgAskStore`: `Asks` stays unset.
#[cfg(not(feature = "postgres"))]
#[tokio::test]
async fn asks_unset_without_postgres_feature() {
    let (state, _) = wired(MapSettings::issuer("1"), true);
    assert!(state.ports.asks.is_none(), "no postgres feature");
}

/// (e) Live DB: an ask opened through the wired port and answered through it is `ANSWERED` in
/// the `ask` table, with the sender as `answered_by`.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn asks_open_and_answer_live_db() {
    let Some(db) = full_db("cr141_asks").await else {
        return;
    };
    let mut c = db.connect().await;
    let issuer: i64 = sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('Asks Pvt Ltd', '24AAAAA0000A1Z5', '26-27') RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();
    let app = pg_app(&db, issuer).await;
    let asks = app.state.ports.asks.clone().expect("Asks is wired");
    let ask = asks
        .open(AskOpen::new(
            AskKind::Alias,
            "group@g.us",
            r#"{"text":"Who is RJ?"}"#,
        ))
        .await
        .unwrap();
    assert!(ask.q_no.starts_with("Q-"), "q_no {}", ask.q_no);
    let ctx = WriteCtx::new(Source::Wa, "+919800000002");
    asks.answer(&ctx, ask.id, r#"{"party":"Raj Jewels"}"#.into())
        .await
        .unwrap();
    let (state, by): (String, Option<String>) =
        sqlx::query_as("SELECT state, answered_by FROM ask WHERE id = $1")
            .bind(ask.id.get())
            .fetch_one(&mut c)
            .await
            .unwrap();
    assert_eq!(state, "ANSWERED");
    assert_eq!(by.as_deref(), Some("+919800000002"));
    println!("live db: ask {} {} answered", ask.id.get(), ask.q_no);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}
