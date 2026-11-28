//! In-memory fakes for the rollback seams (U1.70).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use toolaah_ports::WriteCtx;
use toolaah_sheet::rollback::{CoreEvents, RollbackEvent, SeamError, SheetMaster};

/// One seam call as received, with its `ctx`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    CoreEvents(WriteCtx),
    SheetSeqs(WriteCtx),
    /// The pushed `seq` values in the order received.
    Push(WriteCtx, Vec<i64>),
    HandOver(WriteCtx),
}

impl Call {
    pub fn ctx(&self) -> &WriteCtx {
        match self {
            Call::CoreEvents(c) | Call::SheetSeqs(c) | Call::Push(c, _) | Call::HandOver(c) => c,
        }
    }
}

/// Call log shared by both fakes, so the order across seams is visible. Clones share state.
#[derive(Clone, Default)]
pub struct Calls(Arc<Mutex<Vec<Call>>>);

impl Calls {
    fn add(&self, call: Call) {
        self.0.lock().unwrap().push(call);
    }

    pub fn all(&self) -> Vec<Call> {
        self.0.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// Sizes of each push call, in order.
    pub fn push_sizes(&self) -> Vec<usize> {
        self.pushes().iter().map(Vec::len).collect()
    }

    /// The `seq` values of each push call, in order.
    pub fn pushes(&self) -> Vec<Vec<i64>> {
        self.all()
            .into_iter()
            .filter_map(|c| match c {
                Call::Push(_, seqs) => Some(seqs),
                _ => None,
            })
            .collect()
    }

    /// Hand-over calls received, including failed ones.
    pub fn hand_over_calls(&self) -> usize {
        self.all()
            .iter()
            .filter(|c| matches!(c, Call::HandOver(_)))
            .count()
    }
}

/// Core fake: returns its events, or fails when told to.
#[derive(Clone)]
pub struct FakeCore {
    calls: Calls,
    events: Vec<RollbackEvent>,
    fail: bool,
}

impl FakeCore {
    pub fn new(calls: &Calls, events: Vec<RollbackEvent>) -> FakeCore {
        FakeCore {
            calls: calls.clone(),
            events,
            fail: false,
        }
    }

    pub fn failing(mut self) -> FakeCore {
        self.fail = true;
        self
    }
}

impl CoreEvents for FakeCore {
    async fn events(&self, ctx: &WriteCtx) -> Result<Vec<RollbackEvent>, SeamError> {
        self.calls.add(Call::CoreEvents(ctx.clone()));
        if self.fail {
            return Err(SeamError::new("core list failed"));
        }
        Ok(self.events.clone())
    }
}

#[derive(Default)]
struct SheetState {
    rows: BTreeMap<i64, Vec<String>>,
    writable: bool,
    handed_over: usize,
    seqs_calls: usize,
    push_calls: usize,
    fail_seqs: Option<usize>,
    fail_push: Option<usize>,
    fail_hand_over: bool,
    drop_seq: Option<i64>,
}

/// Sheet fake: applies upserts keyed by `seq` and starts read-only. Clones share state.
#[derive(Clone)]
pub struct FakeSheet {
    calls: Calls,
    state: Arc<Mutex<SheetState>>,
}

impl FakeSheet {
    pub fn new(calls: &Calls, rows: Vec<RollbackEvent>) -> FakeSheet {
        FakeSheet {
            calls: calls.clone(),
            state: Arc::new(Mutex::new(SheetState {
                rows: rows.into_iter().map(|e| (e.seq, e.cells)).collect(),
                ..SheetState::default()
            })),
        }
    }

    /// Fails the `n`th (0-based) `seqs` call.
    pub fn fail_seqs(self, n: usize) -> FakeSheet {
        self.state.lock().unwrap().fail_seqs = Some(n);
        self
    }

    /// Fails the `n`th (0-based) `push` call, applying nothing from it.
    pub fn fail_push(self, n: usize) -> FakeSheet {
        self.state.lock().unwrap().fail_push = Some(n);
        self
    }

    pub fn fail_hand_over(self) -> FakeSheet {
        self.state.lock().unwrap().fail_hand_over = true;
        self
    }

    /// Accepts a push of `seq` without storing it.
    pub fn drop_seq(self, seq: i64) -> FakeSheet {
        self.state.lock().unwrap().drop_seq = Some(seq);
        self
    }

    pub fn rows(&self) -> BTreeMap<i64, Vec<String>> {
        self.state.lock().unwrap().rows.clone()
    }

    /// Hand-overs that took effect.
    pub fn hand_overs(&self) -> usize {
        self.state.lock().unwrap().handed_over
    }

    pub fn writable(&self) -> bool {
        self.state.lock().unwrap().writable
    }

    /// Back to read-only, as before a new drill.
    pub fn set_read_only(&self) {
        self.state.lock().unwrap().writable = false;
    }
}

impl SheetMaster for FakeSheet {
    async fn seqs(&self, ctx: &WriteCtx) -> Result<Vec<i64>, SeamError> {
        self.calls.add(Call::SheetSeqs(ctx.clone()));
        let mut s = self.state.lock().unwrap();
        let n = s.seqs_calls;
        s.seqs_calls += 1;
        if s.fail_seqs == Some(n) {
            return Err(SeamError::new("sheet list failed"));
        }
        Ok(s.rows.keys().copied().collect())
    }

    async fn push(&self, ctx: &WriteCtx, batch: &[RollbackEvent]) -> Result<(), SeamError> {
        self.calls.add(Call::Push(
            ctx.clone(),
            batch.iter().map(|e| e.seq).collect(),
        ));
        let mut s = self.state.lock().unwrap();
        let n = s.push_calls;
        s.push_calls += 1;
        if s.fail_push == Some(n) {
            return Err(SeamError::new("sheet push failed"));
        }
        for e in batch {
            if s.drop_seq != Some(e.seq) {
                s.rows.insert(e.seq, e.cells.clone());
            }
        }
        Ok(())
    }

    async fn hand_over(&self, ctx: &WriteCtx) -> Result<(), SeamError> {
        self.calls.add(Call::HandOver(ctx.clone()));
        let mut s = self.state.lock().unwrap();
        if s.fail_hand_over {
            return Err(SeamError::new("hand-over failed"));
        }
        s.writable = true;
        s.handed_over += 1;
        Ok(())
    }
}
