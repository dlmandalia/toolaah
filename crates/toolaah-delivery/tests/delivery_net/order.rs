//! 12-delta-v061-txn.md §3 exact order (steps 0-12) for the four path shapes, and M4: one trade
//! lock statement and at most one net lock statement per attempt.

use toolaah_delivery::delivery_net::{DELIVERY_NET_PATH, NET_LOCK_SQL, TRADE_LOCK_SQL};

use crate::{Call, Fake, credit_world, handover_only, mixed, req, run, slot, two_nets};

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// Every effect's slot, in order, is a subsequence of [`DELIVERY_NET_PATH`] (a step may repeat).
fn assert_on_path(effects: &[String]) {
    let mut at = 0;
    for e in effects {
        let Some(step) = slot(e) else { continue };
        match DELIVERY_NET_PATH
            .iter()
            .enumerate()
            .skip(at)
            .find(|(_, p)| **p == step)
        {
            Some((i, _)) => at = i,
            None => panic!("{e} ({step:?}) is out of DELIVERY_NET_PATH order in {effects:?}"),
        }
    }
}

/// txn §3, handover only (gold, not final, exact weight): fence, ONE trade lock, allocation lock
/// and release, claim DONE, the handover event at `ledger_head`, COMMIT. No net statement.
#[test]
fn delivery_net_order_handover_only() {
    let fake = Fake::new(handover_only());
    run(&fake, &req(&[101], &[])).unwrap();
    assert_eq!(
        fake.effects(),
        strs(&[
            "claim",
            "begin",
            "lock_timeout",
            "fence",
            "trade_lock",
            "alloc_lock",
            "release",
            "finish",
            "append:allocation.handover",
            "commit",
        ])
    );
    assert_on_path(&fake.effects());
}

/// txn §3 step 5 (R-1 a), credit only: the net lock comes after the release, one credit row, no
/// FU (0.1 of 0.2 kg), no new net, no ask, and credit adds no event.
#[test]
fn delivery_net_order_credit_only() {
    let fake = Fake::new(credit_world("AWAIT_PICK", 1_000));
    run(&fake, &req(&[101], &[1])).unwrap();
    assert_eq!(
        fake.effects(),
        strs(&[
            "claim",
            "begin",
            "lock_timeout",
            "fence",
            "trade_lock",
            "alloc_lock",
            "release",
            "net_lock",
            "credit",
            "finish",
            "append:allocation.handover",
            "commit",
        ])
    );
    assert_on_path(&fake.effects());
}

/// txn §3, mixed credit + new net (A3 shape): release, net lock, credit, then the new net and its
/// member in the same `delivery_net` slot, then `series` and the `net_fix` ask, claim DONE, event.
#[test]
fn delivery_net_order_mixed_credit_and_new_net() {
    let fake = Fake::new(mixed());
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(
        fake.effects(),
        strs(&[
            "claim",
            "begin",
            "lock_timeout",
            "fence",
            "trade_lock",
            "alloc_lock",
            "release",
            "release",
            "net_lock",
            "credit",
            "net",
            "member",
            "series_upsert",
            "series_lock",
            "series_bump",
            "ask",
            "finish",
            "append:allocation.handover",
            "commit",
        ])
    );
    assert_on_path(&fake.effects());
}

/// txn §3, two new nets (m7 order): every net and member before `series`; the series is locked
/// once and moved on once per ask; then both asks. No net lock (no live net).
#[test]
fn delivery_net_order_two_nets() {
    let fake = Fake::new(two_nets());
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    assert_eq!(
        fake.effects(),
        strs(&[
            "claim",
            "begin",
            "lock_timeout",
            "fence",
            "trade_lock",
            "alloc_lock",
            "release",
            "release",
            "net",
            "member",
            "net",
            "member",
            "series_upsert",
            "series_lock",
            "series_bump",
            "series_bump",
            "ask",
            "ask",
            "finish",
            "append:allocation.handover",
            "commit",
        ])
    );
    assert_on_path(&fake.effects());
}

/// M4: per attempt exactly ONE `trade` lock statement (the whole `$lock_set` as one array
/// parameter, members of live nets included) and at most ONE `delivery_net` lock statement.
#[test]
fn delivery_net_m4_one_trade_lock_and_one_net_lock_statement() {
    for (world, allocs, finals) in [
        (handover_only(), vec![101], vec![]),
        (credit_world("AWAIT_PICK", 1_000), vec![101], vec![1]),
        (mixed(), vec![101, 102], vec![1, 2]),
        (two_nets(), vec![101, 102], vec![1, 2]),
    ] {
        let fake = Fake::new(world);
        run(&fake, &req(&allocs, &finals)).unwrap();
        assert_eq!(fake.begins(), 1);
        assert_eq!(fake.count(TRADE_LOCK_SQL), 1, "one trade lock statement");
        assert!(
            fake.count(NET_LOCK_SQL) <= 1,
            "at most one net lock statement"
        );
    }
    // The mixed case locks both delivery trades in one statement, ascending.
    let fake = Fake::new(mixed());
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    let lock = fake
        .log()
        .into_iter()
        .find_map(|c| match c {
            Call::Sql(s, p) if s == TRADE_LOCK_SQL => Some(p),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        lock,
        vec![toolaah_ports::Param::Text("{1,2}".into())],
        "lock set bound as one array"
    );
}

/// M4: a live net's other members join `$lock_set`, so they are locked by the same statement.
#[test]
fn delivery_net_m4_lock_set_includes_live_net_members() {
    let mut w = credit_world("AWAIT_PICK", 1_000);
    w.sell(3, crate::PARTY_A, crate::SILVER, crate::PETI, crate::PETI);
    w.members.insert(
        (400, 3),
        crate::MemberRow {
            petis: 1,
            w_e4: crate::PETI,
            d_e4: 0,
            resid_e4: 0,
        },
    );
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let locks: Vec<Vec<toolaah_ports::Param>> = fake
        .log()
        .into_iter()
        .filter_map(|c| match c {
            Call::Sql(s, p) if s == TRADE_LOCK_SQL => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(
        locks,
        vec![vec![toolaah_ports::Param::Text("{1,3}".into())]]
    );
    assert_eq!(
        fake.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Sql(s, p) if s == NET_LOCK_SQL => Some(p),
                _ => None,
            })
            .collect::<Vec<_>>(),
        vec![vec![toolaah_ports::Param::Text("{400}".into())]]
    );
}
