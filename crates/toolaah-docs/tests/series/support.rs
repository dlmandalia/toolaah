//! Test support: std-only `block_on`, a stub `Tx` and a recording in-memory `SeriesStore` fake.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_docs::series::SeriesStore;
use toolaah_ports::{DocKind, Error, Tx};
use toolaah_types::IssuerId;

/// Drives a future to completion on the current thread with a no-op waker.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// Stub `Tx` that records whether `commit` was called.
pub struct StubTx {
    pub committed: Arc<AtomicBool>,
}

#[async_trait]
impl Tx for StubTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.committed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// A boxed stub `Tx` plus its commit flag.
pub fn stub_tx() -> (Box<dyn Tx>, Arc<AtomicBool>) {
    let committed = Arc::new(AtomicBool::new(false));
    let tx: Box<dyn Tx> = Box::new(StubTx {
        committed: Arc::clone(&committed),
    });
    (tx, committed)
}

pub type Key = (IssuerId, DocKind, String);

pub fn key(issuer: i64, kind: DocKind, fy: &str) -> Key {
    (IssuerId::new(issuer), kind, fy.to_owned())
}

/// One store call, in the order the logic made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Lock(Key),
    Insert(Key, i32),
    Write(Key, i32),
}

/// In-memory `series` table: unique key on insert, a row lock held from
/// lock/read until that call's write or insert, and injectable failures.
#[derive(Default)]
pub struct FakeStore {
    rows: Mutex<HashMap<Key, i32>>,
    locked: Mutex<HashSet<Key>>,
    unlocked: Condvar,
    calls: Mutex<Vec<Call>>,
    pub fail_lock: Option<Error>,
    pub fail_insert: Option<Error>,
    pub fail_write: Option<Error>,
}

impl FakeStore {
    pub fn seeded(rows: &[(Key, i32)]) -> FakeStore {
        let store = FakeStore::default();
        store.rows.lock().unwrap().extend(rows.iter().cloned());
        store
    }

    pub fn row(&self, key: &Key) -> Option<i32> {
        self.rows.lock().unwrap().get(key).copied()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    pub fn inserts(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::Insert(..)))
            .count()
    }

    pub fn writes(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::Write(..)))
            .count()
    }

    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }

    fn unlock(&self, key: &Key) {
        self.locked.lock().unwrap().remove(key);
        self.unlocked.notify_all();
    }
}

impl SeriesStore for &FakeStore {
    async fn lock_next_no(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> Result<Option<i32>, Error> {
        let k: Key = (issuer_id, kind, fy.to_owned());
        self.record(Call::Lock(k.clone()));
        if let Some(e) = &self.fail_lock {
            return Err(e.clone());
        }
        let mut locked = self.locked.lock().unwrap();
        while locked.contains(&k) {
            locked = self.unlocked.wait(locked).unwrap();
        }
        locked.insert(k.clone());
        drop(locked);
        Ok(self.row(&k))
    }

    async fn insert_row(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> Result<(), Error> {
        let k: Key = (issuer_id, kind, fy.to_owned());
        self.record(Call::Insert(k.clone(), next_no));
        let out = match &self.fail_insert {
            Some(e) => Err(e.clone()),
            None => {
                let mut rows = self.rows.lock().unwrap();
                assert!(!rows.contains_key(&k), "unique key (issuer_id, kind, fy)");
                rows.insert(k.clone(), next_no);
                Ok(())
            }
        };
        self.unlock(&k);
        out
    }

    async fn write_next_no(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
        next_no: i32,
    ) -> Result<(), Error> {
        let k: Key = (issuer_id, kind, fy.to_owned());
        self.record(Call::Write(k.clone(), next_no));
        assert!(
            self.locked.lock().unwrap().contains(&k),
            "write without the row lock"
        );
        let out = match &self.fail_write {
            Some(e) => Err(e.clone()),
            None => {
                self.rows.lock().unwrap().insert(k.clone(), next_no);
                Ok(())
            }
        };
        self.unlock(&k);
        out
    }
}
