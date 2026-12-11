//! Claim lease / attempt_id race (NFR-16) for one message key.
//!
//! Sources: 04-lld/02-w2-ops.md §4 (claim lease, CAS take-over + attempt_id fence,
//! sweeper every 10 s, panic, expiry), 04-lld/02-w2-core-bin.md A27
//! (`Idem::release_own`: `lease_until=now()` only where `attempt_id` matches and the
//! state is `IN_PROGRESS`; the old attempt cannot commit after a take-over).
//!
//! Time is discrete: one tick = `TICK_MS`. The task deadline is rounded up and the
//! lease rounded down, so the model gives take-over its earliest legal moment.

use stateright::{Model, Property};

use crate::check::{Described, Expectations};

pub const TICK_MS: u32 = 5_000;
/// task_deadline = t0 + 57.85 s.
pub const TASK_DEADLINE_MS: u32 = 57_850;
/// lease_until = t0 + 62.85 s.
pub const LEASE_MS: u32 = 62_850;
/// Sweeper `interval(10 s)`.
pub const SWEEP_EVERY_MS: u32 = 10_000;
/// Sweeper writes a FAILED note once attempts reach this.
pub const MAX_ATTEMPTS: u8 = 3;

const fn ticks_up(ms: u32) -> u8 {
    ms.div_ceil(TICK_MS) as u8
}

const fn ticks_down(ms: u32) -> u8 {
    (ms / TICK_MS) as u8
}

pub const DEADLINE_TICKS: u8 = ticks_up(TASK_DEADLINE_MS);
pub const LEASE_TICKS: u8 = ticks_down(LEASE_MS);
pub const SWEEP_TICKS: u8 = ticks_down(SWEEP_EVERY_MS);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClaimState {
    InProgress,
    Done,
    Failed,
}

/// The `msg_claim` row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Claim {
    pub attempt_id: u8,
    pub lease_until: u8,
    pub state: ClaimState,
    /// The sweeper found the lease expired and re-queued the key.
    pub requeued: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Worker {
    Idle,
    /// Running the task for `attempt_id` until `deadline`.
    Working {
        attempt_id: u8,
        deadline: u8,
    },
    /// Write txn started before the deadline; its COMMIT is detached and never
    /// cancelled (F3), so it may finish after the lease is gone.
    Committing {
        attempt_id: u8,
    },
    /// Panicked, released, rolled back or finished.
    Out,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    pub now: u8,
    pub claim: Option<Claim>,
    pub workers: Vec<Worker>,
    /// attempt_ids whose commit went through.
    pub committed: Vec<u8>,
    pub released: bool,
    pub panicked: bool,
    pub fenced_out: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// One tick passes; on every `SWEEP_TICKS` the sweeper runs.
    Tick,
    /// First claim: INSERT with attempt_id 1.
    Claim(u8),
    /// CAS take-over: `WHERE state='IN_PROGRESS' AND lease_until <= now()`.
    TakeOver(u8),
    /// The task starts its write txn (before its deadline).
    CommitStart(u8),
    /// Fenced `UPDATE ... SET state='DONE' WHERE attempt_id=$mine` + COMMIT.
    CommitEnd(u8),
    /// A27 `release_own` on task cancel / shutdown.
    Release(u8),
    Panic(u8),
    /// The worker picks up work again.
    Restart(u8),
}

/// The one broken variant: commit without the attempt_id fence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RaceBroken {
    NoAttemptFence,
}

#[derive(Clone, Debug)]
pub struct RaceModel {
    pub workers: u8,
    pub max_ticks: u8,
    pub broken: Option<RaceBroken>,
}

pub const SINGLE_WINNER: &str = "single_winner: at most one attempt commits per key";
pub const SUPERSEDED_NEVER_COMMITS: &str =
    "superseded_never_commits: only the current attempt_id ever commits";
