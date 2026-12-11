#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M29 permits and attempt fence (U1.75). The chain calls `Permits::acquire`
//! once per provider step.
//!
//! - Permits: cloud pool of 2, local pool of 1 (Qwen runs serially).
//! - Fail fast: a step that cannot get a permit within `left - 1.0 s` gets
//!   `busy` at once (or at that deadline), and the chain moves on. `left <= 1.0 s`
//!   means one non-blocking try. The time waited is returned as `queue`, for
//!   the caller's `queue_ms`, whatever the outcome.
//! - Fence: the highest `attempt_id` per `claim_key` wins. A lower id gets
//!   `fenced` and takes no permit. An equal id is allowed (one attempt's steps
//!   share it). A higher id is stored at once and signals every live `Grant`
//!   and waiting call of a lower id: waiters end `fenced`, holders see
//!   `Grant::superseded` and the caller kills their providers.
//! - Fence entries untouched for 600 s are removed lazily during `acquire`
//!   (kept while a grant or waiter still watches them), so memory stays bounded.
//! - Time comes only from the injected `Clock`.
//!
//! Rules: `04-lld/00-contracts-api.md` §3 (Permits, Fence), ADR-015 (N1),
//! `04-lld/01-budgets-edge.md` row M29 (64 MB).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use toolaah_ports::{AttemptOutcome, Clock, Mono};

const CLOUD_PERMITS: usize = 2;
const LOCAL_PERMITS: usize = 1;
/// Margin kept back from `left` for the step itself (§3).
const STEP_MARGIN: Duration = Duration::from_secs(1);
/// Fence entries untouched this long are removed.
const FENCE_EXPIRY: Duration = Duration::from_secs(600);

/// Which permit pool a provider step draws from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PermitClass {
    /// Cloud providers, 2 at once.
    Cloud,
    /// The local model, 1 at once.
    Local,
}

struct FenceEntry {
    attempt_id: i32,
    touched: Mono,
    highest: watch::Sender<i32>,
}

/// Permit pools and the per-`claim_key` attempt fence. Share it in an `Arc`.
pub struct Permits {
    clock: Arc<dyn Clock>,
    cloud: Arc<Semaphore>,
    local: Arc<Semaphore>,
    fence: Mutex<HashMap<String, FenceEntry>>,
}

/// A held permit. Dropping it returns the permit to its pool.
#[derive(Debug)]
pub struct Grant {
    _permit: OwnedSemaphorePermit,
    queue: Duration,
    attempt_id: i32,
    highest: watch::Receiver<i32>,
}

/// Why `acquire` gave no permit: `Busy` or `Fenced`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    outcome: AttemptOutcome,
    queue: Duration,
}

impl Permits {
    /// Builds the pools (cloud 2, local 1) and an empty fence.
    pub fn new(clock: Arc<dyn Clock>) -> Permits {
        Permits {
            clock,
            cloud: Arc::new(Semaphore::new(CLOUD_PERMITS)),
            local: Arc::new(Semaphore::new(LOCAL_PERMITS)),
            fence: Mutex::new(HashMap::new()),
        }
    }

