//! Claim store seam: the claim row operations of 04-lld/00-claim-state §3 and an in-memory store.
//! [`MemStore`] keeps the `msg_claim` rules (sql/0011). Behind the `postgres` feature, the Postgres
//! store on `msg_claim` with the same rules is `super::PgMsgClaimStore` (CR-114), and the one on
//! `idempotency_key` (contracts/sql/0223; ADR-028) is `super::PgClaimStore`. The trait is async
//! because those stores run sqlx (CR-108).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every store method that can pass a store error through.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use arrayvec::ArrayString;
use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Mono, StoredResult, Tx};

use super::MAX_KEY_LEN;

/// A claim key, at most [`MAX_KEY_LEN`] bytes, held inline (04-lld/01-budgets-core M03).
pub type Key = ArrayString<MAX_KEY_LEN>;

/// `msg_claim.state` (sql/0011; 04-lld/00-claim-state §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimState {
    /// `IN_PROGRESS`: an attempt holds the lease (04-lld/00-claim-state §3).
    InProgress,
    /// `DONE`: finished, result stored (04-lld/00-claim-state §3).
    Done,
    /// `ASKED`: an ask was posted, result stored (04-lld/00-claim-state §3).
    Asked,
    /// `FAILED`: the sweeper gave up at [`super::MAX_ATTEMPTS`], failure note stored (04-lld/00-claim-state §3).
    Failed,
}

/// One `msg_claim` row (sql/0011; 04-lld/00-claim-state §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimRow {
    /// `key` (sql/0011).
    pub key: Key,
    /// `state` (sql/0011).
    pub state: ClaimState,
    /// `attempt_id`, the fence: 1 at claim, +1 per take-over (04-lld/00-claim-state §3).
    pub attempt_id: i32,
    /// `attempts`, counted by the claim and each sweeper take-over (04-lld/00-claim-state §3).
    pub attempts: i32,
    /// `lease_until` on the core monotonic clock (04-lld/00-claim-state §1).
    pub lease_until: Mono,
    /// SHA-256 of the request body stored at claim, or `None` (`idempotency_key.request_hash`, CR-108).
    pub request_hash: Option<[u8; 32]>,
    /// `http_status` and `result`, set by DONE, ASKED or FAILED (sql/0011).
    pub result: Option<StoredResult>,
}

/// Why a store operation did not run; it wrote nothing (04-lld/01-budgets-core M03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// No connection within [`super::CLAIM_ACQUIRE_TIMEOUT`]; the service returns `BUSY` (sql/0011).
    Busy,
    /// Any other store error, passed through unchanged (04-lld/00-error-codes §1).
    Other(Box<Error>),
}

impl From<StoreError> for Error {
    /// `Busy` becomes `BUSY`; `Other` is returned as is (04-lld/01-budgets-core M03).
    fn from(e: StoreError) -> Error {
        match e {
            StoreError::Busy => Error::new(
                ErrorCode::Busy,
                "claim store connection not acquired within 250 ms",
            ),
            StoreError::Other(e) => *e,
        }
    }
}

/// Atomic claim row operations (04-lld/00-claim-state §3). Each call is one statement: it
/// either applies in full or, on `Err`, writes nothing.
#[async_trait]
pub trait ClaimStore: Send + Sync {
    /// Inserts IN_PROGRESS with `attempt_id = 1`, `attempts = 1`, `lease_until` and
    /// `request_hash`, or reads the existing row unchanged (04-lld/00-claim-state §3 "new msg_id",
    /// "dup"; CR-108).
    async fn insert_or_read(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError>;
    /// `insert_or_read`, plus `true` only when this call inserted the row (CR-100 `claim_rest`).
    /// A store that cannot tell returns `INTERNAL` and writes nothing, so `claim_rest` on it never
    /// answers `Run` for a row it found.
    async fn insert_or_read_owned(
        &self,
        _key: &Key,
        _lease_until: Mono,
        _request_hash: Option<&[u8; 32]>,
    ) -> Result<(ClaimRow, bool), StoreError> {
        Err(StoreError::Other(Box::new(Error::new(
            ErrorCode::Internal,
            "claim store does not report who inserted the row",
        ))))
    }
    /// Take-over CAS: only where state is IN_PROGRESS and `lease_until < now`, adds 1 to
    /// `attempt_id` (and to `attempts` when `count_attempt`), sets `lease_until`, and returns the new
    /// `attempt_id`; `None` when no row matched (04-lld/00-claim-state §3 take-over SQL).
    async fn take_over(
        &self,
        key: &Key,
        now: Mono,
        lease_until: Mono,
        count_attempt: bool,
    ) -> Result<Option<i32>, StoreError>;
    /// Fenced finish: only where state is IN_PROGRESS and `attempt_id` matches, sets DONE and the
    /// result; `false` when no row matched (04-lld/00-claim-state §3 "write txn"). A store that
    /// writes SQL does it through the caller's `tx` and never commits it (ADR-028).
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &Key,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError>;
    /// IN_PROGRESS rows with `lease_until < now`, the sweeper's partial index scan (04-lld/00-claim-state §3).
    async fn expired(&self, now: Mono) -> Result<Vec<ClaimRow>, StoreError>;
    /// Only where state is IN_PROGRESS and `lease_until < now`, sets FAILED and the failure note;
    /// `false` when no row matched (04-lld/00-claim-state §3 "task deadline").
    async fn fail(&self, key: &Key, now: Mono, note: StoredResult) -> Result<bool, StoreError>;
    /// Shutdown release, the whole batch in one call: for each (key, attempt_id) pair, only where
    /// state is IN_PROGRESS and `attempt_id` matches, sets `lease_until = now`; no other field
    /// changes. Returns the rows updated (04-lld/02-w2-core-bin §1 A27). The `msg_claim` binding is
    /// `UPDATE msg_claim m SET lease_until=now() FROM unnest($keys,$ids) t(k,a) WHERE m.key=t.k AND
    /// m.attempt_id=t.a AND m.state='IN_PROGRESS'` in its own txn with `lock_timeout 1 s`; rows
    /// locked by a detached COMMIT are skipped and keep their lease.
    async fn release_own(&self, pairs: &[(Key, i32)], now: Mono) -> Result<u64, StoreError>;
}

#[derive(Default)]
struct MemState {
    rows: BTreeMap<Key, ClaimRow>,
    busy: bool,
    fail_next: Option<Error>,
}

impl MemState {
    /// The fault a test injected, checked before any write.
    fn check(&mut self) -> Result<(), StoreError> {
        if self.busy {
            return Err(StoreError::Busy);
        }
        match self.fail_next.take() {
            Some(e) => Err(StoreError::Other(Box::new(e))),
            None => Ok(()),
        }
    }

