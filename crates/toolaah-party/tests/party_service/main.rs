//! U1.7 M05 `party_service` tests: `PartyCore` against a mocked `PartyStore` (AT-FR-105-a, AT-FR-4-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_105;
mod at_fr_4;
mod errors;
mod port;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_party::party_service::{CondWrite, PartyCore, PartyRecord, PartyStore};
use toolaah_ports::{Error, ErrorCode, Party, PartyCreate, PartyRole};
use toolaah_types::{LegalEntityId, PartyId, Version};

mock! {
    pub Store {}

    #[async_trait]
    impl PartyStore for Store {
        async fn get_party(&self, id: PartyId) -> Result<Option<PartyRecord>, Error>;
        async fn legal_entity_exists(&self, id: LegalEntityId) -> Result<bool, Error>;
        async fn code_in_use(&self, code: String, exclude: Option<PartyId>) -> Result<bool, Error>;
        async fn insert_party(&self, body: PartyCreate) -> Result<PartyId, Error>;
        async fn update_party(&self, expected: Version, party: Party) -> Result<CondWrite, Error>;
        async fn insert_gst_co(
            &self,
            id: PartyId,
            expected: Version,
            next: Version,
            legal_entity_id: LegalEntityId,
        ) -> Result<CondWrite, Error>;
    }
}

/// Runs a future that never waits; mock store futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const P1: PartyId = PartyId::new(1);
pub const LE_OWN: LegalEntityId = LegalEntityId::new(10);
pub const LE_LINK: LegalEntityId = LegalEntityId::new(11);
pub const LE_OTHER: LegalEntityId = LegalEntityId::new(12);

/// A store whose write methods all fail the test if called.
pub fn store_no_writes() -> MockStore {
    let mut store = MockStore::new();
    store.expect_insert_party().never();
    store.expect_update_party().never();
    store.expect_insert_gst_co().never();
    store
}

/// Party `P1` at `version`, own GST company `LE_OWN`, client role.
pub fn party(version: Version) -> Party {
    let mut body = PartyCreate::new("ACME", "Acme Bullion", LE_OWN);
    body.roles = vec![PartyRole::Client];
    Party::new(P1, version, body)
}

/// Stored record for `party(version)` with the given extra `party_gst_co` links.
pub fn record(version: Version, links: &[LegalEntityId]) -> PartyRecord {
    PartyRecord {
        party: party(version),
        gst_cos: links.to_vec(),
    }
}

pub fn core(store: MockStore) -> PartyCore<MockStore> {
    PartyCore::new(store)
}

/// Asserts `err` is `code` and, when given, names `field` in `fields`.
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<&str>) {
    assert_eq!(err.code, code, "{err:?}");
    if let Some(field) = field {
        assert!(
            err.fields.iter().any(|f| f.path == field),
            "expected field {field} in {err:?}"
        );
    }
}
