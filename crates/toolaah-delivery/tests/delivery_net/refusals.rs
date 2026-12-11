//! Refusals and the error arms: 23505 -> 2033 with the whole txn dropped (R-5, G-61-8), PD -> 2030
//! (R-1), the R-5 fast path, the `do_id` stamp (A20, 2024), the m3 0-row ask, and the step 4 state
//! checks. Every refusal writes nothing.

use toolaah_delivery::delivery_net::{
    DeliveryNetError, MEMBER_INSERT_SQL, NET_INSERT_SQL, NET_KEY_EXISTS_SQL, RELEASE_SQL,
};
use toolaah_ports::ErrorCode;

use crate::{
    DO, Fake, NetRow, PARTY_A, PETI, SILVER, World, assert_zero_writes, credit_world, mixed, req,
    run, two_nets,
};

fn net_on_key(do_id: i64, net_e4: i64, status: &str) -> NetRow {
    NetRow {
        do_id,
        party: PARTY_A,
        commodity: SILVER,
        net_e4,
        petis: 1,
        w_e4: PETI,
        status: status.to_owned(),
        this_tx: false,
    }
}

/// R-5 / G-61-8: a net on the same (DO, party, sell, commodity) key committed after the step 3
/// fast path (a concurrent handover) makes the step 6 INSERT fail with 23505 on
/// `delivery_net_do_party_side_commodity_key`: 2033, no COMMIT, so 0 allocation, net, credit, ask
/// and event rows. No retry and no other statement after the failed INSERT.
#[test]
fn delivery_net_23505_on_net_key_is_2033_and_rolls_back() {
    let w = mixed();
    let fake = Fake::new(w);
    fake.hook(NET_INSERT_SQL, 1, |w: &mut World| {
        w.nets.insert(450, net_on_key(DO, 1_000, "AWAIT_FIX"));
    });
    let before = {
        let mut b = fake.world();
        b.nets.insert(450, net_on_key(DO, 1_000, "AWAIT_FIX"));
        b
    };
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err, DeliveryNetError::HandoverDone);
    assert_eq!(err.code(), 2033);
    assert_eq!(err.name(), "NET_HANDOVER_DONE");
    assert_eq!(DeliveryNetError::HANDOVER_DONE_HTTP_STATUS, 409);
    assert_zero_writes(&fake, &before);
    assert_eq!(fake.begins(), 1, "2033 is not retried");
    assert_eq!(
        fake.sqls().last(),
        Some(&NET_INSERT_SQL),
        "nothing runs after the failed INSERT"
    );
    assert_eq!(fake.count(MEMBER_INSERT_SQL), 0);
    // The release and the credit had run in the same txn before the INSERT; they are dropped.
    assert_eq!(fake.count(RELEASE_SQL), 2);
    assert_eq!(fake.world().allocs[&101].state, "COMMITTED");
    assert!(fake.world().credits.is_empty());
}

/// R-1: a delivery on a member of a PRICE_DIFF_AWAIT_FIX net is 2030 under the trade lock, before
/// any write; P unchanged.
#[test]
fn delivery_net_r1_pd_net_is_2030_with_zero_writes() {
    let w = credit_world("PRICE_DIFF_AWAIT_FIX", 1_000);
    let before = w.clone();
    let fake = Fake::new(w);
    let err = run(&fake, &req(&[101], &[1])).unwrap_err();
    assert_eq!(err, DeliveryNetError::Refused);
    assert_eq!(err.code(), 2030);
    assert_zero_writes(&fake, &before);
    assert!(fake.writes().is_empty(), "refused before any write");
}

/// R-5 fast path: the same DO already has a net on the key and this delivery has a non-zero d_i on
/// that key: 2033 under the trade lock with 0 writes and no second net.
#[test]
fn delivery_net_r5_same_do_nonzero_d_is_2033_with_zero_writes() {
    let mut w = World::new();
    w.sell(2, PARTY_A, SILVER, PETI, 0);
    w.peti(102, 2, PETI + 2_000);
    w.nets.insert(450, net_on_key(DO, 1_000, "AWAIT_FIX"));
    let before = w.clone();
    let fake = Fake::new(w);
    let err = run(&fake, &req(&[102], &[2])).unwrap_err();
    assert_eq!(err, DeliveryNetError::HandoverDone);
    assert_zero_writes(&fake, &before);
    assert!(fake.writes().is_empty());
    assert_eq!(fake.count(NET_KEY_EXISTS_SQL), 1);
    assert_eq!(fake.count(NET_INSERT_SQL), 0);
}

