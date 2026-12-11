//! U2.40 M05 `send_switch` tests: `SendSwitchCore` against a mocked `SendSwitchStore`
//! (02-prd-channels FR-132; 04-lld/06-delta-v032-data §1, §3; AT-FR-132-a/b at unit level).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_132;
mod default_off;
mod flip;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_party::party_service::CondWrite;
use toolaah_party::send_switch::{SendSwitch, SendSwitchCore, SendSwitchStore};
use toolaah_ports::{Error, ErrorCode, Source, WriteCtx};
use toolaah_types::{PartyId, Version};

mock! {
    pub Store {}

    #[async_trait]
    impl SendSwitchStore for Store {
        async fn get_switch(&self, party_id: PartyId) -> Result<Option<SendSwitch>, Error>;
        async fn insert_switch(&self, switch: SendSwitch) -> Result<CondWrite, Error>;
        async fn update_switch(&self, expected: Version, switch: SendSwitch) -> Result<CondWrite, Error>;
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

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// A store whose write methods all fail the test if called.
pub fn store_no_writes() -> MockStore {
    let mut store = MockStore::new();
    store.expect_insert_switch().never();
    store.expect_update_switch().never();
    store
}

/// No-write store whose reads return `row` for every party.
pub fn reads(row: Option<SendSwitch>) -> MockStore {
    let mut store = store_no_writes();
    store.expect_get_switch().returning(move |_| Ok(row));
    store
}

/// Stored row for `P1`.
pub fn row(send_on: bool, version: i32) -> SendSwitch {
    SendSwitch {
        party_id: P1,
        send_on,
        version: Version::new(version),
    }
}

pub fn core(store: MockStore) -> SendSwitchCore<MockStore> {
    SendSwitchCore::new(store)
}

pub fn assert_code(err: &Error, code: ErrorCode) {
    assert_eq!(err.code, code, "{err:?}");
}
