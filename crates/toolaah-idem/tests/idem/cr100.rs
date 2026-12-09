//! CR-100: `IdemService::claim_rest` outcomes and `rest_request_hash` against the in-memory store
//! (ADR-028).

use std::time::Duration;

use toolaah_idem::idem::{ClaimRow, ClaimState, LEASE, RestClaim, rest_request_hash};
use toolaah_ports::{ErrorCode, Idem, MockTx, Tx};

use crate::support::{Fixture, counting_fixture, fixture, stored};

const HASH_A: [u8; 32] = [0xa1; 32];
const HASH_B: [u8; 32] = [0xb2; 32];

/// Just past the 62.85 s lease, so `lease_until < now` holds.
const PAST_LEASE: Duration = Duration::from_millis(62_851);

/// The module-doc golden vector.
const GOLDEN: &str = "9e5bbddbc12555f36107f5225f494ab811baccf97f42b9cd5b64ab8a3c83f58e";

fn tx() -> Box<dyn Tx> {
    // No expectations: a `commit` or `execute` call would fail the test.
    Box::new(MockTx::new())
}

fn row(f: &Fixture, key: &str) -> ClaimRow {
    f.store
        .snapshot()
        .into_iter()
        .find(|r| r.key.as_str() == key)
        .unwrap()
}

fn hex(h: [u8; 32]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn rest_request_hash_golden_vector() {
    assert_eq!(
        hex(rest_request_hash("POST", "/v1/dos", "ops", br#"{"qty":1}"#)),
        GOLDEN
    );
}

#[test]
fn rest_request_hash_changes_with_every_field() {
    let base = rest_request_hash("POST", "/v1/dos", "ops", br#"{"qty":1}"#);
    let changed = [
        rest_request_hash("PATCH", "/v1/dos", "ops", br#"{"qty":1}"#),
        rest_request_hash("POST", "/v1/trades", "ops", br#"{"qty":1}"#),
        rest_request_hash("POST", "/v1/dos", "desk", br#"{"qty":1}"#),
        rest_request_hash("POST", "/v1/dos", "ops", br#"{"qty":2}"#),
        // The same bytes split differently across fields: the length prefixes tell them apart.
        rest_request_hash("POST", "/v1/do", "sops", br#"{"qty":1}"#),
    ];
    for (i, h) in changed.iter().enumerate() {
        assert_ne!(*h, base, "case {i}");
    }
}

#[tokio::test]
async fn claim_rest_new_key_is_run() {
    let f = fixture();
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::Run { attempt_id: 1 }
    );
    let r = row(&f, "k");
    assert_eq!(r.state, ClaimState::InProgress);
    assert_eq!(r.request_hash, Some(HASH_A));
    assert_eq!(f.store.snapshot().len(), 1);
}

#[tokio::test]
async fn claim_rest_in_lease_is_in_progress_row_unchanged() {
    let f = fixture();
    f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap();
    let before = f.store.snapshot();
    // Same t0, so the lease the caller would get equals the stored one: still not `Run`.
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::InProgress
    );
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn claim_rest_fresh_claim_by_another_caller_is_never_run() {
    let f = fixture();
    // Claimed through `claim_request` with the same hash and the same t0.
    f.svc
        .claim_request("k", &HASH_A, f.clock_now())
        .await
        .unwrap();
    let before = f.store.snapshot();
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::InProgress
    );
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn claim_rest_done_same_hash_replays() {
    let f = fixture();
    f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap();
    let body = stored(201, r#"{"id":7}"#);
    f.svc.finish(&mut tx(), "k", 1, body.clone()).await.unwrap();
    let before = f.store.snapshot();
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::Replay(body)
    );
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn claim_rest_stale_claim_is_taken_over() {
    let f = fixture();
    f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap();
    f.clock.advance(PAST_LEASE);
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::Run { attempt_id: 2 }
    );
    let r = row(&f, "k");
    assert_eq!((r.attempt_id, r.attempts), (2, 1));
    assert_eq!(f.store.snapshot().len(), 1);
    // The new lease runs from the take-over: a second caller now waits.
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::InProgress
    );
}

#[tokio::test]
async fn claim_rest_take_over_matching_nothing_is_in_progress() {
    let f = fixture();
    f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap();
    // At exactly `lease_until` the read shows no lease left, but the take-over CAS needs
    // `lease_until < now` and matches nothing.
    f.clock.advance(LEASE);
    let before = f.store.snapshot();
    assert_eq!(
        f.svc.claim_rest("k", &HASH_A, f.clock_now()).await.unwrap(),
        RestClaim::InProgress
    );
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn claim_rest_other_hash_is_validation_no_write_no_take_over() {
    let f = fixture();
    f.svc
        .claim_rest("open", &HASH_A, f.clock_now())
        .await
        .unwrap();
    f.svc
        .claim_rest("done", &HASH_A, f.clock_now())
        .await
        .unwrap();
    f.svc
        .finish(&mut tx(), "done", 1, stored(200, "{}"))
        .await
        .unwrap();
    // The port's `claim` stores no hash: any given hash differs.
    f.svc.claim("bare", f.clock_now()).await.unwrap();
    // Stale, so a matching hash would take it over.
    f.clock.advance(PAST_LEASE);
    let before = f.store.snapshot();
    for key in ["open", "done", "bare"] {
        let err = f
            .svc
            .claim_rest(key, &HASH_B, f.clock_now())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{key}");
    }
    let err = f
        .svc
        .claim_rest("bare", &HASH_A, f.clock_now())
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation, "stored NULL");
    assert_eq!(f.store.snapshot(), before);
}

#[tokio::test]
async fn claim_rest_bad_key_is_validation() {
    let f = fixture();
    let long = "k".repeat(129);
    for key in ["", long.as_str()] {
        let err = f
            .svc
            .claim_rest(key, &HASH_A, f.clock_now())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "len {}", key.len());
    }
    assert!(f.store.snapshot().is_empty());
}

#[tokio::test]
async fn claim_rest_on_a_store_that_cannot_tell_is_internal() {
    // `CountingStore` does not implement `insert_or_read_owned`.
    let f = counting_fixture();
    let err = f
        .svc
        .claim_rest("k", &HASH_A, f.clock_now())
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(f.store.snapshot().is_empty());
}
