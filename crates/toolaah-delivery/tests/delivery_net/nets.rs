//! txn §3 steps 1, 6, 7: `$cand` (M10, R-1 b), new nets in `party_id, commodity_id` order (m7),
//! members and their sums (M5), the invoice link (M7) and the FR-55 skip set (M3, A2).

use toolaah_delivery::delivery_net::{MEMBER_INSERT_SQL, NET_INSERT_SQL};
use toolaah_ports::Param;

use crate::{
    Call, DO, DO_OLD, Fake, GOLD, MemberRow, PARTY_A, PARTY_B, PETI, SILVER, SILVER_2, World,
    credit_world, mixed, req, run, two_nets,
};

/// R-1 b (A16 b): trade 1 is in a live SP net, so on this later final delivery it is credit-only:
/// no `delivery_net_trade` row for it in a new net. Trade 2 (same party, not in a live net) still
/// gets its own net.
#[test]
fn delivery_net_r1b_live_net_member_is_credit_only() {
    let mut w = mixed();
    // Trade 1's top-up would be a non-zero d_i on a final delivery if it were a candidate.
    w.allocs.get_mut(&101).unwrap().weight = 5_000;
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    let after = fake.world();
    let new = after.new_nets(&before);
    assert_eq!(new.len(), 1);
    let (net, row) = &new[0];
    assert_eq!((row.do_id, row.party, row.commodity), (DO, PARTY_A, SILVER));
    assert!(after.members.contains_key(&(*net, 2)));
    assert!(
        !after.members.contains_key(&(*net, 1)),
        "trade 1 never joins a second live net"
    );
    assert_eq!(after.credits.get(&(400, 1, DO)), Some(&2_000));
}

/// R-1 b: every candidate in a live SP/CF net is excluded, so no net at all.
#[test]
fn delivery_net_r1b_all_candidates_excluded_no_net() {
    for status in ["AWAIT_PICK", "CARRIED"] {
        let w = credit_world(status, 1_000);
        let before = w.clone();
        let fake = Fake::new(w);
        run(&fake, &req(&[101], &[1])).unwrap();
        assert!(fake.world().new_nets(&before).is_empty(), "{status}");
        assert_eq!(fake.count(NET_INSERT_SQL), 0);
    }
}

/// m7: new nets are inserted in `ORDER BY party_id, commodity_id`, whatever the trade order.
#[test]
fn delivery_net_m7_nets_inserted_in_party_commodity_order() {
    let mut w = two_nets();
    // Party A gets a second commodity (trade 3) and party B's trade has the lowest id.
    w.sell(3, PARTY_A, SILVER_2, PETI, 0);
    w.peti(103, 3, PETI + 1_000);
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103], &[1, 2, 3])).unwrap();
    let keys: Vec<(i64, i64)> = fake
        .log()
        .into_iter()
        .filter_map(|c| match c {
            Call::Sql(s, p) if s == NET_INSERT_SQL => match (p.get(1), p.get(2)) {
                (Some(Param::I64(party)), Some(Param::I64(c))) => Some((*party, *c)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        keys,
        vec![(PARTY_A, SILVER), (PARTY_A, SILVER_2), (PARTY_B, SILVER)]
    );
}

/// M5: member `d_e4` sums equal `net_e4` (and `petis`, `w_e4` likewise), so `trg_dn_sums` passes at
/// COMMIT; status is by sign; `resid_e4 = GREATEST(qty - delivered_after, 0)`.
#[test]
fn delivery_net_m5_member_sums_equal_net() {
    let mut w = World::new();
    // Party A silver: trade 1 two peti (+0.2, -0.1), trade 2 one peti (-0.4) of a two-peti trade.
    w.sell(1, PARTY_A, SILVER, 2 * PETI, 0);
    w.peti(101, 1, PETI + 2_000);
    w.peti(102, 1, PETI - 1_000);
    w.sell(2, PARTY_A, SILVER, 2 * PETI, PETI);
    w.peti(103, 2, PETI - 4_000);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103], &[1, 2])).unwrap();
    let after = fake.world();
    let new = after.new_nets(&before);
    assert_eq!(new.len(), 1);
    let (net, row) = &new[0];
    assert_eq!(row.net_e4, -3_000);
    assert_eq!(row.petis, 3);
    assert_eq!(row.w_e4, 3 * PETI);
    assert_eq!(row.status, "AWAIT_PICK");
    assert_eq!(
        after.members[&(*net, 1)],
        MemberRow {
            petis: 2,
            w_e4: 2 * PETI,
            d_e4: 1_000,
            resid_e4: 0
        }
    );
    assert_eq!(
        after.members[&(*net, 2)],
        MemberRow {
            petis: 1,
            w_e4: PETI,
            d_e4: -4_000,
            resid_e4: 4_000
        }
    );
    let d: i64 = after
        .members
        .iter()
        .filter(|(k, _)| k.0 == *net)
        .map(|(_, m)| m.d_e4)
        .sum();
    assert_eq!(d, row.net_e4);
    assert_eq!(fake.commits(), 1);
    // A short net gets a `carry_settle` ask keyed by net_id only; no per-trade ask.
    assert_eq!(after.asks.len(), 1);
    assert_eq!(after.asks[0].kind, "carry_settle");
    assert_eq!(after.asks[0].net_id, Some(*net));
    assert_eq!(after.asks[0].trade_id, None);
    assert_eq!(after.asks[0].q_no, "Q-007");
    assert_eq!(after.asks[0].chat_jid, crate::JID);
}

