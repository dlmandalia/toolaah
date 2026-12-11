#![cfg(feature = "postgres")]
//! CR-117: the `PartyService` slot (`PgPartyService`) and the `PgStorage` behind `DocStore` run on
//! the `PgDb` writes class, not the reads class (evidence/U2.00z/defects.md D1). The slots do not
//! expose their pool, so the test makes one real call through each and counts the open connections
//! per class. Without `TOOLAAH_TEST_DB_URL` it prints `SKIP db` and returns.

mod common;

use std::sync::Arc;

use common::*;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;
use toolaah_types::{DocId, LegalEntityId};

#[tokio::test]
async fn party_and_doc_store_use_the_writes_class() {
    let Some(db) = full_db("cr117_writes").await else {
        return;
    };
    let mut c = db.connect().await;
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Writes Ltd', '24AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap();

    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg.clone()),
        units: None,
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();

    // 1. A party write through the PartyService slot.
    let parties = state.ports.party_service.clone().expect("PartyService");
    let mut body = PartyCreate::new("WRITES", "Writes Ltd", LegalEntityId::new(le));
    body.roles = vec![PartyRole::Client];
    parties
        .create(&WriteCtx::new(Source::Ui, "ui"), body)
        .await
        .unwrap();
    let writes = pg.writes().size();
    assert!(writes >= 1, "party write on the writes class");
    assert_eq!(
        pg.reads().size(),
        0,
        "party write opens no reads connection"
    );

    // 2. A DocStore read that reaches PgStorage (no such version: NotFound).
    let docs = state.ports.doc_store.clone().expect("DocStore");
    let err = docs.file(DocId::new(1), 1).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "{err:?}");
    assert!(
        pg.writes().size() >= writes,
        "DocStore keeps the writes class"
    );
    assert_eq!(pg.reads().size(), 0, "DocStore opens no reads connection");

    drop(state);
    db.drop_schema().await;
}