pub const TAKEOVER_COMMITS: &str = "witness: a take-over attempt commits";
pub const RELEASE_THEN_TAKEOVER: &str = "witness: A27 release, then take-over commits";
pub const PANIC_THEN_TAKEOVER: &str = "witness: panic, lease expiry, take-over";
pub const FENCED_ROLLBACK: &str = "witness: superseded attempt is fenced and rolls back";
pub const SWEEPER_FAILED: &str = "witness: sweeper marks the key FAILED after max attempts";

impl RaceModel {
    pub fn new() -> Self {
        RaceModel {
            workers: 2,
            max_ticks: 2 * LEASE_TICKS + 2 * SWEEP_TICKS,
            broken: None,
        }
    }

    pub fn broken(mut self) -> Self {
        self.broken = Some(RaceBroken::NoAttemptFence);
        self
    }
}

impl Default for RaceModel {
    fn default() -> Self {
        Self::new()
    }
}

impl Described for RaceModel {
    fn label(&self) -> String {
        let broken = match self.broken {
            Some(RaceBroken::NoAttemptFence) => " BROKEN(no-attempt-id-fence)",
            None => "",
        };
        format!(
            "race workers={} ticks={} (tick={}ms deadline={} lease={} sweep={} max_attempts={}){broken}",
            self.workers,
            self.max_ticks,
            TICK_MS,
            DEADLINE_TICKS,
            LEASE_TICKS,
            SWEEP_TICKS,
            MAX_ATTEMPTS
        )
    }

    fn threads(&self) -> usize {
        1
    }
}

impl Expectations for RaceModel {
    fn expected_witnesses(&self) -> Vec<&'static str> {
        if self.broken.is_some() {
            return Vec::new();
        }
        vec![
            TAKEOVER_COMMITS,
            RELEASE_THEN_TAKEOVER,
            PANIC_THEN_TAKEOVER,
            FENCED_ROLLBACK,
            SWEEPER_FAILED,
        ]
    }

    fn stop_on(&self) -> Vec<&'static str> {
        match self.broken {
            Some(_) => vec![SINGLE_WINNER],
            None => Vec::new(),
        }
    }
}

impl Model for RaceModel {
    type State = State;
    type Action = Action;

    fn init_states(&self) -> Vec<State> {
        vec![State {
            now: 0,
            claim: None,
            workers: vec![Worker::Idle; usize::from(self.workers)],
            committed: Vec::new(),
            released: false,
            panicked: false,
            fenced_out: false,
        }]
    }

    fn actions(&self, s: &State, actions: &mut Vec<Action>) {
        if s.now < self.max_ticks {
            actions.push(Action::Tick);
        }
        for (w, worker) in s.workers.iter().enumerate() {
            let w = w as u8;
            match *worker {
                Worker::Idle => match &s.claim {
                    None => actions.push(Action::Claim(w)),
                    Some(c)
                        if c.state == ClaimState::InProgress
                            && c.requeued
                            && c.lease_until <= s.now
                            && c.attempt_id < MAX_ATTEMPTS =>
                    {
                        actions.push(Action::TakeOver(w))
                    }
                    _ => {}
                },
                Worker::Working { deadline, .. } => {
                    if s.now < deadline {
                        actions.push(Action::CommitStart(w));
                    }
                    actions.push(Action::Release(w));
                    actions.push(Action::Panic(w));
                }
                Worker::Committing { .. } => {
                    actions.push(Action::CommitEnd(w));
                    actions.push(Action::Panic(w));
                }
                Worker::Out => {
                    if s.claim
                        .as_ref()
                        .is_some_and(|c| c.state == ClaimState::InProgress)
                    {
                        actions.push(Action::Restart(w));
                    }
                }
            }
        }
    }

