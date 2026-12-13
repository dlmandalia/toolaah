//! In-memory `ReverseStore` that records every call, a stub `Tx`, a std-only
//! `block_on` and a stand-in hash for the reverse tests.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use toolaah_ledger::reverse::{EventRow, GENESIS_HASH, Hash32, Head, ReverseStore, StoredEvent};
use toolaah_ports::{Error, ErrorCode, NewEvent, Source, Tx, UtcTime};
use toolaah_types::{EventSeq, Version};

/// Drives a future to completion; the fake store never returns `Pending`.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Stand-in for `append`'s hash rule: sha256 over the previous hash and the
/// `Debug` form of the row, so every column (seq, reverses_seq, ...) counts.
pub fn test_hash(prev: &Hash32, row: &EventRow) -> Result<Hash32, Error> {
    let mut h = Sha256::new();
    h.update(prev);
    h.update(format!("{row:?}").as_bytes());
    Ok(h.finalize().into())
}

/// Error code of [`failing_hash`]; not one the fake store or `reverse` produce.
pub const HASH_FAILED: ErrorCode = ErrorCode::Validation;

/// A hash rule that always fails, as `event_hash_v1` does on an unknown enum variant.
pub fn failing_hash(_prev: &Hash32, _row: &EventRow) -> Result<Hash32, Error> {
    Err(Error::new(HASH_FAILED, "hash rule failed"))
}

/// `Tx` with nothing behind it.
pub struct StubTx;

#[async_trait]
impl Tx for StubTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }
}

pub fn stub_tx() -> Box<dyn Tx> {
    Box::new(StubTx)
}

pub fn new_event(n: i64) -> NewEvent {
    NewEvent::new(
        UtcTime::from_unix_micros(1_700_000_000_000_000 + n),
        "tester",
        Source::System,
        format!("action-{n}"),
        "trade",
        format!("T{n}"),
        Version::INITIAL,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Event { seq: i64 },
    Head { in_tx: bool },
    Insert { seq: i64 },
    UpdateHead { seq: i64 },
    EventsAfter { after: i64, limit: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Event,
    Head,
    Insert,
    UpdateHead,
    EventsAfter,
}

/// Error code the fake returns for an injected failure; not one `reverse`
/// or `verify_chain` produce themselves, so a test sees it was passed through.
pub const INJECTED: ErrorCode = ErrorCode::RetryExhausted;

#[derive(Default)]
struct State {
    events: BTreeMap<i64, StoredEvent>,
    head: Option<Head>,
    calls: Vec<Call>,
    fail: Option<Op>,
}

pub struct FakeStore {
    state: Mutex<State>,
}

impl FakeStore {
    pub fn empty() -> FakeStore {
        FakeStore {
            state: Mutex::new(State::default()),
        }
    }

    /// A valid chain of `n` events built with `test_hash`, head on the last.
    pub fn with_chain(n: i64) -> FakeStore {
        let store = FakeStore::empty();
        {
            let mut st = store.state.lock().unwrap();
            let mut prev = GENESIS_HASH;
            for seq in 1..=n {
                let row = EventRow {
                    seq: EventSeq::new(seq),
                    prev_hash: prev,
                    event: new_event(seq),
                    reverses_seq: None,
                };
                let hash = test_hash(&prev, &row).unwrap();
                st.events.insert(seq, StoredEvent { row, hash });
                prev = hash;
            }
            st.head = Some(Head {
                seq: EventSeq::new(n),
                hash: prev,
            });
        }
        store
    }

    pub fn fail_on(&self, op: Op) {
        self.state.lock().unwrap().fail = Some(op);
    }

    pub fn head_now(&self) -> Head {
        self.state.lock().unwrap().head.unwrap_or(Head {
            seq: EventSeq::new(0),
            hash: GENESIS_HASH,
        })
    }

    pub fn set_head(&self, head: Head) {
        self.state.lock().unwrap().head = Some(head);
    }

    pub fn get(&self, seq: i64) -> Option<StoredEvent> {
        self.state.lock().unwrap().events.get(&seq).cloned()
    }

    pub fn put(&self, ev: StoredEvent) {
        let mut st = self.state.lock().unwrap();
        st.events.insert(ev.row.seq.get(), ev);
    }

    pub fn remove(&self, seq: i64) {
        self.state.lock().unwrap().events.remove(&seq);
    }

    pub fn len(&self) -> usize {
        self.state.lock().unwrap().events.len()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn inserts(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::Insert { .. }))
            .count()
    }

    pub fn head_updates(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::UpdateHead { .. }))
            .count()
    }

    pub fn writes(&self) -> usize {
        self.inserts() + self.head_updates()
    }

    /// Records `call`; returns the injected error if `op` is set to fail.
    fn enter(&self, st: &mut State, call: Call, op: Op) -> Result<(), Error> {
        st.calls.push(call);
        if st.fail == Some(op) {
            return Err(Error::new(INJECTED, format!("injected {op:?} failure")));
        }
        Ok(())
    }
}

impl ReverseStore for FakeStore {
    async fn event_exists(&self, _tx: &mut Box<dyn Tx>, seq: EventSeq) -> Result<bool, Error> {
        let mut st = self.state.lock().unwrap();
        self.enter(&mut st, Call::Event { seq: seq.get() }, Op::Event)?;
        Ok(st.events.contains_key(&seq.get()))
    }

    async fn head(&self, tx: Option<&mut Box<dyn Tx>>) -> Result<Head, Error> {
        let mut st = self.state.lock().unwrap();
        let call = Call::Head {
            in_tx: tx.is_some(),
        };
        self.enter(&mut st, call, Op::Head)?;
        Ok(st.head.unwrap_or(Head {
            seq: EventSeq::new(0),
            hash: GENESIS_HASH,
        }))
    }

    async fn insert_event(&self, _tx: &mut Box<dyn Tx>, event: &StoredEvent) -> Result<(), Error> {
        let mut st = self.state.lock().unwrap();
        let call = Call::Insert {
            seq: event.row.seq.get(),
        };
        self.enter(&mut st, call, Op::Insert)?;
        st.events.insert(event.row.seq.get(), event.clone());
        Ok(())
    }

    async fn update_head(&self, _tx: &mut Box<dyn Tx>, head: Head) -> Result<(), Error> {
        let mut st = self.state.lock().unwrap();
        let call = Call::UpdateHead {
            seq: head.seq.get(),
        };
        self.enter(&mut st, call, Op::UpdateHead)?;
        st.head = Some(head);
        Ok(())
    }

    async fn events_after(&self, after: EventSeq, limit: usize) -> Result<Vec<StoredEvent>, Error> {
        let mut st = self.state.lock().unwrap();
        let call = Call::EventsAfter {
            after: after.get(),
            limit,
        };
        self.enter(&mut st, call, Op::EventsAfter)?;
        Ok(st
            .events
            .range(after.get() + 1..)
            .take(limit)
            .map(|(_, ev)| ev.clone())
            .collect())
    }
}
