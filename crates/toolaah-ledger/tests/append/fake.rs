//! In-memory fake transaction for `AppendStore`: staged writes, commit/rollback, call log,
//! injected failures. Its futures are ready at once and run on a std-only `block_on`.

use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use toolaah_ledger::append::{AppendStore, EventRow, GENESIS_HASH, Head};
use toolaah_ports::{Error, ErrorCode, NewEvent, Source, UtcTime};
use toolaah_types::{EventSeq, Version};

/// Drives a future with no runtime; the fake's futures are ready at once.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut fut = std::pin::pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// One store call, in the order the fake saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    LockHead,
    InsertEvent,
    UpdateHead,
}

/// A stored `event` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    pub seq: EventSeq,
    pub prev_hash: [u8; 32],
    pub hash: [u8; 32],
    pub reverses_seq: Option<EventSeq>,
    pub event: NewEvent,
}

/// Committed tables: `event` (insert only) and `ledger_head`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    pub events: Vec<StoredEvent>,
    pub head: Head,
}

/// The shared "database" that transactions commit into.
#[derive(Clone)]
pub struct FakeDb {
    state: Arc<Mutex<Committed>>,
}

impl FakeDb {
    /// A ledger at genesis: no events, head `(0, GENESIS_HASH)`.
    pub fn genesis() -> FakeDb {
        FakeDb::with_head(Head {
            last_seq: EventSeq::new(0),
            last_hash: GENESIS_HASH,
        })
    }

    /// A ledger with no events and the given head.
    pub fn with_head(head: Head) -> FakeDb {
        FakeDb {
            state: Arc::new(Mutex::new(Committed {
                events: Vec::new(),
                head,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Committed> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy of the committed state.
    pub fn committed(&self) -> Committed {
        self.lock().clone()
    }

    /// Begins a transaction.
    pub fn begin(&self) -> FakeTx {
        FakeTx {
            db: self.clone(),
            events: Vec::new(),
            head: None,
            calls: Vec::new(),
            fail: None,
        }
    }
}

/// A transaction: writes are staged until `commit`; `rollback` or drop discards them.
pub struct FakeTx {
    db: FakeDb,
    events: Vec<StoredEvent>,
    head: Option<Head>,
    calls: Vec<Call>,
    fail: Option<(Call, ErrorCode)>,
}

impl FakeTx {
    /// Makes `call` return `Err(code)` instead of running.
    pub fn fail_at(mut self, call: Call, code: ErrorCode) -> FakeTx {
        self.fail = Some((call, code));
        self
    }

    /// Every store call so far, in order.
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// Applies the staged writes to the committed state.
    pub fn commit(self) {
        let mut state = self.db.lock();
        state.events.extend(self.events.iter().cloned());
        if let Some(head) = self.head {
            state.head = head;
        }
    }

    /// Discards the staged writes.
    pub fn rollback(self) {}

    fn enter(&mut self, call: Call) -> Result<(), Error> {
        self.calls.push(call);
        match self.fail {
            Some((at, code)) if at == call => Err(Error::new(code, "injected")),
            _ => Ok(()),
        }
    }
}

impl AppendStore for FakeTx {
    fn lock_head(&mut self) -> impl Future<Output = Result<Head, Error>> + Send {
        let out = self
            .enter(Call::LockHead)
            .map(|()| self.head.unwrap_or_else(|| self.db.lock().head));
        ready(out)
    }

    fn insert_event(
        &mut self,
        row: &EventRow<'_>,
    ) -> impl Future<Output = Result<(), Error>> + Send {
        let out = self.enter(Call::InsertEvent).map(|()| {
            self.events.push(StoredEvent {
                seq: row.seq,
                prev_hash: row.prev_hash,
                hash: row.hash,
                reverses_seq: row.reverses_seq,
                event: row.event.clone(),
            });
        });
        ready(out)
    }

    fn update_head(&mut self, head: &Head) -> impl Future<Output = Result<(), Error>> + Send {
        let out = self
            .enter(Call::UpdateHead)
            .map(|()| self.head = Some(*head));
        ready(out)
    }
}

/// An event with only the required fields set.
pub fn minimal_event() -> NewEvent {
    NewEvent::new(
        UtcTime::from_unix_micros(1_764_000_000_000_000),
        "op1",
        Source::Ui,
        "trade.create",
        "trade",
        "42",
        Version::INITIAL,
    )
}

/// An event with every optional field set.
pub fn full_event() -> NewEvent {
    let mut parse = toolaah_ports::ParseStamp::new(toolaah_ports::ParseMethod::Ai, 812);
    parse.provider = Some("prov".into());
    parse.model = Some("m1".into());
    parse.prompt_ver = Some("p3".into());
    parse.schema_ver = Some("s2".into());
    parse.rules_ver = Some("r1".into());
    let mut event = NewEvent::new(
        UtcTime::from_unix_micros(-5),
        "wa:9198",
        Source::Wa,
        "trade.patch",
        "trade",
        "7",
        Version::new(3),
    );
    event.before = Some(r#"{"qty":1}"#.into());
    event.after = Some(r#"{"qty":2}"#.into());
    event.msg_id = Some("wamid.1".into());
    event.parse = Some(parse);
    event.unit_snapshot = Some(r#"{"g":"10"}"#.into());
    event.asset_sha256 = Some([0xab; 32]);
    event
}
