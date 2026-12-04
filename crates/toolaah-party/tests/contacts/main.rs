//! U2.40 M05 `contacts` tests: `ContactsCore` against an in-memory `ContactStore` fake and a mocked
//! one (02-prd-channels FR-74; 04-lld/06-delta-v032-data §1, §3).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the store signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod errors;
mod fr_74;

use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_party::contacts::{
    Contact, ContactId, ContactInsert, ContactStore, ContactsCore, NewContact,
};
use toolaah_ports::{Error, ErrorCode, Source, WriteCtx};
use toolaah_types::PartyId;

mock! {
    pub Store {}

    #[async_trait]
    impl ContactStore for Store {
        async fn insert_contact(&self, party_id: PartyId, body: NewContact) -> Result<ContactInsert, Error>;
        async fn list_contacts(&self, party_id: PartyId) -> Result<Vec<Contact>, Error>;
        async fn get_contact(&self, party_id: PartyId, id: ContactId) -> Result<Option<Contact>, Error>;
        async fn update_nickname(&self, party_id: PartyId, id: ContactId, nickname: String) -> Result<bool, Error>;
        async fn delete_contact(&self, party_id: PartyId, id: ContactId) -> Result<bool, Error>;
    }
}

/// In-memory `party_contact` with `UNIQUE (party_id, number)` (04-lld/06-delta-v032-data §3).
#[derive(Debug, Default)]
pub struct FakeStore {
    rows: Mutex<Vec<Contact>>,
}

#[async_trait]
impl ContactStore for FakeStore {
    async fn insert_contact(
        &self,
        party_id: PartyId,
        body: NewContact,
    ) -> Result<ContactInsert, Error> {
        let mut rows = self.rows.lock().unwrap();
        if rows
            .iter()
            .any(|c| c.party_id == party_id && c.number == body.number)
        {
            return Ok(ContactInsert::Duplicate);
        }
        let id = ContactId::new(rows.len() as i64 + 1);
        rows.push(Contact {
            id,
            party_id,
            number: body.number,
            nickname: body.nickname,
            source_msg_id: body.source_msg_id,
        });
        Ok(ContactInsert::Inserted(id))
    }

    async fn list_contacts(&self, party_id: PartyId) -> Result<Vec<Contact>, Error> {
        let rows = self.rows.lock().unwrap();
        Ok(rows
            .iter()
            .filter(|c| c.party_id == party_id)
            .cloned()
            .collect())
    }

    async fn get_contact(
        &self,
        party_id: PartyId,
        id: ContactId,
    ) -> Result<Option<Contact>, Error> {
        let rows = self.rows.lock().unwrap();
        Ok(rows
            .iter()
            .find(|c| c.party_id == party_id && c.id == id)
            .cloned())
    }

    async fn update_nickname(
        &self,
        party_id: PartyId,
        id: ContactId,
        nickname: String,
    ) -> Result<bool, Error> {
        let mut rows = self.rows.lock().unwrap();
        match rows
            .iter_mut()
            .find(|c| c.party_id == party_id && c.id == id)
        {
            Some(c) => {
                c.nickname = nickname;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn delete_contact(&self, party_id: PartyId, id: ContactId) -> Result<bool, Error> {
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|c| !(c.party_id == party_id && c.id == id));
        Ok(rows.len() != before)
    }
}

/// Runs a future that never waits; store futures are ready on the first poll.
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
pub const P2: PartyId = PartyId::new(2);

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Wa, "919876543210")
}

pub fn new_contact(number: &str, nickname: &str, source_msg_id: &str) -> NewContact {
    NewContact {
        number: number.to_owned(),
        nickname: nickname.to_owned(),
        source_msg_id: source_msg_id.to_owned(),
    }
}

/// A mock store whose write methods all fail the test if called.
pub fn store_no_writes() -> MockStore {
    let mut store = MockStore::new();
    store.expect_insert_contact().never();
    store.expect_update_nickname().never();
    store.expect_delete_contact().never();
    store
}

/// Asserts `err` is `code` and, when given, names `field` with `rule` in `fields`.
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<(&str, &str)>) {
    assert_eq!(err.code, code, "{err:?}");
    if let Some((path, rule)) = field {
        assert!(
            err.fields.iter().any(|f| f.path == path && f.rule == rule),
            "expected field {path}/{rule} in {err:?}"
        );
    }
}

pub fn core<S: ContactStore>(store: S) -> ContactsCore<S> {
    ContactsCore::new(store)
}
