//! In-memory fakes for the shadow diff seams (U1.69).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use toolaah_ports::{Clock, IstDate, Mono, UtcTime};
use toolaah_sheet::shadow_diff::{
    Explanation, SeamError, ShadowLog, ShadowRecord, ShadowRun, SheetReader, SheetRow, SystemReader,
};

/// Shared fake clock: `toolaah-clock` `FakeClock` is not re-exported by `toolaah-ports` and
/// `toolaah-sheet` has no `toolaah-clock` dependency, so the tests carry their own. Clones share state.
#[derive(Clone, Default)]
pub struct TestClock {
    mono: Arc<Mutex<Duration>>,
}

impl TestClock {
    pub fn advance(&self, d: Duration) {
        let mut m = self.mono.lock().unwrap();
        *m += d;
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        let micros = i64::try_from(self.mono.lock().unwrap().as_micros()).unwrap();
        UtcTime::from_unix_micros(micros)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(*self.mono.lock().unwrap())
    }

    fn sleep_until(&self, _deadline: Mono) -> toolaah_clock_sleep::Sleep {
        Box::pin(std::future::ready(()))
    }
}

/// `toolaah_clock::Sleep` spelled out, since the crate itself is not a dependency.
mod toolaah_clock_sleep {
    pub type Sleep = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>;
}

/// One scripted sheet read: how long it takes and whether it fails.
#[derive(Clone, Copy)]
pub struct Step {
    pub took: Duration,
    pub fail: bool,
}

#[derive(Default)]
struct SheetState {
    rows: Vec<SheetRow>,
    steps: Vec<Step>,
    run: usize,
}

/// Sheet fake: advances the clock inside `read_rows` and fails on chosen runs.
#[derive(Clone)]
pub struct FakeSheet {
    clock: TestClock,
    state: Arc<Mutex<SheetState>>,
}

impl FakeSheet {
    pub fn new(clock: TestClock, rows: Vec<SheetRow>) -> FakeSheet {
        FakeSheet {
            clock,
            state: Arc::new(Mutex::new(SheetState {
                rows,
                ..SheetState::default()
            })),
        }
    }

    /// Scripts the reads in run order; runs past the script take no time and succeed.
    pub fn with_steps(self, steps: Vec<Step>) -> FakeSheet {
        self.state.lock().unwrap().steps = steps;
        self
    }
}

impl SheetReader for FakeSheet {
    async fn read_rows(&self) -> Result<Vec<SheetRow>, SeamError> {
        let (step, rows) = {
            let mut s = self.state.lock().unwrap();
            let step = s.steps.get(s.run).copied().unwrap_or(Step {
                took: Duration::ZERO,
                fail: false,
            });
            s.run += 1;
            (step, s.rows.clone())
        };
        self.clock.advance(step.took);
        if step.fail {
            Err(SeamError::new("sheet api 503"))
        } else {
            Ok(rows)
        }
    }
}

/// System fake: records and explanations from in-memory tables.
#[derive(Clone, Default)]
pub struct FakeSystem {
    pub records: Vec<ShadowRecord>,
    pub explanations: HashMap<(String, String), Explanation>,
    pub fail_records: bool,
    pub fail_explanation: bool,
}

impl FakeSystem {
    pub fn new(records: Vec<ShadowRecord>) -> FakeSystem {
        FakeSystem {
            records,
            ..FakeSystem::default()
        }
    }

    pub fn explain(mut self, id: &str, field: &str, e: Explanation) -> FakeSystem {
        self.explanations
            .insert((id.to_string(), field.to_string()), e);
        self
    }
}

impl SystemReader for FakeSystem {
    async fn records(&self) -> Result<Vec<ShadowRecord>, SeamError> {
        if self.fail_records {
            return Err(SeamError::new("db down"));
        }
        Ok(self.records.clone())
    }

    async fn explanation(
        &self,
        record_id: &str,
        field: &str,
    ) -> Result<Option<Explanation>, SeamError> {
        if self.fail_explanation {
            return Err(SeamError::new("db down"));
        }
        Ok(self
            .explanations
            .get(&(record_id.to_string(), field.to_string()))
            .cloned())
    }
}

#[derive(Default)]
struct LogState {
    runs: Vec<ShadowRun>,
    calls: usize,
    fail: bool,
}

/// Log fake: stores each successful `record` call; a failed call stores nothing.
#[derive(Clone, Default)]
pub struct FakeLog {
    state: Arc<Mutex<LogState>>,
}

impl FakeLog {
    pub fn failing() -> FakeLog {
        let log = FakeLog::default();
        log.state.lock().unwrap().fail = true;
        log
    }

    pub fn runs(&self) -> Vec<ShadowRun> {
        self.state.lock().unwrap().runs.clone()
    }

    pub fn calls(&self) -> usize {
        self.state.lock().unwrap().calls
    }
}

impl ShadowLog for FakeLog {
    async fn record(&self, run: &ShadowRun) -> Result<(), SeamError> {
        let mut s = self.state.lock().unwrap();
        s.calls += 1;
        if s.fail {
            return Err(SeamError::new("log write failed"));
        }
        s.runs.push(run.clone());
        Ok(())
    }
}
