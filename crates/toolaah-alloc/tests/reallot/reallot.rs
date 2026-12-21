//! Re-allot behaviour against the hand-written fakes in `fakes.rs`.
#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use toolaah_alloc::reallot::{ApplyOutcome, Reallot, RowRef};
use toolaah_ports::{
    AllocService, AllotRun, Error, ErrorCode, IstDate, Plan, ReallotState, SolveErr, Source,
    WriteCtx,
};
use toolaah_types::{BarId, TradeId, Version};

use crate::fakes::{FakeEngine, FakeStore, TestClock, line, plan, trade};

type Op = Reallot<FakeStore, FakeEngine, TestClock>;

const N: i32 = 4;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A pending trade at `version` holding `held` bars, a solver costing `cost` that returns `result`.
fn setup(
    version: i32,
    held: &[i64],
    cost: Duration,
    result: Result<Plan, SolveErr>,
) -> (Op, FakeStore, FakeEngine) {
    let clock = TestClock::default();
    let store = FakeStore::new(
        trade(),
        Version::new(version),
        held.iter().map(|b| line(*b)).collect(),
    );
    let engine = FakeEngine::new(clock.clone(), cost, result);
    let op = Reallot::new(store.clone(), engine.clone(), clock);
    (op, store, engine)
}

fn assert_unchanged(store: &FakeStore, version: i32, held: &[i64]) {
    let s = store.state();
    assert_eq!(s.applied, 0, "no Applied");
    assert_eq!(s.state, ReallotState::Pending, "state stays PENDING");
    assert_eq!(s.version, Version::new(version), "version unchanged");
    let bars: Vec<BarId> = s.lines.iter().map(|l| l.bar_id).collect();
    let want: Vec<BarId> = held.iter().map(|b| BarId::new(*b)).collect();
    assert_eq!(bars, want, "allocations unchanged");
}

fn assert_done(store: &FakeStore, version: i32, bars: &[i64]) {
    let s = store.state();
    assert_eq!(s.applied, 1);
    assert_eq!(s.state, ReallotState::Done);
    assert_eq!(s.version, Version::new(version));
    assert_eq!(s.lines, plan(bars).lines);
}

/// AT-FR-22-a: after a post-DO bar swap the trade re-allots in one `apply`.
#[tokio::test]
async fn at_fr_22_a_post_do_swap_reallots_in_one_txn() {
    // Version N+1 after the swap; the snapshot still holds swapped-out bar 11.
    let (op, store, engine) = setup(N + 1, &[11], ms(50), Ok(plan(&[21, 22])));

    let got = op.reallot(trade(), Version::new(N + 1)).await;

    assert_eq!(got, Ok(()));
    assert_eq!(engine.calls(), 1);
    assert_eq!(store.state().apply_calls, 1);
    assert_done(&store, N + 2, &[21, 22]);
    let read = store.state().last_read_set.clone().map(|r| r.rows);
    assert_eq!(
        read,
        Some(vec![
            (RowRef::Trade(trade()), Version::new(N + 1)),
            (RowRef::Bar(BarId::new(11)), Version::INITIAL),
        ]),
        "apply gets the snapshot's read set"
    );
}

/// AT-NFR-2-a (i): a 300 ms solve commits with one solve.
#[tokio::test]
async fn at_nfr_2_a_i_fast_solve_ok() {
    let (op, store, engine) = setup(N, &[1], ms(300), Ok(plan(&[2])));

    assert_eq!(op.reallot(trade(), Version::new(N)).await, Ok(()));
    assert_eq!(engine.calls(), 1);
    assert_eq!(store.state().apply_calls, 1);
    assert_done(&store, N + 1, &[2]);
}

/// AT-NFR-2-a (ii): `Stale` at 400 ms re-solves once, then commits.
#[tokio::test]
async fn at_nfr_2_a_ii_stale_early_resolves_once() {
    let (op, store, engine) = setup(N, &[1], ms(400), Ok(plan(&[3])));
    store
        .state()
        .apply_script
        .push_back(Ok(ApplyOutcome::Stale));

    assert_eq!(op.reallot(trade(), Version::new(N)).await, Ok(()));
    assert_eq!(engine.calls(), 2);
    assert_eq!(store.state().snapshot_calls, 2);
    assert_eq!(store.state().apply_calls, 2);
    assert_done(&store, N + 1, &[3]);
}

/// AT-NFR-2-a (iii): `Stale` at >= 1.5 s gives VERSION_STALE with no re-solve.
#[tokio::test]
async fn at_nfr_2_a_iii_stale_after_soft_cap_is_version_stale() {
    let (op, store, engine) = setup(N, &[1], ms(1500), Ok(plan(&[3])));
    store
        .state()
        .apply_script
        .push_back(Ok(ApplyOutcome::Stale));

    let err = op.reallot(trade(), Version::new(N)).await.err();

    assert_eq!(err.map(|e| e.code), Some(ErrorCode::VersionStale));
    assert_eq!(engine.calls(), 1);
    assert_eq!(store.state().apply_calls, 1);
    assert_unchanged(&store, N, &[1]);
}

