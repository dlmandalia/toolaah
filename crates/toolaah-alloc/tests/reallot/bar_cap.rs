//! CR-106 (ADR-031 §4): every capped snapshot that is solved logs one hit through `CapLog`, and an
//! infeasible capped solve is the "narrow by lot" error. Snapshots stopped by the version gate do
//! not log.
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use toolaah_alloc::bar_cap::{CapHit, CapLog};
use toolaah_alloc::reallot::{ApplyOutcome, Reallot};
use toolaah_ports::{Error, ErrorCode, Plan, SolveErr};
use toolaah_types::Version;

use crate::fakes::{FakeEngine, FakeStore, TestClock, plan, trade};

const N: i32 = 4;

/// `CapLog` that records every hit.
#[derive(Clone, Default)]
struct RecordingCapLog(Arc<Mutex<Vec<CapHit>>>);

impl RecordingCapLog {
    fn hits(&self) -> Vec<CapHit> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl CapLog for RecordingCapLog {
    fn cap_hit(&self, hit: CapHit) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(hit);
    }
}

/// A pending trade at version `N` whose snapshot carries `bar_cap`, and a recording log.
fn setup(
    bar_cap: Option<CapHit>,
    result: Result<Plan, SolveErr>,
) -> (
    Reallot<FakeStore, FakeEngine, TestClock>,
    FakeStore,
    FakeEngine,
    RecordingCapLog,
) {
    let clock = TestClock::default();
    let store = FakeStore::new(trade(), Version::new(N), Vec::new());
    store.state().bar_cap = bar_cap;
    let engine = FakeEngine::new(clock.clone(), Duration::from_millis(10), result);
    let log = RecordingCapLog::default();
    let op = Reallot::new(store.clone(), engine.clone(), clock).with_cap_log(Arc::new(log.clone()));
    (op, store, engine, log)
}

async fn reallot(op: &Reallot<FakeStore, FakeEngine, TestClock>) -> Result<(), Error> {
    op.reallot(trade(), Version::new(N)).await
}

#[tokio::test]
async fn reallot_bar_cap_none_with_plan_logs_nothing() {
    let (op, store, _, log) = setup(None, Ok(plan(&[2])));
    assert_eq!(reallot(&op).await, Ok(()));
    assert_eq!(store.state().applied, 1);
    assert_eq!(log.hits(), Vec::new());
}

#[tokio::test]
async fn reallot_bar_cap_hit_infeasible_is_narrow_by_lot() {
    let hit = CapHit { free_bars: 129 };
    let (op, store, _, log) = setup(Some(hit), Err(SolveErr::Infeasible));
    let e = reallot(&op).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, "more than 128 free bars, narrow by lot");
    assert_ne!(
        e.detail,
        "re-allot infeasible: no plan satisfies the pins and quantities"
    );
    assert_eq!(store.state().apply_calls, 0);
    assert_eq!(log.hits(), vec![hit]);
}

#[tokio::test]
async fn reallot_bar_cap_hit_with_plan_logs_once() {
    let hit = CapHit { free_bars: 300 };
    let (op, store, _, log) = setup(Some(hit), Ok(plan(&[2])));
    assert_eq!(reallot(&op).await, Ok(()));
    assert_eq!(store.state().applied, 1);
    assert_eq!(log.hits(), vec![hit]);
}

#[tokio::test]
async fn reallot_bar_cap_none_infeasible_keeps_no_plan_text() {
    let (op, _, _, log) = setup(None, Err(SolveErr::Infeasible));
    let e = reallot(&op).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(
        e.detail,
        "re-allot infeasible: no plan satisfies the pins and quantities"
    );
    assert_eq!(log.hits(), Vec::new());
}

#[tokio::test]
async fn reallot_bar_cap_hit_too_many_keeps_its_text() {
    let hit = CapHit { free_bars: 10 };
    let (op, _, _, log) = setup(Some(hit), Err(SolveErr::TooMany(129)));
    let e = reallot(&op).await.unwrap_err();
    assert_eq!(e.detail, "re-allot has too many bars for the solver: 129");
    assert_eq!(log.hits(), vec![hit]);
}

#[tokio::test]
async fn reallot_bar_cap_hit_at_version_gate_logs_nothing() {
    let (op, store, engine, log) = setup(Some(CapHit { free_bars: 129 }), Ok(plan(&[2])));
    // A later save superseded this re-allot: the snapshot is newer than the requested version.
    store.state().version = Version::new(N + 1);
    assert_eq!(reallot(&op).await, Ok(()));
    assert_eq!(engine.calls(), 0);
    assert_eq!(log.hits(), Vec::new());
}

#[tokio::test]
async fn reallot_bar_cap_hit_resolve_after_stale_logs_twice() {
    let hit = CapHit { free_bars: 129 };
    let (op, store, engine, log) = setup(Some(hit), Ok(plan(&[3])));
    store
        .state()
        .apply_script
        .push_back(Ok(ApplyOutcome::Stale));
    assert_eq!(reallot(&op).await, Ok(()));
    assert_eq!(engine.calls(), 2);
    assert_eq!(log.hits(), vec![hit, hit]);
}
