//! U2.33 M20 `pack_list_gate` tests: the pack-list ask opens only when M16 emitted a packing-list
//! part (FR-124; AT-FR-124-a, AT-FR-124-c; 04-lld/05-delta-v027-layout.md §1), against a counting
//! `Asks` fake.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the port signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_asks::pack_list_gate::open_if_emitted;
use toolaah_ports::{AskKind, AskOpen, AskRef, Asks, DocKind, Error, ErrorCode, WriteCtx};
use toolaah_types::AskId;

/// Runs a future that never waits; the fake's futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// `Asks` fake: counts `open` calls, records each `AskOpen`, and fails when `fail` is set.
#[derive(Default)]
struct FakeAsks {
    opens: AtomicUsize,
    answers: AtomicUsize,
    opened: Mutex<Vec<AskOpen>>,
    fail: Option<ErrorCode>,
}

#[async_trait]
impl Asks for FakeAsks {
    async fn open(&self, ask: AskOpen) -> Result<AskRef, Error> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        if let Some(code) = self.fail {
            return Err(Error::new(code, "from port"));
        }
        self.opened.lock().unwrap().push(ask);
        Ok(AskRef::new(AskId::new(7), "Q-007"))
    }

    async fn answer(&self, _ctx: &WriteCtx, _id: AskId, _answer: String) -> Result<(), Error> {
        self.answers.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

impl FakeAsks {
    fn calls(&self) -> usize {
        self.opens.load(Ordering::SeqCst) + self.answers.load(Ordering::SeqCst)
    }
}

const JID: &str = "120363000000000001@g.us";
const PAYLOAD: &str = r#"{"pack_list":true}"#;

#[test]
fn at_fr_124_a_no_ask_when_no_packing_list() {
    // Sale promised 30-11, today 27-11: M16 emitted nothing, so no pack-list ask.
    let asks = FakeAsks::default();
    let out = block_on(open_if_emitted(&asks, &[], JID, PAYLOAD)).unwrap();
    assert!(out.is_none());
    assert_eq!(asks.calls(), 0);
}

#[test]
fn at_fr_124_c_pack_list_ask_before_due_zero_writes() {
    let asks = FakeAsks::default();
    let emitted = [DocKind::Do, DocKind::AuthorityLetter];
    let out = block_on(open_if_emitted(&asks, &emitted, JID, PAYLOAD)).unwrap();
    assert!(out.is_none());
    assert_eq!(asks.calls(), 0);
    assert!(asks.opened.lock().unwrap().is_empty());
}

#[test]
fn due_opens_ask_once() {
    let asks = FakeAsks::default();
    let emitted = [DocKind::Do, DocKind::PackingList, DocKind::AuthorityLetter];
    let out = block_on(open_if_emitted(&asks, &emitted, JID, PAYLOAD)).unwrap();
    assert_eq!(out, Some(AskRef::new(AskId::new(7), "Q-007")));
    assert_eq!(asks.opens.load(Ordering::SeqCst), 1);
    assert_eq!(asks.answers.load(Ordering::SeqCst), 0);
    let opened = asks.opened.lock().unwrap();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].kind, AskKind::File);
    assert_eq!(opened[0].chat_jid, JID);
    assert_eq!(opened[0].payload, PAYLOAD);
}

#[test]
fn open_error_propagates() {
    let asks = FakeAsks {
        fail: Some(ErrorCode::Internal),
        ..FakeAsks::default()
    };
    let emitted = [DocKind::PackingList];
    let err = block_on(open_if_emitted(&asks, &emitted, JID, PAYLOAD)).unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Internal, "from port"));
    assert_eq!(asks.opens.load(Ordering::SeqCst), 1);
}
