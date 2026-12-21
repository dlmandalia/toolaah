//! Hand-written fakes for the U1.24 re-allot tests: store, solver and clock.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use toolaah_alloc::bar_cap::CapHit;
use toolaah_alloc::reallot::{ApplyOutcome, ReadSet, ReallotStore, RowRef, Snapshot};
use toolaah_ports::{
    AllocEngine, Clock, Error, IstDate, Mono, Plan, PlanLine, ReallotState, SolveErr, SolveInput,
    UtcTime,
};
use toolaah_types::{BarId, TradeId, Version};

/// Monotonic test clock moved only by `advance`; clones share state.
#[derive(Clone, Default)]
pub struct TestClock {
    mono: Arc<Mutex<Duration>>,
}

impl TestClock {
    pub fn advance(&self, d: Duration) {
        let mut mono = self.mono.lock().unwrap_or_else(PoisonError::into_inner);
        *mono += d;
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        let micros = i64::try_from(self.monotonic().as_duration().as_micros()).unwrap_or(i64::MAX);
        UtcTime::from_unix_micros(micros)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(*self.mono.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// Solver fake: counts calls, advances the clock by `cost` per solve and returns `result`.
/// Clones share the call count.
#[derive(Clone)]
pub struct FakeEngine {
    calls: Arc<AtomicUsize>,
    clock: TestClock,
    cost: Duration,
    result: Result<Plan, SolveErr>,
}

impl FakeEngine {
    pub fn new(clock: TestClock, cost: Duration, result: Result<Plan, SolveErr>) -> FakeEngine {
        FakeEngine {
            calls: Arc::new(AtomicUsize::new(0)),
            clock,
            cost,
            result,
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl AllocEngine for FakeEngine {
    fn solve(&self, _input: &SolveInput) -> Result<Plan, SolveErr> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.clock.advance(self.cost);
        self.result.clone()
    }
}

/// What the fake store holds: one trade, its live allocation lines and the call log.
pub struct StoreState {
    pub version: Version,
    pub state: ReallotState,
    pub lines: Vec<PlanLine>,
    pub input: SolveInput,
    /// What `snapshot` returns as `Snapshot::bar_cap`.
    pub bar_cap: Option<CapHit>,
    /// What `snapshot` returns as `Snapshot::sale_promised_date`; `None` (a buy) by default.
    pub sale_promised_date: Option<Option<IstDate>>,
    pub snapshot_err: Option<Error>,
    /// Scripted `apply` results, in call order; `Applied` once empty.
    pub apply_script: VecDeque<Result<ApplyOutcome, Error>>,
    /// Bump the trade version when `apply` returns `Stale` (a concurrent save won).
    pub bump_on_stale: bool,
    pub snapshot_calls: usize,
    pub apply_calls: usize,
    pub applied: usize,
    pub last_read_set: Option<ReadSet>,
}

/// `ReallotStore` fake. `Applied` writes the plan, `DONE` and a bumped version together.
/// Clones share state.
#[derive(Clone)]
pub struct FakeStore {
    trade_id: TradeId,
    state: Arc<Mutex<StoreState>>,
}

impl FakeStore {
    pub fn new(trade_id: TradeId, version: Version, lines: Vec<PlanLine>) -> FakeStore {
        FakeStore {
            trade_id,
            state: Arc::new(Mutex::new(StoreState {
                version,
                state: ReallotState::Pending,
                lines,
                input: SolveInput::default(),
                bar_cap: None,
                sale_promised_date: None,
                snapshot_err: None,
                apply_script: VecDeque::new(),
                bump_on_stale: false,
                snapshot_calls: 0,
                apply_calls: 0,
                applied: 0,
                last_read_set: None,
            })),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read_set(&self, s: &StoreState) -> ReadSet {
        let mut rows = vec![(RowRef::Trade(self.trade_id), s.version)];
        rows.extend(
            s.lines
                .iter()
                .map(|l| (RowRef::Bar(l.bar_id), Version::INITIAL)),
        );
        ReadSet { rows }
    }
}

impl ReallotStore for FakeStore {
    async fn snapshot(&self, trade_id: TradeId) -> Result<Snapshot, Error> {
        let mut s = self.state();
        s.snapshot_calls += 1;
        if let Some(e) = s.snapshot_err.clone() {
            return Err(e);
        }
        assert_eq!(trade_id, self.trade_id);
        Ok(Snapshot {
            input: s.input.clone(),
            version: s.version,
            state: s.state,
            read_set: self.read_set(&s),
            bar_cap: s.bar_cap,
            sale_promised_date: s.sale_promised_date,
        })
    }

    async fn apply(
        &self,
        trade_id: TradeId,
        version: Version,
        read_set: &ReadSet,
        plan: &Plan,
    ) -> Result<ApplyOutcome, Error> {
        let mut s = self.state();
        s.apply_calls += 1;
        assert_eq!(trade_id, self.trade_id);
        let current = self.read_set(&s);
        s.last_read_set = Some(read_set.clone());
        let outcome = s
            .apply_script
            .pop_front()
            .unwrap_or(Ok(ApplyOutcome::Applied));
        match outcome {
            Ok(ApplyOutcome::Applied) => {
                assert_eq!(version, s.version, "apply re-checks the snapshot version");
                assert_eq!(read_set, &current, "apply re-checks the read set");
                s.lines = plan.lines.clone();
                s.state = ReallotState::Done;
                s.version = Version::new(s.version.get() + 1);
                s.applied += 1;
                Ok(ApplyOutcome::Applied)
            }
            Ok(ApplyOutcome::Stale) => {
                if s.bump_on_stale {
                    s.version = Version::new(s.version.get() + 1);
                }
                Ok(ApplyOutcome::Stale)
            }
            Err(e) => Err(e),
        }
    }
}

pub fn trade() -> TradeId {
    TradeId::new(7)
}

pub fn line(bar: i64) -> PlanLine {
    PlanLine::new(BarId::new(bar), trade(), false)
}

pub fn plan(bars: &[i64]) -> Plan {
    let mut p = Plan::default();
    p.lines = bars.iter().map(|b| line(*b)).collect();
    p
}