/// Status by sign: +0.2 kg is AWAIT_FIX with a `net_fix` ask; net 0 is NET_ZERO with no ask.
#[test]
fn delivery_net_status_by_sign_and_no_ask_for_zero() {
    let mut w = World::new();
    w.sell(1, PARTY_A, SILVER, 2 * PETI, 0);
    w.peti(101, 1, PETI + 2_000);
    w.peti(102, 1, PETI - 2_000);
    w.sell(2, PARTY_B, SILVER, PETI, 0);
    w.peti(103, 2, PETI + 2_000);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103], &[1, 2])).unwrap();
    let after = fake.world();
    let new = after.new_nets(&before);
    let status: Vec<(&str, i64)> = new
        .iter()
        .map(|(_, n)| (n.status.as_str(), n.net_e4))
        .collect();
    assert_eq!(status, vec![("NET_ZERO", 0), ("AWAIT_FIX", 2_000)]);
    assert_eq!(after.asks.len(), 1, "no ask for a zero net");
    assert_eq!(after.asks[0].kind, "net_fix");
    assert_eq!(after.asks[0].net_id, Some(new[1].0));
}

/// M10 (G-61-9): all `d_i = 0`, or a non-final delivery, or gold, or buy: no net, no member, no
/// ask. Those allocations are only released and stamped.
#[test]
fn delivery_net_m10_no_net_when_all_d_zero_or_not_final() {
    let mut w = World::new();
    // Trade 1: final, every peti exact (d_i = 0).
    w.sell(1, PARTY_A, SILVER, PETI, 0);
    w.peti(101, 1, PETI);
    // Trade 2: +0.1 kg but not final.
    w.sell(2, PARTY_A, SILVER, 2 * PETI, 0);
    w.peti(102, 2, PETI + 1_000);
    // Trade 3: gold, final, extra weight.
    w.sell(3, PARTY_A, GOLD, 10_000, 0);
    w.bar(103, 3, 10_500);
    // Trade 4: buy, peti, final, extra weight.
    w.buy(4, PARTY_B, SILVER, PETI);
    w.peti(104, 4, PETI + 1_000);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103, 104], &[1, 3, 4])).unwrap();
    let after = fake.world();
    assert!(after.new_nets(&before).is_empty());
    assert_eq!(fake.count(NET_INSERT_SQL), 0);
    assert_eq!(fake.count(MEMBER_INSERT_SQL), 0);
    assert!(after.asks.is_empty());
    for id in [101, 102, 103, 104] {
        assert_eq!(after.allocs[&id].state, "RELEASED");
        assert_eq!(after.allocs[&id].do_id, Some(DO));
    }
}