/// AT-NFR-2-a (iv): two `Stale` applies give VERSION_STALE after exactly 2 solves.
#[tokio::test]
async fn at_nfr_2_a_iv_stale_twice_caps_at_two_solves() {
    let (op, store, engine) = setup(N, &[1], ms(300), Ok(plan(&[3])));
    store
        .state()
        .apply_script
        .push_back(Ok(ApplyOutcome::Stale));
    store
        .state()
        .apply_script
        .push_back(Ok(ApplyOutcome::Stale));

    let err = op.reallot(trade(), Version::new(N)).await.err();

    assert_eq!(err.map(|e| e.code), Some(ErrorCode::VersionStale));
    assert_eq!(engine.calls(), 2);
    assert_eq!(store.state().apply_calls, 2);
    assert_unchanged(&store, N, &[1]);
}

/// AT-NFR-2-a (v): a solve past 3 s gives DEADLINE and never calls `apply`.
#[tokio::test]
async fn at_nfr_2_a_v_hard_cap_is_deadline_before_apply() {
    let (op, store, engine) = setup(N, &[1], ms(3100), Ok(plan(&[3])));

    let err = op.reallot(trade(), Version::new(N)).await.err();

    assert_eq!(err.map(|e| e.code), Some(ErrorCode::Deadline));
    assert_eq!(engine.calls(), 1);
    assert_eq!(store.state().apply_calls, 0);
    assert_unchanged(&store, N, &[1]);
}

/// AT-NFR-2-a: a re-run whose fresh snapshot is newer is superseded, so `Ok` with one solve.
#[tokio::test]
async fn at_nfr_2_a_resolve_rechecks_version_gate() {
    let (op, store, engine) = setup(N, &[1], ms(100), Ok(plan(&[3])));
    {
        let mut s = store.state();
        s.apply_script.push_back(Ok(ApplyOutcome::Stale));
        s.bump_on_stale = true;
    }

    assert_eq!(op.reallot(trade(), Version::new(N)).await, Ok(()));
    assert_eq!(engine.calls(), 1);
    assert_eq!(store.state().snapshot_calls, 2);
    assert_eq!(store.state().apply_calls, 1);
    assert_unchanged(&store, N + 1, &[1]);
}

/// Test-only `AllocService` that delegates `reallot` to the M12 unit.
struct ReallotPort {
    op: Op,
}

#[async_trait]
impl AllocService for ReallotPort {
    async fn commit(&self, _ctx: &WriteCtx, _run: AllotRun) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "commit is U1.23"))
    }

    async fn reallot(&self, trade_id: TradeId, version: Version) -> Result<(), Error> {
        self.op.reallot(trade_id, version).await
    }

    async fn path_b(&self, _ctx: &WriteCtx, _xlsx: Vec<u8>) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "path_b is U1.25"))
    }
}

fn port(op: Op) -> Arc<dyn AllocService> {
    Arc::new(ReallotPort { op })
}

#[tokio::test]
async fn reallot_implements_port_against_mock() {
    // Happy path: trait object and direct call agree.
    let (direct, direct_store, _) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    let svc = port(op);
    let want = direct.reallot(trade(), Version::new(N)).await;
    assert_eq!(svc.reallot(trade(), Version::new(N)).await, want);
    assert_eq!(want, Ok(()));
    assert_eq!(engine.calls(), 1);
    assert_done(&store, N + 1, &[5]);
    assert_done(&direct_store, N + 1, &[5]);

    // Newer snapshot version: superseded no-op, zero solves and applies.
    let (direct, _, _) = setup(N + 2, &[1], ms(10), Ok(plan(&[5])));
    let (op, store, engine) = setup(N + 2, &[1], ms(10), Ok(plan(&[5])));
    let svc = port(op);
    let want = direct.reallot(trade(), Version::new(N + 1)).await;
    assert_eq!(svc.reallot(trade(), Version::new(N + 1)).await, want);
    assert_eq!(want, Ok(()));
    assert_eq!(engine.calls(), 0);
    assert_eq!(store.state().apply_calls, 0);
    assert_unchanged(&store, N + 2, &[1]);

    // Same version already DONE: outbox redelivery no-op, zero solves and applies.
    let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    store.state().state = ReallotState::Done;
    let svc = port(op);
    assert_eq!(svc.reallot(trade(), Version::new(N)).await, Ok(()));
    assert_eq!(engine.calls(), 0);
    assert_eq!(store.state().apply_calls, 0);
    assert_eq!(store.state().state, ReallotState::Done);

    // The stubbed methods stay out of this unit.
    let (op, _, _) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    let svc = port(op);
    let ctx = WriteCtx::new(Source::System, "test");
    let run = AllotRun::new(
        toolaah_ports::IstDate {
            year: 2026,
            month: 11,
            day: 28,
        },
        toolaah_types::PartyId::new(1),
        1,
    );
    assert_eq!(
        svc.commit(&ctx, run).await.err().map(|e| e.code),
        Some(ErrorCode::Internal)
    );
    assert_eq!(
        svc.path_b(&ctx, Vec::new()).await.err().map(|e| e.code),
        Some(ErrorCode::Internal)
    );
}