    /// Checks the fence, then takes a permit of `class` within `left - 1.0 s`.
    /// Cancel-safe: dropping the future while it waits takes no permit.
    pub async fn acquire(
        &self,
        class: PermitClass,
        claim_key: &str,
        attempt_id: i32,
        left: Duration,
    ) -> Result<Grant, Refusal> {
        let start = self.clock.monotonic();
        let Some(mut highest) = self.fence_check(claim_key, attempt_id, start) else {
            return Err(Refusal {
                outcome: AttemptOutcome::Fenced,
                queue: Duration::ZERO,
            });
        };
        let pool = Arc::clone(self.pool(class));
        let max_wait = left.saturating_sub(STEP_MARGIN);
        let permit = match Arc::clone(&pool).try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) if max_wait.is_zero() => {
                return Err(Refusal {
                    outcome: AttemptOutcome::Busy,
                    queue: Duration::ZERO,
                });
            }
            Err(_) => {
                let deadline = start
                    .checked_add(max_wait)
                    .unwrap_or(Mono::from_duration(Duration::MAX));
                let refused = |outcome| Refusal {
                    outcome,
                    queue: self.since(start),
                };
                tokio::select! {
                    biased;
                    () = wait_superseded(&mut highest, attempt_id) => {
                        return Err(refused(AttemptOutcome::Fenced));
                    }
                    got = pool.acquire_owned() => match got {
                        Ok(permit) => permit,
                        Err(_) => return Err(refused(AttemptOutcome::Busy)),
                    },
                    () = self.clock.sleep_until(deadline) => {
                        return Err(refused(AttemptOutcome::Busy));
                    }
                }
            }
        };
        Ok(Grant {
            _permit: permit,
            queue: self.since(start),
            attempt_id,
            highest,
        })
    }

    /// Free permits in the `class` pool.
    pub fn available(&self, class: PermitClass) -> usize {
        self.pool(class).available_permits()
    }

    /// Number of `claim_key` entries in the fence.
    pub fn fence_len(&self) -> usize {
        self.lock_fence().len()
    }

    fn pool(&self, class: PermitClass) -> &Arc<Semaphore> {
        match class {
            PermitClass::Cloud => &self.cloud,
            PermitClass::Local => &self.local,
        }
    }

    fn since(&self, start: Mono) -> Duration {
        self.clock
            .monotonic()
            .as_duration()
            .saturating_sub(start.as_duration())
    }

    fn lock_fence(&self) -> MutexGuard<'_, HashMap<String, FenceEntry>> {
        self.fence.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Applies the fence rules; `None` means `fenced`. Also drops expired entries.
    fn fence_check(
        &self,
        claim_key: &str,
        attempt_id: i32,
        now: Mono,
    ) -> Option<watch::Receiver<i32>> {
        let mut fence = self.lock_fence();
        fence.retain(|_, e| {
            now.as_duration().saturating_sub(e.touched.as_duration()) < FENCE_EXPIRY
                || e.highest.receiver_count() > 0
        });
        match fence.get_mut(claim_key) {
            Some(e) if e.attempt_id > attempt_id => None,
            Some(e) => {
                e.touched = now;
                if attempt_id > e.attempt_id {
                    e.attempt_id = attempt_id;
                    e.highest.send_replace(attempt_id);
                }
                Some(e.highest.subscribe())
            }
            None => {
                let (highest, rx) = watch::channel(attempt_id);
                fence.insert(
                    claim_key.to_owned(),
                    FenceEntry {
                        attempt_id,
                        touched: now,
                        highest,
                    },
                );
                Some(rx)
            }
        }
    }
}

impl Grant {
    /// Time from the `acquire` call to the grant.
    pub fn queue(&self) -> Duration {
        self.queue
    }

    /// Whether a higher `attempt_id` has arrived for this `claim_key`.
    pub fn is_superseded(&self) -> bool {
        *self.highest.borrow() > self.attempt_id
    }

    /// Resolves when a higher `attempt_id` arrives for this `claim_key`.
    pub async fn superseded(&self) {
        let mut highest = self.highest.clone();
        wait_superseded(&mut highest, self.attempt_id).await;
    }
}

impl Refusal {
    /// `Busy` or `Fenced`.
    pub fn outcome(&self) -> AttemptOutcome {
        self.outcome
    }

    /// Time waited before the refusal.
    pub fn queue(&self) -> Duration {
        self.queue
    }
}

/// Pends until the stored id passes `attempt_id`; never resolves if the fence entry is gone.
async fn wait_superseded(highest: &mut watch::Receiver<i32>, attempt_id: i32) {
    if highest.wait_for(|id| *id > attempt_id).await.is_err() {
        std::future::pending::<()>().await;
    }
}
