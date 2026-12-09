//! CR-106 (ADR-031 §4): a capped snapshot logs one hit through `CapLog` before the solve, and an
//! infeasible capped solve is the "narrow by lot" error.

use std::sync::{Arc, Mutex};

use toolaah_alloc::bar_cap::{CapHit, CapLog};
use toolaah_alloc::commit::RunSnapshot;
use toolaah_ports::{Error, ErrorCode, Plan, SolveErr};

use crate::support::{FakeDb, ctx, first_field, lock, run, silver_plan, silver_snapshot};

/// `CapLog` that records every hit.
#[derive(Clone, Default)]
pub struct RecordingCapLog(Arc<Mutex<Vec<CapHit>>>);

impl RecordingCapLog {
    pub fn hits(&self) -> Vec<CapHit> {
        lock(&self.0).clone()
    }
}

impl CapLog for RecordingCapLog {
    fn cap_hit(&self, hit: CapHit) {
        lock(&self.0).push(hit);
    }
}

/// Commits the silver run over `bar_cap` with the solver returning `result`.
async fn commit(
    bar_cap: Option<CapHit>,
    result: Result<Plan, SolveErr>,
) -> (Result<Plan, Error>, Vec<CapHit>) {
    let snap = RunSnapshot {
        bar_cap,
        ..silver_snapshot()
    };
    let db = FakeDb::new(&snap);
    let log = RecordingCapLog::default();
    let got = db
        .conn(snap)
        .committer(result)
        .with_cap_log(Arc::new(log.clone()))
        .commit(&ctx(), run(2))
        .await;
    (got, log.hits())
}

#[tokio::test]
async fn commit_bar_cap_none_with_plan_logs_nothing() {
    let (got, hits) = commit(None, Ok(silver_plan())).await;
    assert_eq!(got, Ok(silver_plan()));
    assert_eq!(hits, Vec::new());
}

#[tokio::test]
async fn commit_bar_cap_hit_infeasible_is_narrow_by_lot() {
    let hit = CapHit { free_bars: 129 };
    let (got, hits) = commit(Some(hit), Err(SolveErr::Infeasible)).await;
    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, "more than 128 free bars, narrow by lot");
    assert_ne!(e.detail, "no plan fills the run");
    assert_eq!(first_field(&e), Some("peti"));
    assert_eq!(
        e.fields.first().map(|f| f.rule.as_ref()),
        Some("infeasible")
    );
    assert_eq!(hits, vec![hit]);
}

#[tokio::test]
async fn commit_bar_cap_hit_with_plan_logs_once() {
    let hit = CapHit { free_bars: 300 };
    let (got, hits) = commit(Some(hit), Ok(silver_plan())).await;
    assert_eq!(got, Ok(silver_plan()));
    assert_eq!(hits, vec![hit]);
}

#[tokio::test]
async fn commit_bar_cap_none_infeasible_keeps_no_plan_text() {
    let (got, hits) = commit(None, Err(SolveErr::Infeasible)).await;
    let e = got.unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.detail, "no plan fills the run");
    assert_eq!(hits, Vec::new());
}

#[tokio::test]
async fn commit_bar_cap_hit_too_many_keeps_its_text() {
    let hit = CapHit { free_bars: 10 };
    let (got, hits) = commit(Some(hit), Err(SolveErr::TooMany(129))).await;
    let e = got.unwrap_err();
    assert_eq!(e.detail, "more bars than the solver takes");
    assert_eq!(hits, vec![hit]);
}
