//! U1.45 M20 `contact_ask` tests: the FR-75 contact ask against mocked `Asks` and `PartyService` ports.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_75;
mod errors;
mod port;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_asks::contact_ask::ContactAsk;
use toolaah_ports::{
    AskOpen, AskRef, Error, ErrorCode, Party, PartyCreate, PartyPatch, Source, WriteCtx,
};
use toolaah_types::{AskId, LegalEntityId, PartyId, TradeId, Version};

// The crate does not enable `toolaah-ports/mock`, so the port mocks are declared here with the
// same names `automock` would give them.
mock! {
    pub Asks {}

    #[async_trait]
    impl toolaah_ports::Asks for Asks {
        async fn open(&self, ask: AskOpen) -> Result<AskRef, Error>;
        async fn answer(&self, ctx: &WriteCtx, id: AskId, answer: String) -> Result<(), Error>;
    }
}

mock! {
    pub PartyService {}

    #[async_trait]
    impl toolaah_ports::PartyService for PartyService {
        async fn create(&self, ctx: &WriteCtx, body: PartyCreate) -> Result<Party, Error>;
        async fn edit(
            &self,
            ctx: &WriteCtx,
            id: PartyId,
            expected: Version,
            patch: PartyPatch,
        ) -> Result<Party, Error>;
        async fn add_alias(
            &self,
            ctx: &WriteCtx,
            id: PartyId,
            expected: Version,
            alias: String,
        ) -> Result<Party, Error>;
        async fn add_number(
            &self,
            ctx: &WriteCtx,
            id: PartyId,
            expected: Version,
            wa_number: String,
        ) -> Result<Party, Error>;
        async fn add_gst_co(
            &self,
            ctx: &WriteCtx,
            id: PartyId,
            expected: Version,
            legal_entity_id: LegalEntityId,
        ) -> Result<Party, Error>;
    }
}

/// Runs a future that never waits; mock port futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const P1: PartyId = PartyId::new(7);
pub const T1: TradeId = TradeId::new(42);
pub const A1: AskId = AskId::new(12);
pub const V3: Version = Version::new(3);
pub const CHAT: &str = "120363000000000001@g.us";

/// The WhatsApp sender of the reply; any group member.
pub fn ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919811111111");
    ctx.msg_id = Some("wamid.reply1".into());
    ctx
}

/// The ask `Q-012` opened for party `P1` and booking `T1` in `CHAT`.
pub fn ask() -> ContactAsk {
    ContactAsk {
        ask_ref: AskRef::new(A1, "Q-012"),
        party_id: P1,
        booking_id: T1,
        chat_jid: CHAT.into(),
    }
}

/// Party `P1` at `version`, as `add_number` returns it.
pub fn party(version: Version) -> Party {
    Party::new(
        P1,
        version,
        PartyCreate::new("ACME", "Acme Bullion", LegalEntityId::new(10)),
    )
}

/// An `Asks` mock that fails the test on any call.
pub fn asks_untouched() -> MockAsks {
    let mut asks = MockAsks::new();
    asks.expect_open().never();
    asks.expect_answer().never();
    asks
}

/// A `PartyService` mock that fails the test on any write.
pub fn parties_untouched() -> MockPartyService {
    let mut parties = MockPartyService::new();
    parties.expect_create().never();
    parties.expect_edit().never();
    parties.expect_add_alias().never();
    parties.expect_add_number().never();
    parties.expect_add_gst_co().never();
    parties
}

/// Asserts `err` has `code`.
pub fn assert_code(err: &Error, code: ErrorCode) {
    assert_eq!(err.code, code, "{err}");
}

/// Asserts a parser `VALIDATION`: one `wa_number` field, and no reply text in `detail`.
pub fn assert_number_invalid(err: &Error, reply: &str) {
    assert_code(err, ErrorCode::Validation);
    assert_eq!(err.fields.len(), 1, "{err:?}");
    assert!(err.fields.iter().all(|f| f.path == "wa_number"), "{err:?}");
    if !reply.trim().is_empty() {
        assert!(!err.detail.contains(reply.trim()), "{err:?}");
    }
}