    /// The row if it is IN_PROGRESS with an expired lease (`lease_until < now`).
    fn expired_row(&mut self, key: &Key, now: Mono) -> Option<&mut ClaimRow> {
        self.rows
            .get_mut(key)
            .filter(|r| r.state == ClaimState::InProgress && r.lease_until < now)
    }
}

/// In-memory [`ClaimStore`]: every operation runs under one lock, so each is atomic like its LLD
/// statement (04-lld/00-claim-state §3). Faults can be injected for tests.
#[derive(Default)]
pub struct MemStore {
    state: Mutex<MemState>,
}

impl MemStore {
    fn lock(&self) -> MutexGuard<'_, MemState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every row, ordered by key (04-lld/00-claim-state §3).
    pub fn snapshot(&self) -> Vec<ClaimRow> {
        self.lock().rows.values().cloned().collect()
    }

    /// Inserts or replaces a row as is, to seed states such as ASKED (04-lld/00-claim-state §3).
    pub fn put(&self, row: ClaimRow) {
        self.lock().rows.insert(row.key, row);
    }

    /// While set, every operation fails with [`StoreError::Busy`] (sql/0011 acquire limit).
    pub fn set_busy(&self, busy: bool) {
        self.lock().busy = busy;
    }

    /// The next operation fails with [`StoreError::Other`] carrying `e` (04-lld/00-error-codes §1).
    pub fn fail_next(&self, e: Error) {
        self.lock().fail_next = Some(e);
    }
}

/// `tx` is ignored: the rows live in memory.
#[async_trait]
impl ClaimStore for MemStore {
    async fn insert_or_read(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError> {
        self.insert_or_read_owned(key, lease_until, request_hash)
            .await
            .map(|(row, _)| row)
    }

    async fn insert_or_read_owned(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<(ClaimRow, bool), StoreError> {
        let mut s = self.lock();
        s.check()?;
        let inserted = !s.rows.contains_key(key);
        let row = s.rows.entry(*key).or_insert_with(|| ClaimRow {
            key: *key,
            state: ClaimState::InProgress,
            attempt_id: 1,
            attempts: 1,
            lease_until,
            request_hash: request_hash.copied(),
            result: None,
        });
        Ok((row.clone(), inserted))
    }

    async fn take_over(
        &self,
        key: &Key,
        now: Mono,
        lease_until: Mono,
        count_attempt: bool,
    ) -> Result<Option<i32>, StoreError> {
        let mut s = self.lock();
        s.check()?;
        Ok(s.expired_row(key, now).map(|r| {
            r.attempt_id = r.attempt_id.saturating_add(1);
            r.attempts = r.attempts.saturating_add(i32::from(count_attempt));
            r.lease_until = lease_until;
            r.attempt_id
        }))
    }

    async fn finish(
        &self,
        _tx: &mut Box<dyn Tx>,
        key: &Key,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError> {
        let mut s = self.lock();
        s.check()?;
        let row = s
            .rows
            .get_mut(key)
            .filter(|r| r.state == ClaimState::InProgress && r.attempt_id == attempt_id);
        Ok(row
            .map(|r| {
                r.state = ClaimState::Done;
                r.result = Some(result);
            })
            .is_some())
    }

    async fn expired(&self, now: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        let mut s = self.lock();
        s.check()?;
        Ok(s.rows
            .values()
            .filter(|r| r.state == ClaimState::InProgress && r.lease_until < now)
            .cloned()
            .collect())
    }

    async fn fail(&self, key: &Key, now: Mono, note: StoredResult) -> Result<bool, StoreError> {
        let mut s = self.lock();
        s.check()?;
        Ok(s.expired_row(key, now)
            .map(|r| {
                r.state = ClaimState::Failed;
                r.result = Some(note);
            })
            .is_some())
    }

    async fn release_own(&self, pairs: &[(Key, i32)], now: Mono) -> Result<u64, StoreError> {
        let mut s = self.lock();
        s.check()?;
        // Each matching row counts once, as in the SQL join, even if a pair repeats.
        let mut count = 0u64;
        for r in s
            .rows
            .values_mut()
            .filter(|r| r.state == ClaimState::InProgress && pairs.contains(&(r.key, r.attempt_id)))
        {
            r.lease_until = now;
            count = count.saturating_add(1);
        }
        Ok(count)
    }
}
