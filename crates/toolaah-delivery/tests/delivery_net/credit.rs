//! txn §3 step 5, credit (R-1 a): running `rem_t` / `add_t` / `p_rem`, FULFILLED at `p_rem = 0` and
//! the step 9 `carry_settle` expire (A16 a, G-61-5).

use toolaah_delivery::delivery_net::{CREDIT_INSERT_SQL, NET_ASK_EXPIRE_SQL, NET_FULFIL_SQL};

use crate::{
    AskRow, DO, DO_OLD, Fake, MemberRow, PARTY_A, PETI, SILVER, World, credit_world, req, run,
};

fn carry_settle_ask(net: i64) -> AskRow {
    AskRow {
        q_no: "Q-003".to_owned(),
        kind: "carry_settle".to_owned(),
        chat_jid: crate::JID.to_owned(),
        net_id: Some(net),
        trade_id: None,
        state: "OPEN".to_owned(),
    }
}

/// R-1 a: credit = LEAST(rem_t, add_t, p_rem). 0.1 kg on a 0.2 kg short net: one credit row of
/// 0.1 kg keyed by the DO, net stays AWAIT_PICK, its ask stays OPEN.
#[test]
fn delivery_net_r1a_credit_least_of_rem_add_prem() {
    let mut w = credit_world("AWAIT_PICK", 1_000);
    w.asks.push(carry_settle_ask(400));
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let after = fake.world();
    assert_eq!(after.credits.get(&(400, 1, DO)), Some(&1_000));
    assert_eq!(after.nets[&400].status, "AWAIT_PICK");
    assert_eq!(after.asks[0].state, "OPEN");
    assert_eq!(fake.count(NET_FULFIL_SQL), 0);
    assert_eq!(fake.count(NET_ASK_EXPIRE_SQL), 0);
}

/// R-1 a + G-61-5: a top-up that covers the whole short brings `p_rem` to 0: the credit is capped
/// at the short (rem_t = 0.2), the net moves SP > FULFILLED and its OPEN `carry_settle` ask is
/// EXPIRED (step 9, the only EXPIRED writer).
#[test]
fn delivery_net_fu_at_prem_zero_expires_carry_settle_ask() {
    let mut w = credit_world("AWAIT_PICK", 5_000);
    w.asks.push(carry_settle_ask(400));
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let after = fake.world();
    assert_eq!(
        after.credits.get(&(400, 1, DO)),
        Some(&2_000),
        "capped at the short"
    );
    assert_eq!(after.nets[&400].status, "FULFILLED");
    assert_eq!(after.asks[0].state, "EXPIRED");
    assert_eq!(fake.count(NET_FULFIL_SQL), 1);
    assert_eq!(fake.count(NET_ASK_EXPIRE_SQL), 1);
    // FR-55 runs on the original extra: 0.5 added - 0.2 rem = 0.3 kg (member of an older net, M3).
    assert_eq!(fake.fr55_calls(), vec![(1, 3_000, false)]);
}

/// FU from CARRIED: the net is fulfilled, but txn §3 step 9 expires asks only for FU-from-SP.
#[test]
fn delivery_net_fu_from_carried_does_not_expire() {
    let mut w = credit_world("CARRIED", 2_000);
    w.asks.push(carry_settle_ask(400));
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let after = fake.world();
    assert_eq!(after.nets[&400].status, "FULFILLED");
    assert_eq!(after.asks[0].state, "OPEN");
    assert_eq!(fake.count(NET_ASK_EXPIRE_SQL), 0);
}

/// A16 a (R-1 a): seeded two live nets sharing trade 1 (raw data), each 0.2 kg short; a +0.2 kg
/// delivery credits 0.2 kg in total, not 0.4: net 400 (lower id) takes it all, net 401 none.
#[test]
fn delivery_net_a16a_two_live_nets_sharing_a_trade_credit_once() {
    let mut w = World::new();
    // Trade 1: two peti, 59.6 kg delivered, so rem_t = 0.4 kg; this delivery adds 0.2 kg.
    w.sell(1, PARTY_A, SILVER, 2 * PETI, 2 * PETI - 4_000);
    w.old_net(
        400,
        DO_OLD,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000)],
    );
    w.old_net(
        401,
        DO_OLD - 1,
        PARTY_A,
        SILVER,
        "CARRIED",
        &[(1, -2_000, 2_000)],
    );
    w.peti(101, 1, 2_000);
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let after = fake.world();
    assert_eq!(after.credits.get(&(400, 1, DO)), Some(&2_000));
    assert_eq!(after.credits.get(&(401, 1, DO)), None);
    assert_eq!(
        after.credits.values().sum::<i64>(),
        2_000,
        "0.2 kg, not 0.4"
    );
    assert_eq!(fake.count(CREDIT_INSERT_SQL), 1);
    assert_eq!(after.nets[&400].status, "FULFILLED");
    assert_eq!(after.nets[&401].status, "CARRIED");
}

/// R-1 a: `rem_t` and `p_rem` run across members. Net 400 is 0.3 kg short over trades 1 and 2;
/// trade 1 adds 0.2 kg (rem 0.2), trade 2 adds 0.3 kg (rem 0.1): 0.2 + 0.1 = 0.3 kg, then FU.
#[test]
fn delivery_net_r1a_running_prem_across_members() {
    let mut w = World::new();
    w.sell(1, PARTY_A, SILVER, PETI, PETI - 2_000);
    w.sell(2, PARTY_A, SILVER, PETI, PETI - 1_000);
    w.old_net(
        400,
        DO_OLD,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000), (2, -1_000, 1_000)],
    );
    w.peti(101, 1, 2_000);
    w.peti(102, 2, 3_000);
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    let after = fake.world();
    assert_eq!(after.credits.get(&(400, 1, DO)), Some(&2_000));
    assert_eq!(after.credits.get(&(400, 2, DO)), Some(&1_000));
    assert_eq!(after.nets[&400].status, "FULFILLED");
    // Trade 2's extra beyond its remainder (0.3 - 0.1 = 0.2 kg) is billed once by FR-55.
    assert_eq!(fake.fr55_calls(), vec![(2, 2_000, false)]);
    assert_eq!(
        after.members[&(400, 1)],
        MemberRow {
            petis: 1,
            w_e4: PETI,
            d_e4: -2_000,
            resid_e4: 2_000
        },
        "members are never updated"
    );
}

/// A16 a, with the remainder binding: two live nets sharing trade 1 (0.2 kg short each, raw data)
/// while the trade itself is only 0.2 kg short; +0.4 kg credits 0.2 kg in total (rem_t runs), and
/// the 0.2 kg beyond the remainder goes to FR-55 once.
#[test]
fn delivery_net_a16a_running_rem_across_shared_nets() {
    let mut w = World::new();
    w.sell(1, PARTY_A, SILVER, PETI, PETI - 2_000);
    w.old_net(
        400,
        DO_OLD,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000)],
    );
    w.old_net(
        401,
        DO_OLD - 1,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000)],
    );
    w.peti(101, 1, 4_000);
    let fake = Fake::new(w);
    run(&fake, &req(&[101], &[1])).unwrap();
    let after = fake.world();
    assert_eq!(after.credits.get(&(400, 1, DO)), Some(&2_000));
    assert_eq!(after.credits.get(&(401, 1, DO)), None);
    assert_eq!(after.nets[&401].status, "AWAIT_PICK");
    assert_eq!(fake.fr55_calls(), vec![(1, 2_000, false)]);
}
