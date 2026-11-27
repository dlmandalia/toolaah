//! U1.44 M20 `open_answer` tests: `OpenAnswer` against a fake and a mocked `AskStore` (AT-FR-5-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the store signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_5;
mod errors;
mod port;

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_asks::open_answer::{AnswerOutcome, AskStore, NewAsk, OpenAnswer};
use toolaah_ports::{Error, ErrorCode, FieldErr};
use toolaah_types::AskId;

mock! {
    pub Store {}

    #[async_trait]
    impl AskStore for Store {
        async fn next_q_seq(&self) -> Result<u64, Error>;
        async fn insert_open(&self, ask: NewAsk) -> Result<AskId, Error>;
        async fn answer_open(
            &self,
            id: AskId,
            answer: &str,
            answered_by: &str,
        ) -> Result<AnswerOutcome, Error>;
    }
}

/// Runs a future that never waits; store futures here are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// One `ask` row as the fake holds it (contracts/sql/0005_ask.sql).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: AskId,
    pub ask: NewAsk,
    pub state: &'static str,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
}

/// Store method the fake can be told to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    NextQSeq,
    InsertOpen,
    AnswerOpen,
}

#[derive(Default)]
struct FakeState {
    rows: Vec<Row>,
    seq: u64,
    next_id: i64,
    writes: usize,
    fail: Option<(Method, Error)>,
}

/// In-memory `AskStore` that counts row writes and runs the conditional update for real. Clones
/// share one state, so a test keeps a handle while `OpenAnswer` owns another.
#[derive(Clone, Default)]
pub struct FakeStore {
    state: Arc<Mutex<FakeState>>,
}

impl FakeStore {
    pub fn new() -> FakeStore {
        FakeStore::default()
    }

    /// Makes every later call to `method` return `err`.
    pub fn fail(&self, method: Method, err: Error) {
        self.state.lock().unwrap().fail = Some((method, err));
    }

    /// Adds a row without counting it as a write (test setup).
    pub fn seed(&self, state: &'static str) -> AskId {
        let mut s = self.state.lock().unwrap();
        s.next_id += 1;
        let id = AskId::new(s.next_id);
        let row = Row {
            id,
            ask: new_ask("Q-900"),
            state,
            answer: None,
            answered_by: None,
        };
        s.rows.push(row);
        id
    }

    pub fn writes(&self) -> usize {
        self.state.lock().unwrap().writes
    }

    pub fn rows(&self) -> Vec<Row> {
        self.state.lock().unwrap().rows.clone()
    }

    pub fn row(&self, id: AskId) -> Row {
        self.rows().into_iter().find(|r| r.id == id).unwrap()
    }

    fn check(s: &FakeState, method: Method) -> Result<(), Error> {
        match &s.fail {
            Some((m, err)) if *m == method => Err(err.clone()),
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl AskStore for FakeStore {
    async fn next_q_seq(&self) -> Result<u64, Error> {
        let mut s = self.state.lock().unwrap();
        FakeStore::check(&s, Method::NextQSeq)?;
        s.seq += 1;
        Ok(s.seq)
    }

    async fn insert_open(&self, ask: NewAsk) -> Result<AskId, Error> {
        let mut s = self.state.lock().unwrap();
        FakeStore::check(&s, Method::InsertOpen)?;
        s.next_id += 1;
        let id = AskId::new(s.next_id);
        s.rows.push(Row {
            id,
            ask,
            state: "OPEN",
            answer: None,
            answered_by: None,
        });
        s.writes += 1;
        Ok(id)
    }

    async fn answer_open(
        &self,
        id: AskId,
        answer: &str,
        answered_by: &str,
    ) -> Result<AnswerOutcome, Error> {
        let mut s = self.state.lock().unwrap();
        FakeStore::check(&s, Method::AnswerOpen)?;
        let Some(row) = s.rows.iter_mut().find(|r| r.id == id) else {
            return Ok(AnswerOutcome::NotFound);
        };
        if row.state != "OPEN" {
            return Ok(AnswerOutcome::NotOpen);
        }
        row.state = "ANSWERED";
        row.answer = Some(answer.to_owned());
        row.answered_by = Some(answered_by.to_owned());
        s.writes += 1;
        Ok(AnswerOutcome::Answered)
    }
}

/// A `NewAsk` with fixed fields and the given `q_no`.
pub fn new_ask(q_no: &str) -> NewAsk {
    NewAsk {
        q_no: q_no.to_owned(),
        kind: toolaah_ports::AskKind::Do,
        chat_jid: "120363000000000001@g.us".to_owned(),
        payload: r#"{"q":"seed"}"#.to_owned(),
        claim_key: None,
    }
}

pub fn core<S: AskStore>(store: S) -> OpenAnswer<S> {
    OpenAnswer::new(store)
}

/// Asserts `err` is `code` with exactly `field` (or no fields when `None`).
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<(&str, &str)>) {
    assert_eq!(err.code, code, "{err:?}");
    match field {
        Some((path, rule)) => assert_eq!(
            err.fields.as_slice(),
            [FieldErr::new(path.to_owned(), rule.to_owned())]
        ),
        None => assert!(err.fields.is_empty(), "{err:?}"),
    }
}