    fn next_state(&self, last: &State, action: Action) -> Option<State> {
        let mut s = last.clone();
        match action {
            Action::Tick => {
                s.now += 1;
                // Sweeper: re-queue an expired IN_PROGRESS claim, or FAIL it.
                if s.now.is_multiple_of(SWEEP_TICKS)
                    && let Some(c) = &mut s.claim
                    && c.state == ClaimState::InProgress
                    && c.lease_until <= s.now
                {
                    if c.attempt_id >= MAX_ATTEMPTS {
                        c.state = ClaimState::Failed;
                    } else {
                        c.requeued = true;
                    }
                }
            }
            Action::Claim(w) => {
                s.claim = Some(Claim {
                    attempt_id: 1,
                    lease_until: s.now + LEASE_TICKS,
                    state: ClaimState::InProgress,
                    requeued: false,
                });
                s.workers[usize::from(w)] = Worker::Working {
                    attempt_id: 1,
                    deadline: s.now + DEADLINE_TICKS,
                };
            }
            Action::TakeOver(w) => {
                let c = s.claim.as_mut()?;
                c.attempt_id += 1;
                c.lease_until = s.now + LEASE_TICKS;
                c.requeued = false;
                s.workers[usize::from(w)] = Worker::Working {
                    attempt_id: c.attempt_id,
                    deadline: s.now + DEADLINE_TICKS,
                };
            }
            Action::CommitStart(w) => {
                if let Worker::Working { attempt_id, .. } = s.workers[usize::from(w)] {
                    s.workers[usize::from(w)] = Worker::Committing { attempt_id };
                }
            }
            Action::CommitEnd(w) => {
                let Worker::Committing { attempt_id } = s.workers[usize::from(w)] else {
                    return None;
                };
                let c = s.claim.as_mut()?;
                let fence_ok = c.attempt_id == attempt_id && c.state == ClaimState::InProgress;
                if fence_ok || self.broken == Some(RaceBroken::NoAttemptFence) {
                    c.state = ClaimState::Done;
                    s.committed.push(attempt_id);
                } else {
                    // 0 rows updated: the txn rolls back, nothing is written.
                    s.fenced_out = true;
                }
                s.workers[usize::from(w)] = Worker::Out;
            }
            Action::Release(w) => {
                if let Worker::Working { attempt_id, .. } = s.workers[usize::from(w)] {
                    // A27: owner-checked, IN_PROGRESS only.
                    if let Some(c) = &mut s.claim
                        && c.attempt_id == attempt_id
                        && c.state == ClaimState::InProgress
                    {
                        c.lease_until = s.now;
                        s.released = true;
                    }
                }
                s.workers[usize::from(w)] = Worker::Out;
            }
            Action::Panic(w) => {
                s.workers[usize::from(w)] = Worker::Out;
                s.panicked = true;
            }
            Action::Restart(w) => s.workers[usize::from(w)] = Worker::Idle,
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(SINGLE_WINNER, |_, s: &State| s.committed.len() <= 1),
            Property::always(SUPERSEDED_NEVER_COMMITS, |_, s: &State| {
                s.claim
                    .as_ref()
                    .is_none_or(|c| s.committed.iter().all(|a| *a == c.attempt_id))
            }),
            Property::sometimes(TAKEOVER_COMMITS, |_, s: &State| {
                s.committed.iter().any(|a| *a > 1)
            }),
            Property::sometimes(RELEASE_THEN_TAKEOVER, |_, s: &State| {
                s.released && s.committed.iter().any(|a| *a > 1)
            }),
            Property::sometimes(PANIC_THEN_TAKEOVER, |_, s: &State| {
                s.panicked && !s.released && s.claim.as_ref().is_some_and(|c| c.attempt_id > 1)
            }),
            Property::sometimes(FENCED_ROLLBACK, |_, s: &State| s.fenced_out),
            Property::sometimes(SWEEPER_FAILED, |_, s: &State| {
                s.claim
                    .as_ref()
                    .is_some_and(|c| c.state == ClaimState::Failed)
            }),
        ]
    }
}