/// R-5: same DO, all d_i = 0: no new net, no 2033; the live net of that DO is credited.
#[test]
fn delivery_net_r5_same_do_all_d_zero_credits_only() {
    let mut w = World::new();
    // Net 450 of this DO is 0.2 kg short over trade 1.
    w.sell(1, PARTY_A, SILVER, PETI, PETI - 2_000);
    w.old_net(
        450,
        DO,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000)],
    );
    w.peti(101, 1, 2_000);
    // Trade 2 delivers an exact peti (d_i = 0) on the same key.
    w.sell(2, PARTY_A, SILVER, PETI, 0);
    w.peti(102, 2, PETI);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    let after = fake.world();
    assert!(after.new_nets(&before).is_empty());
    assert_eq!(after.credits.get(&(450, 1, DO)), Some(&2_000));
    assert_eq!(after.nets[&450].status, "FULFILLED");
    assert_eq!(fake.count(NET_INSERT_SQL), 0);
}

/// A20 / Q-2: an allocation already stamped with another DO is 2024 with 0 writes; the same DO
/// passes (idempotent stamp).
#[test]
fn delivery_net_a20_do_id_mismatch_is_2024() {
    let mut w = two_nets();
    w.allocs.get_mut(&102).unwrap().do_id = Some(DO + 1);
    let before = w.clone();
    let fake = Fake::new(w);
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err, DeliveryNetError::NetImmut);
    assert_eq!(err.code(), 2024);
    assert_zero_writes(&fake, &before);
    assert!(fake.writes().is_empty());

    let mut w = two_nets();
    w.allocs.get_mut(&102).unwrap().do_id = Some(DO);
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(fake.world().allocs[&102].do_id, Some(DO));
}

/// m3: the ask INSERT on a net created in this txn hits 0 rows: INTERNAL, txn dropped.
#[test]
fn delivery_net_m3_zero_row_ask_is_internal() {
    let w = two_nets();
    let before = w.clone();
    let fake = Fake::new(w);
    fake.ask_insert_zero();
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    match &err {
        DeliveryNetError::Port(e) => assert_eq!(e.code, ErrorCode::Internal),
        other => panic!("expected INTERNAL, got {other:?}"),
    }
    assert_eq!(err.code(), 9001);
    assert_zero_writes(&fake, &before);
}

/// Step 4 as `handover::flow::plan`: RELEASED / RECEIVED are 2005, PREVIEW / REVERSED are
/// VALIDATION, a missing id is NOT_FOUND; all before any write.
#[test]
fn delivery_net_step4_states_as_handover_plan() {
    for (state, want) in [
        ("RELEASED", ErrorCode::ReleasedLocked),
        ("RECEIVED", ErrorCode::ReleasedLocked),
        ("PREVIEW", ErrorCode::Validation),
        ("REVERSED", ErrorCode::Validation),
    ] {
        let mut w = two_nets();
        w.allocs.get_mut(&102).unwrap().state = state;
        let before = w.clone();
        let fake = Fake::new(w);
        let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
        assert_eq!(err.code(), want.num(), "{state}");
        assert_zero_writes(&fake, &before);
        assert!(fake.writes().is_empty(), "{state}");
    }
    let w = two_nets();
    let before = w.clone();
    let fake = Fake::new(w);
    let err = run(&fake, &req(&[101, 102, 109], &[1, 2])).unwrap_err();
    assert_eq!(err.code(), ErrorCode::NotFound.num());
    assert_zero_writes(&fake, &before);
}

/// Empty or repeated allocations: the same VALIDATION as `handover::flow::sorted_ids`, before the
/// claim.
#[test]
fn delivery_net_empty_or_repeated_allocations_validation() {
    for allocs in [vec![], vec![101, 101]] {
        let fake = Fake::new(two_nets());
        let err = run(&fake, &req(&allocs, &[1])).unwrap_err();
        let DeliveryNetError::Port(e) = err else {
            panic!("expected VALIDATION");
        };
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(e.fields.len(), 1);
        assert_eq!(e.fields[0].path, "allocations");
        assert!(fake.log().is_empty(), "no claim, no txn");
    }
}

/// Step 0: a different `attempt_id` on the `msg_claim` row is CLAIM_LEASE_LOST with 0 writes.
#[test]
fn delivery_net_step0_fence_lost_is_claim_lease_lost() {
    let mut w = two_nets();
    w.attempt_id = 2;
    let before = w.clone();
    let fake = Fake::new(w);
    let err = run(&fake, &req(&[101, 102], &[1, 2])).unwrap_err();
    assert_eq!(err.code(), ErrorCode::ClaimLeaseLost.num());
    assert_zero_writes(&fake, &before);
}