/// M3 / A2: FR-55 is skipped only for the members of the nets created in this txn. A non-member
/// (gold) and a member of an older live net with `extra_t > 0` are billed through the seam, after
/// every `delivery_net` write and before `series`; the new member never reaches the seam.
#[test]
fn delivery_net_m3_a2_fr55_skip_only_new_members() {
    let mut w = World::new();
    // Trade 1: older live net member (0.2 kg short), delivers 0.5 kg: credit 0.2, FR-55 0.3.
    w.sell(1, PARTY_A, SILVER, PETI, PETI - 2_000);
    w.old_net(
        400,
        DO_OLD,
        PARTY_A,
        SILVER,
        "AWAIT_PICK",
        &[(1, -2_000, 2_000)],
    );
    w.peti(101, 1, 5_000);
    // Trade 2: new member, +0.2 kg over its qty: the net bills it, no FR-55.
    w.sell(2, PARTY_A, SILVER, PETI, 0);
    w.peti(102, 2, PETI + 2_000);
    // Trade 3: gold non-member, 0.05 kg over: FR-55.
    w.sell(3, PARTY_B, GOLD, 10_000, 0);
    w.bar(103, 3, 10_500);
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103], &[1, 2, 3])).unwrap();
    assert_eq!(fake.fr55_calls(), vec![(1, 3_000, false), (3, 500, false)]);
    let effects = fake.effects();
    let pos = |name: &str| effects.iter().position(|e| e == name).unwrap();
    let last_net_write = effects
        .iter()
        .rposition(|e| matches!(e.as_str(), "credit" | "net" | "member" | "link" | "fulfil"))
        .unwrap();
    assert!(
        last_net_write < pos("fr55:1"),
        "m11a: no delivery_net write after the seam"
    );
    assert!(pos("fr55:3") < pos("series_upsert"));
    // The seam's events are appended after the handover event, at ledger_head.
    let actions: Vec<String> = fake.events().into_iter().map(|e| e.action).collect();
    assert_eq!(
        actions,
        vec!["allocation.handover", "fr55.extra", "fr55.extra"]
    );
}

/// M7: when the DO's invoice chain exists, each new net links to its root once, after its members.
#[test]
fn delivery_net_m7_invoice_link_when_chain_exists() {
    let mut w = two_nets();
    w.invoice_roots.insert((PARTY_A, DO), 77);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102], &[1, 2])).unwrap();
    let after = fake.world();
    let new = after.new_nets(&before);
    let a = new.iter().find(|(_, n)| n.party == PARTY_A).unwrap().0;
    assert_eq!(after.links, [(a, 77)].into_iter().collect());
    let effects = fake.effects();
    assert_eq!(
        &effects[8..13],
        &["net", "member", "link", "net", "member"].map(str::to_owned)
    );
}

/// Same-handover allocation of a trade that is not in `final_trades` is never a candidate, even
/// when another trade of the same party/commodity makes a net (M10 per trade).
#[test]
fn delivery_net_m10_non_final_trade_not_a_member() {
    let mut w = two_nets();
    w.sell(3, PARTY_A, SILVER, 2 * PETI, 0);
    w.peti(103, 3, PETI + 1_000);
    let before = w.clone();
    let fake = Fake::new(w);
    run(&fake, &req(&[101, 102, 103], &[1, 2])).unwrap();
    let after = fake.world();
    for (net, _) in after.new_nets(&before) {
        assert!(!after.members.contains_key(&(net, 3)));
    }
    // Trade 3 is billed nothing (0.1 kg over one peti of two is not past its qty).
    assert!(fake.fr55_calls().is_empty());
}