/// Runs one error case and checks the code and an untouched store.
async fn expect_err(op: Op, store: &FakeStore, call: i32, code: ErrorCode, version: i32) -> Error {
    let err = op.reallot(trade(), Version::new(call)).await.err();
    let Some(err) = err else {
        panic!("expected {code:?}, got Ok");
    };
    assert_eq!(err.code, code);
    assert_unchanged(store, version, &[1]);
    err
}

#[tokio::test]
async fn reallot_errors_typed_zero_writes() {
    // snapshot: unknown trade.
    let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    store.state().snapshot_err = Some(Error::new(ErrorCode::NotFound, "trade 7"));
    let err = expect_err(op, &store, N, ErrorCode::NotFound, N).await;
    assert_eq!(
        err.detail, "trade 7",
        "snapshot error passes through unchanged"
    );
    assert_eq!(engine.calls(), 0);

    // Snapshot older than the requested version.
    let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    expect_err(op, &store, N + 1, ErrorCode::VersionStale, N).await;
    assert_eq!(engine.calls(), 0);
    assert_eq!(store.state().apply_calls, 0);

    // Solver errors.
    let (op, store, _) = setup(N, &[1], ms(10), Err(SolveErr::Infeasible));
    let err = expect_err(op, &store, N, ErrorCode::Validation, N).await;
    assert!(err.detail.contains("infeasible"), "{}", err.detail);
    assert_eq!(store.state().apply_calls, 0);

    let (op, store, _) = setup(N, &[1], ms(10), Err(SolveErr::TooMany(101)));
    let err = expect_err(op, &store, N, ErrorCode::Validation, N).await;
    assert!(err.detail.contains("101"), "{}", err.detail);
    assert_eq!(store.state().apply_calls, 0);

    // apply write failures pass through unchanged.
    for code in [ErrorCode::BarAllocated, ErrorCode::ReleasedLocked] {
        let (op, store, _) = setup(N, &[1], ms(10), Ok(plan(&[5])));
        store
            .state()
            .apply_script
            .push_back(Err(Error::new(code, "bar 5")));
        let err = expect_err(op, &store, N, code, N).await;
        assert_eq!(err.detail, "bar 5");
        assert_eq!(store.state().apply_calls, 1);
    }

    // Final VERSION_STALE after the one re-solve.
    let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
    {
        let mut s = store.state();
        s.apply_script.push_back(Ok(ApplyOutcome::Stale));
        s.apply_script.push_back(Ok(ApplyOutcome::Stale));
    }
    expect_err(op, &store, N, ErrorCode::VersionStale, N).await;
    assert_eq!(engine.calls(), 2);
}

/// IST date `d` January 1970; the fake clock's `today_ist` is 1970-01-01 until it moves a day.
fn jan_1970(d: u8) -> IstDate {
    IstDate {
        year: 1970,
        month: 1,
        day: d,
    }
}

/// CR-189 (FR-124): a sale not due today (promised after today, or HOLD) re-allots to `Ok` with no
/// solve and no `apply`, and keeps its allocations.
#[tokio::test]
async fn cr189_not_due_sale_skips_solve_and_apply() {
    for promised in [Some(jan_1970(2)), None] {
        let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
        store.state().sale_promised_date = Some(promised);

        let got = op.reallot(trade(), Version::new(N)).await;

        assert_eq!(got, Ok(()), "promised {promised:?}");
        assert_eq!(engine.calls(), 0, "no solve for promised {promised:?}");
        assert_eq!(store.state().apply_calls, 0, "no apply");
        assert_unchanged(&store, N, &[1]);
    }
}

/// CR-189 (FR-124): a sale due today (or overdue) and a buy still solve and apply.
#[tokio::test]
async fn cr189_due_sale_and_buy_solve_and_apply() {
    for sale in [
        Some(Some(jan_1970(1))),
        Some(Some(IstDate {
            year: 1969,
            month: 12,
            day: 31,
        })),
        None,
    ] {
        let (op, store, engine) = setup(N, &[1], ms(10), Ok(plan(&[5])));
        store.state().sale_promised_date = sale;

        let got = op.reallot(trade(), Version::new(N)).await;

        assert_eq!(got, Ok(()), "sale {sale:?}");
        assert_eq!(engine.calls(), 1, "one solve for sale {sale:?}");
        assert_eq!(store.state().apply_calls, 1, "one apply");
        assert_done(&store, N + 1, &[5]);
    }
}
