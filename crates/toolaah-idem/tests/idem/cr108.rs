//! CR-108: `IdemService::claim_request` (request hash stored and compared) and `finish` passing the
//! caller's `Tx` to the store, against the in-memory store and a recording store double (ADR-028).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the `returning` closure and the store double.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_idem::idem::{ClaimRow, ClaimState, ClaimStore, IdemService, Key, StoreError};
use toolaah_ports::{Claim, Clock, ErrorCode, Idem, MockTx, Mono, StoredResult, Tx};

use crate::support::{Fixture, StepClock, fixture, stored};

const HASH_A: [u8; 32] = [0xa1; 32];
const HASH_B: [u8; 32] = [0xb2; 32];

/// The statement the recording store runs on the `Tx` it is given.
const MARK: &str = "SELECT 'recorded'";

fn row(f: &Fixture, key: &str) -> ClaimRow {
    f.store
        .snapshot()
        .into_iter()
        .find(|r| r.key.as_str() == key)
        .unwrap()
}

fn tx() -> Box<dyn Tx> {
    // No expectations: a `commit` or `execute` call would fail the test.
    Box::new(MockTx::new())
}

#[tokio::test]
async fn claim_request_stores_the_hash() {
    let f = fixture();
    let claim = f.svc.claim_request("k", &HASH_A, f.clock_now()).await;
    assert!(matches!(
        claim.unwrap(),
        Claim::InProgress { attempt_id: 1, .. }
    ));
    let r = row(&f, "k");
    assert_eq!(r.state, ClaimState::InProgress);
    assert_eq!(r.request_hash, Some(HASH_A));
}

#[tokio::test]
async fn claim_request_same_hash_in_progress_then_replays_done() {
    let f = fixture();
    let first = f
        .svc
        .claim_request("k", &HASH_A, f.clock_now())
        .await
        .unwrap();
    let before = f.store.snapshot();
    assert_eq!(
        f.svc
            .claim_request("k", &HASH_A, f.clock_now())
            .await
            .unwrap(),
        first
    );
    assert_eq!(f.store.snapshot(), before);
    let body = stored(201, r#"{"id":7}"#);
    f.svc
        .finish(&mut tx(), "k", 1, body.clone())
        .await
        .unwrap();
    assert_eq!(
        f.svc
            .claim_request("k", &HASH_A, f.clock_now())
            .await
            .unwrap(),
        Claim::Done(body)
    );
}

#[tokio::test]
async fn claim_request_other_hash_is_validation_row_unchanged() {
    let f = fixture();
    f.svc
        .claim_request("open", &HASH_A, f.clock_now())
        .await
        .unwrap();
    f.svc
        .claim_request("done", &HASH_A, f.clock_now())
        .await
        .unwrap();
    f.svc
        .finish(&mut tx(), "done", 1, stored(200, "{}"))
        .await
        .unwrap();
    // A row claimed through the port's `claim` holds no hash: any given hash differs.
    f.svc.claim("bare", f.clock_now()).await.unwrap();
    let before = f.store.snapshot();
    for key in ["open", "done", "bare"] {
        let err = f
            .svc
            .claim_request(key, &HASH_B, f.clock_now())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{key}");
    }
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn port_claim_skips_the_hash_check() {
    let f = fixture();
    let first = f
        .svc
        .claim_request("k", &HASH_A, f.clock_now())
        .await
        .unwrap();
    let before = f.store.snapshot();
    assert_eq!(f.svc.claim("k", f.clock_now()).await.unwrap(), first);
    assert_eq!(f.store.snapshot(), before);
    assert_eq!(row(&f, "k").request_hash, Some(HASH_A));
}

/// A store whose `finish` runs [`MARK`] on the `Tx` it is given and reports DONE; every other
/// operation is unused here.
struct RecordingStore;

#[async_trait]
impl ClaimStore for RecordingStore {
    async fn insert_or_read(
        &self,
        _key: &Key,
        _lease_until: Mono,
        _request_hash: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError> {
        unreachable!("not used")
    }

    async fn take_over(
        &self,
        _key: &Key,
        _now: Mono,
        _lease_until: Mono,
        _count_attempt: bool,
    ) -> Result<Option<i32>, StoreError> {
        unreachable!("not used")
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        _key: &Key,
        _attempt_id: i32,
        _result: StoredResult,
    ) -> Result<bool, StoreError> {
        let rows = tx
            .execute(MARK, &[])
            .await
            .map_err(|e| StoreError::Other(Box::new(e)))?;
        Ok(rows == 1)
    }

    async fn expired(&self, _now: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        unreachable!("not used")
    }

    async fn fail(&self, _key: &Key, _now: Mono, _note: StoredResult) -> Result<bool, StoreError> {
        unreachable!("not used")
    }

    async fn release_own(&self, _pairs: &[(Key, i32)], _now: Mono) -> Result<u64, StoreError> {
        unreachable!("not used")
    }
}

#[tokio::test]
async fn finish_passes_the_callers_tx_to_the_store() {
    let svc = IdemService::new(
        Arc::new(StepClock::default()) as Arc<dyn Clock>,
        Arc::new(RecordingStore) as Arc<dyn ClaimStore>,
    );
    let mut mock = MockTx::new();
    mock.expect_execute()
        .withf(|sql, params| sql == MARK && params.is_empty())
        .times(1)
        .returning(|_, _| Ok(1));
    mock.expect_commit().never();
    let mut tx: Box<dyn Tx> = Box::new(mock);
    svc.finish(&mut tx, "k", 1, stored(200, "{}"))
        .await
        .unwrap();
    // `tx` is still the caller's: dropping it checks the mock saw exactly one `execute`.
    drop(tx);

    // The store reporting no row is `CLAIM_LEASE_LOST`.
    let mut mock = MockTx::new();
    mock.expect_execute().times(1).returning(|_, _| Ok(0));
    let mut tx: Box<dyn Tx> = Box::new(mock);
    let err = svc
        .finish(&mut tx, "k", 1, stored(200, "{}"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
}
