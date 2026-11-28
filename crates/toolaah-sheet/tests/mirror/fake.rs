//! In-memory fake `SheetApi`: tabs of rows, access per principal, call log, injected failures
//! and "attempt edit as X" checks. Its futures are ready at once and run on a std-only `block_on`.

use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use toolaah_sheet::mirror::{Access, Principal, Row, SheetApi, SheetError};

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

/// One seam call, in the order the fake saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// `write_rows(tab, rows)` with the row count of the batch.
    Write {
        tab: String,
        rows: usize,
    },
    ListAccess,
    SetAccess(Principal, Access),
}

/// Which call kind to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Write,
    ListAccess,
    SetAccess,
}

/// Refusal from `try_edit`: the principal lacks `Edit`.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused;

/// The fake's full state: access list and every tab with its rows.
pub type Snapshot = (Vec<(Principal, Access)>, Vec<(String, Vec<Row>)>);

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    access: Vec<(Principal, Access)>,
    tabs: Vec<(String, Vec<Row>)>,
    // Fail the `nth` (0-based) call of this kind.
    fail: Option<(Kind, usize)>,
}

/// Shared handle; clones see the same sheet.
#[derive(Clone, Default)]
pub struct FakeSheet(Arc<Mutex<State>>);

impl FakeSheet {
    /// A sheet whose access list starts as `access`.
    pub fn with_access(access: &[(Principal, Access)]) -> FakeSheet {
        let sheet = FakeSheet::default();
        sheet.lock().access = access.to_vec();
        sheet
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails the `nth` (0-based) call of `kind`.
    pub fn fail_on(&self, kind: Kind, nth: usize) {
        self.lock().fail = Some((kind, nth));
    }

    pub fn calls(&self) -> Vec<Call> {
        self.lock().calls.clone()
    }

    pub fn clear_calls(&self) {
        self.lock().calls.clear();
    }

    pub fn writes(&self) -> Vec<usize> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Write { rows, .. } => Some(rows),
                _ => None,
            })
            .collect()
    }

    pub fn access_changes(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::SetAccess(..)))
            .count()
    }

    pub fn access_of(&self, who: &Principal) -> Access {
        self.lock()
            .access
            .iter()
            .find(|(p, _)| p == who)
            .map_or(Access::None, |(_, a)| *a)
    }

    pub fn rows(&self, tab: &str) -> Vec<Row> {
        self.lock()
            .tabs
            .iter()
            .find(|(t, _)| t == tab)
            .map(|(_, rows)| rows.clone())
            .unwrap_or_default()
    }

    /// A full snapshot of the sheet: access list and every tab.
    pub fn snapshot(&self) -> Snapshot {
        let s = self.lock();
        (s.access.clone(), s.tabs.clone())
    }

    /// An edit attempted by `who` directly on the sheet (outside the seam); refused unless `Edit`.
    pub fn try_edit(&self, who: &Principal, tab: &str, row: Row) -> Result<(), Refused> {
        if self.access_of(who) != Access::Edit {
            return Err(Refused);
        }
        upsert(&mut self.lock(), tab, std::slice::from_ref(&row));
        Ok(())
    }

    // Logs the call; returns Err if it is the one chosen to fail.
    fn record(s: &mut State, call: Call, kind: Kind) -> Result<(), SheetError> {
        let seen = s.calls.iter().filter(|c| kind_of(c) == kind).count();
        s.calls.push(call);
        match s.fail {
            Some((k, nth)) if k == kind && nth == seen => Err(SheetError),
            _ => Ok(()),
        }
    }
}

fn kind_of(call: &Call) -> Kind {
    match call {
        Call::Write { .. } => Kind::Write,
        Call::ListAccess => Kind::ListAccess,
        Call::SetAccess(..) => Kind::SetAccess,
    }
}

fn upsert(s: &mut State, tab: &str, rows: &[Row]) {
    let idx = match s.tabs.iter().position(|(t, _)| t == tab) {
        Some(i) => i,
        None => {
            s.tabs.push((tab.to_owned(), Vec::new()));
            s.tabs.len() - 1
        }
    };
    let stored = &mut s.tabs[idx].1;
    for row in rows {
        match stored.iter_mut().find(|r| r.id == row.id) {
            Some(r) => *r = row.clone(),
            None => stored.push(row.clone()),
        }
    }
}

impl SheetApi for FakeSheet {
    fn write_rows(
        &self,
        tab: &str,
        rows: &[Row],
    ) -> impl Future<Output = Result<(), SheetError>> + Send {
        let mut s = self.lock();
        let call = Call::Write {
            tab: tab.to_owned(),
            rows: rows.len(),
        };
        let out = FakeSheet::record(&mut s, call, Kind::Write);
        if out.is_ok() {
            upsert(&mut s, tab, rows);
        }
        ready(out)
    }

    fn list_access(
        &self,
    ) -> impl Future<Output = Result<Vec<(Principal, Access)>, SheetError>> + Send {
        let mut s = self.lock();
        let out = FakeSheet::record(&mut s, Call::ListAccess, Kind::ListAccess)
            .map(|()| s.access.clone());
        ready(out)
    }

    fn set_access(
        &self,
        who: &Principal,
        access: Access,
    ) -> impl Future<Output = Result<(), SheetError>> + Send {
        let mut s = self.lock();
        let call = Call::SetAccess(who.clone(), access);
        let out = FakeSheet::record(&mut s, call, Kind::SetAccess);
        if out.is_ok() {
            match s.access.iter_mut().find(|(p, _)| p == who) {
                Some((_, a)) => *a = access,
                None => s.access.push((who.clone(), access)),
            }
        }
        ready(out)
    }
}

/// The core service identity used across the tests.
pub fn core() -> Principal {
    Principal::Core("core@toolaah".to_owned())
}

pub fn row(id: &str, cells: &[&str]) -> Row {
    Row {
        id: id.to_owned(),
        cells: cells.iter().map(|c| (*c).to_owned()).collect(),
    }
}
