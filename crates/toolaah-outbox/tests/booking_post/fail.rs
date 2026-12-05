//! `/fail` (txn §4; L5, L7; FR-144, FR-145): stale attempts are 2014 and presend misses 2018, both
//! with no writes; three presend fails back off 1 s then 2 s (+ jitter <= 250 ms) and then hold.

use std::time::Duration;

use toolaah_outbox::booking_post::txn::retry::{self, Fail, FailOutcome};
use toolaah_outbox::booking_post::{AlertKind, BpState, OutboxState};
use toolaah_types::OutboxId;

use super::{FixedJitter, Fx};

fn fail(row: OutboxId, attempt_no: u32) -> Fail {
    Fail {
        outbox_id: row,
        class: "local_log".to_owned(),
        definitive: true,
        attempt_no,
    }
}

async fn run(
    fx: &Fx,
    req: Fail,
    full: bool,
) -> Result<FailOutcome, toolaah_outbox::booking_post::BookingPostError> {
    let jitter = FixedJitter { full };
    in_tx!(fx.store, tx => retry::run(&fx.store, tx, &jitter, req))
}

#[tokio::test]
async fn stale_fail_with_old_attempt_is_2014_and_writes_nothing() {
    let fx = Fx::new();
    let (_, first) = fx.intent("k1").await;
    fx.hand(first);
    let FailOutcome::Retrying { next, .. } = run(&fx, fail(first, 1), false).await.unwrap() else {
        panic!("first fail should retry");
    };
    fx.hand(next);
    let before = fx.store.snapshot();

    let old_row = run(&fx, fail(first, 1), false).await.unwrap_err();
    assert_eq!(old_row.code_num(), 2014);
    let old_attempt = run(&fx, fail(next, 1), false).await.unwrap_err();
    assert_eq!(old_attempt.code_num(), 2014);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn fail_class_not_presend_or_not_definitive_is_2018_and_writes_nothing() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    fx.hand(row);
    let before = fx.store.snapshot();

    let mut other = fail(row, 1);
    other.class = "gowa_4xx".to_owned();
    assert_eq!(run(&fx, other, false).await.unwrap_err().code_num(), 2018);
    let mut maybe = fail(row, 1);
    maybe.definitive = false;
    assert_eq!(run(&fx, maybe, false).await.unwrap_err().code_num(), 2018);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn three_presend_fails_back_off_then_hold() {
    let fx = Fx::new();
    let (id, mut row) = fx.intent("k1").await;
    let mut seqs = vec![fx.bp(id).attempt_seq];
    for (n, (full, base)) in [(false, 1u64), (true, 2)].into_iter().enumerate() {
        fx.hand(row);
        let now = fx.now();
        let out = run(&fx, fail(row, fx.bp(id).attempt_seq), full)
            .await
            .unwrap();
        let FailOutcome::Retrying {
            next, not_before, ..
        } = out
        else {
            panic!("fail {} should retry: {out:?}", n + 1);
        };
        let jitter = if full { 250 } else { 0 };
        let want = now
            .checked_add(Duration::from_millis(base * 1000 + jitter))
            .unwrap();
        assert_eq!(not_before, want, "backoff after fail {}", n + 1);
        assert_eq!(fx.outbox(next).not_before, want);
        assert_eq!(fx.outbox(row).state, OutboxState::FailedPresend);
        let bp = fx.bp(id);
        assert_eq!(bp.auto_attempts, u8::try_from(n + 1).unwrap());
        assert_eq!(bp.state, BpState::Sending);
        seqs.push(bp.attempt_seq);
        row = next;
    }
    fx.hand(row);
    let out = run(&fx, fail(row, fx.bp(id).attempt_seq), false)
        .await
        .unwrap();
    assert_eq!(out, FailOutcome::Held { id, alerted: true });
    let bp = fx.bp(id);
    seqs.push(bp.attempt_seq);
    assert_eq!(bp.auto_attempts, 3);
    assert_eq!(bp.state, BpState::HeldUnposted);
    assert!(
        seqs.windows(2).all(|w| w[0] <= w[1]),
        "attempt_seq {seqs:?}"
    );
    assert_eq!(seqs, vec![1, 2, 3, 3]);
    let snap = fx.store.snapshot();
    let held: Vec<_> = snap
        .alerts
        .iter()
        .filter(|a| a.booking_post_id == id && a.kind == AlertKind::Held)
        .collect();
    assert_eq!(held.len(), 1);
    assert_eq!(snap.notes.len(), 1, "FR-88 note");
    assert_eq!(fx.outbox(row).state, OutboxState::FailedPresend);
    assert!(
        !snap.outbox.iter().any(|r| r.state == OutboxState::New),
        "no next row after the third fail"
    );
}

#[tokio::test]
async fn hold_still_happens_when_the_alert_insert_fails() {
    let fx = Fx::new();
    let (id, mut row) = fx.intent("k1").await;
    for _ in 0..2 {
        fx.hand(row);
        let out = run(&fx, fail(row, fx.bp(id).attempt_seq), false)
            .await
            .unwrap();
        let FailOutcome::Retrying { next, .. } = out else {
            panic!("should retry: {out:?}");
        };
        row = next;
    }
    fx.hand(row);
    fx.store.set_fail_alerts(true);
    let out = run(&fx, fail(row, fx.bp(id).attempt_seq), false)
        .await
        .unwrap();
    assert_eq!(out, FailOutcome::Held { id, alerted: false });
    assert_eq!(fx.bp(id).state, BpState::HeldUnposted);
    let snap = fx.store.snapshot();
    assert!(snap.alerts.is_empty());
    assert!(
        snap.notes.is_empty(),
        "note rolled back with the alert savepoint"
    );
}
