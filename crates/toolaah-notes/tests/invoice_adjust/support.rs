//! Test support: std-only `block_on`, a `StubTx` that records `commit` and does no IO, and a
//! recording in-memory `AdjustStore` with the DB rules the step relies on (`UNIQUE(old, new)` on
//! `invoice_adjust`, T5 set-once pointer). The fake logs each step as `(table, mode)`.

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_notes::invoice_adjust::{
    ADJUST_INSERT, ADJUST_READ, AdjustRequest, AdjustRow, AdjustStore, AdjustStoreError,
    NOTE_ADJUST, NOTE_LOCK_BY_REF,
};
use toolaah_ports::{Error, Tx};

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

/// Lock mode of one logged step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    ForUpdate,
    Insert,
    Update,
}

/// One fake `note` row; `invoice_ref` is the DN's stored invoice ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub kind: &'static str,
    pub status: &'static str,
    pub booking: i64,
    pub invoice_ref: Option<i64>,
    pub adjusted_in_invoice_id: Option<i64>,
    pub amount_rupee: i64,
    pub version: i32,
}

pub fn dn(id: i64, booking: i64, invoice_ref: i64) -> Note {
    Note {
        id,
        kind: "DN",
        status: "ISSUED",
        booking,
        invoice_ref: Some(invoice_ref),
        adjusted_in_invoice_id: None,
        amount_rupee: 1_000,
        version: 1,
    }
}

#[derive(Default)]
pub struct State {
    pub notes: Vec<Note>,
    /// `invoice_adjust` rows `(id, old, new, delta, actor)`.
    pub adjusts: Vec<(i64, i64, i64, i64, String)>,
    pub log: Vec<(&'static str, Mode)>,
}

#[derive(Default)]
pub struct FakeStore {
    pub state: Mutex<State>,
}

impl FakeStore {
    pub fn seeded(notes: Vec<Note>) -> FakeStore {
        let store = FakeStore::default();
        store.state().notes = notes;
        store
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn note(&self, id: i64) -> Note {
        self.state()
            .notes
            .iter()
            .find(|n| n.id == id)
            .cloned()
            .unwrap()
    }

    pub fn log(&self) -> Vec<(&'static str, Mode)> {
        self.state().log.clone()
    }

    pub fn writes(&self) -> usize {
        self.log()
            .iter()
            .filter(|(_, m)| matches!(m, Mode::Insert | Mode::Update))
            .count()
    }
}

impl AdjustStore for FakeStore {
    async fn read_adjust(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> Result<Option<AdjustRow>, AdjustStoreError> {
        assert!(ADJUST_READ.starts_with("SELECT") && !ADJUST_READ.contains("FOR "));
        Ok(self
            .state()
            .adjusts
            .iter()
            .find(|r| (r.1, r.2) == (old_invoice_id, new_invoice_id))
            .map(|r| AdjustRow {
                id: r.0,
                delta_paise: r.3,
            }))
    }

    async fn lock_issued_dns(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
    ) -> Result<Vec<i64>, AdjustStoreError> {
        assert!(NOTE_LOCK_BY_REF.ends_with("ORDER BY id FOR UPDATE"));
        let mut st = self.state();
        st.log.push(("note", Mode::ForUpdate));
        let mut ids: Vec<i64> = st
            .notes
            .iter()
            .filter(|n| {
                n.kind == "DN" && n.status == "ISSUED" && n.invoice_ref == Some(old_invoice_id)
            })
            .map(|n| n.id)
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    async fn mark_adjusted(
        &self,
        _tx: &mut Box<dyn Tx>,
        note_ids: &[i64],
        adjusted_in_invoice_id: i64,
    ) -> Result<u64, AdjustStoreError> {
        assert!(NOTE_ADJUST.starts_with("UPDATE note"));
        let mut st = self.state();
        st.log.push(("note", Mode::Update));
        let mut n = 0;
        for note in st.notes.iter_mut() {
            if note_ids.contains(&note.id)
                && note.status == "ISSUED"
                && note.adjusted_in_invoice_id.is_none()
            {
                note.status = "ADJUSTED";
                note.adjusted_in_invoice_id = Some(adjusted_in_invoice_id);
                note.version += 1;
                n += 1;
            }
        }
        Ok(n)
    }

    async fn insert_adjust(
        &self,
        _tx: &mut Box<dyn Tx>,
        req: &AdjustRequest,
        delta_paise: i64,
    ) -> Result<Option<i64>, AdjustStoreError> {
        assert!(ADJUST_INSERT.contains("ON CONFLICT (old_invoice_id, new_invoice_id) DO NOTHING"));
        let mut st = self.state();
        st.log.push(("invoice_adjust", Mode::Insert));
        if st
            .adjusts
            .iter()
            .any(|r| (r.1, r.2) == (req.old_invoice_id, req.new_invoice_id))
        {
            return Ok(None);
        }
        let id = 500 + i64::try_from(st.adjusts.len()).unwrap();
        st.adjusts.push((
            id,
            req.old_invoice_id,
            req.new_invoice_id,
            delta_paise,
            req.actor.clone(),
        ));
        Ok(Some(id))
    }
}
