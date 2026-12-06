//! txn §3 steps 0 and 2: the claim (NFR-17 replay), the re-read after the trade lock (retry once,
//! then 3004), 40P01 retried once, lock timeout 3004.

use toolaah_delivery::delivery_net::TRADE_LOCK_SQL;
use toolaah_ports::{Error, ErrorCode, StoredResult};

use crate::{
    DO_OLD, Fake, MemberRow, NetRow, PETI, SILVER, World, assert_zero_writes, req, run, two_nets,
};

/// A concurrent txn puts trade 1 into a new live SP net between the pre-read and the lock, so
/// `$cand` and `$nets` both change.
fn add_live_net(id: i64) -> impl FnMut(&mut World) + Send + 'static {
    move |w: &mut World| {
        w.nets.insert(
            id,
            NetRow {
                do_id: DO_OLD - id,
                party: crate::PARTY_B,
                commodity: SILVER,
                net_e4: -1_000,
                petis: 1,
                w_e4: PETI,
                status: "AWAIT_PICK".to_owned(),
                this_tx: false,
            },
        );
        w.members.insert(
            (id, 1),
            MemberRow {
                petis: 1,
                w_e4: PETI,
                d_e4: -1_000,
                resid_e4: 1_000,
            },
        );
    }
}

/// Step 2: the re-read under the trade lock differs once: ROLLBACK and one retry, which commits
/// with the new sets (trade 1 is now credit-only, R-1 b).
#[test]
fn delivery_net_reread_change_retries_once() {
    let fake = Fake::new(two_nets());
    fake.hook(TRADE_LOCK_SQL, 1, add_live_net(600));
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(fake.begins(), 2);
    assert_eq!(fake.commits(), 1);
    let after = fake.world();
    assert!(
        after
            .nets
            .values()
            .all(|n| !(n.party == crate::PARTY_B && n.do_id == crate::DO))
    );
    assert_eq!(
        fake.count(TRADE_LOCK_SQL),
        2,
        "one trade lock statement per attempt"
    );
}

/// Step 2: a second change is 503 3004 BUSY with 0 writes.
#[test]
fn delivery_net_reread_change_twice_is_3004() {
    let fake = Fake::new(two_nets());
    fake.hook(TRADE_LOCK_SQL, 1, add_live_net(600));
    fake.hook(TRADE_LOCK_SQL, 1, add_live_net(601));
    let mut before = two_nets();
    add_live_net(600)(&mut before);
    add_live_net(601)(&mut before);
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err.code(), ErrorCode::Busy.num());
    assert_eq!(fake.begins(), 2);
    assert_zero_writes(&fake, &before);
    assert!(fake.writes().is_empty());
}

/// 40P01 (RETRY_EXHAUSTED from the adapter) is retried once; a second one is returned.
#[test]
fn delivery_net_deadlock_retried_once() {
    let fake = Fake::new(two_nets());
    fake.fail(
        TRADE_LOCK_SQL,
        1,
        Error::new(ErrorCode::RetryExhausted, "db: deadlock detected"),
    );
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(fake.begins(), 2);
    assert_eq!(fake.commits(), 1);

    let w = two_nets();
    let before = w.clone();
    let fake = Fake::new(w);
    fake.fail(
        TRADE_LOCK_SQL,
        2,
        Error::new(ErrorCode::RetryExhausted, "db: deadlock detected"),
    );
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err.code(), ErrorCode::RetryExhausted.num());
    assert_eq!(fake.begins(), 2);
    assert_zero_writes(&fake, &before);
}

/// A lock timeout (55P03, BUSY) is 3004 at once, no retry.
#[test]
fn delivery_net_lock_timeout_is_3004() {
    let w = two_nets();
    let before = w.clone();
    let fake = Fake::new(w);
    fake.fail(
        TRADE_LOCK_SQL,
        1,
        Error::new(
            ErrorCode::Busy,
            "db: canceling statement due to lock timeout",
        ),
    );
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err.code(), 3004);
    assert_eq!(fake.begins(), 1);
    assert_zero_writes(&fake, &before);
}

/// Step 0 / NFR-17: a claim already DONE returns the stored 200 with no transaction at all.
#[test]
fn delivery_net_claim_done_returns_stored_200() {
    let w = two_nets();
    let before = w.clone();
    let fake = Fake::new(w);
    let mut stored = StoredResult::default();
    stored.http_status = Some(200);
    stored.result = Some("{\"do_id\":900}".to_owned());
    fake.claim_done(stored.clone());
    assert_eq!(run(&fake, &req(&[101, 102], &[1, 2])).unwrap(), stored);
    assert_eq!(fake.effects(), vec!["claim".to_owned()]);
    assert_zero_writes(&fake, &before);
}

/// Step 11: the first run stores its 200 result on the claim, inside the txn, before the events.
#[test]
fn delivery_net_finish_stores_200_before_events() {
    let fake = Fake::new(two_nets());
    let got = run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(got.http_status, Some(200));
    let finished = fake.0.lock().unwrap().finished.clone();
    assert_eq!(finished, vec![got.clone()]);
    let body = got.result.unwrap();
    assert!(body.contains("\"do_id\":900"), "{body}");
    assert!(body.contains("\"nets\":[500,501]"), "{body}");
    let e = fake.effects();
    let finish = e.iter().position(|x| x == "finish").unwrap();
    let append = e.iter().position(|x| x.starts_with("append")).unwrap();
    assert!(finish < append);
}
