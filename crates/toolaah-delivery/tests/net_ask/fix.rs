//! txn2 §2: the `net_fix` reply (Req 9-12, 15; criteria 4-10).

use toolaah_delivery::net_ask::{
    FIX_ASK_ANSWER_CAS_SQL, FIX_ASK_OPEN_READ_SQL, FIX_ASK_STORE_SQL, MSG_CLAIM_FENCE_SQL,
    NET_EXTRA_BILLED_CAS_SQL, NET_LOCK_SQL, NetAskError, NetFixOutcome, NetFixReq, NetMember,
    TRADE_LOCK_SQL, parse_fix_answer_json,
};
use toolaah_ports::ErrorCode;
use toolaah_types::{Money, TradeId, Version};

use crate::*;

#[path = "../../../toolaah-wa-parse/src/net_fix/mod.rs"]
#[allow(dead_code)]
mod wa_parse_net_fix;

fn members() -> Vec<NetMember> {
    vec![
        NetMember {
            trade_id: TradeId::new(T1),
            version: Version::new(3),
        },
        NetMember {
            trade_id: TradeId::new(T2),
            version: Version::new(5),
        },
    ]
}

#[test]
fn net_ask_fix_link_net_then_ask() {
    let fake = Fake::new(World::ef_linked());
    let out = block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    let NetFixOutcome::Billed(stored) = out else {
        panic!("expected Billed, got {out:?}");
    };
    assert_eq!(
        stored.result.as_deref(),
        Some(r#"{"fix":"billed","net_id":7,"ask_id":11}"#)
    );

    let log = fake.log();
    let fence = pos(&log, |c| is_sql(c, MSG_CLAIM_FENCE_SQL));
    let lock = pos(&log, |c| is_sql(c, TRADE_LOCK_SQL));
    let net_fu = pos(&log, |c| is_sql(c, NET_LOCK_SQL));
    let net_cas = pos(&log, |c| is_sql(c, NET_EXTRA_BILLED_CAS_SQL));
    let bill = pos(&log, |c| matches!(c, Call::Bill { .. }));
    let ask_cas = pos(&log, |c| is_sql(c, FIX_ASK_ANSWER_CAS_SQL));
    let finish = pos(&log, |c| is_sql(c, FAKE_FINISH));
    let first_append = pos(&log, |c| matches!(c, Call::Append(_)));
    let commit = pos(&log, |c| *c == Call::Commit);
    assert!(
        fence < lock && lock < net_fu && net_fu < net_cas,
        "{log:#?}"
    );
    assert!(
        net_cas < bill && bill < ask_cas && ask_cas < finish,
        "{log:#?}"
    );
    assert!(finish < first_append && first_append < commit, "{log:#?}");
    assert_eq!(fake.count(TRADE_LOCK_SQL), 1, "one member lock statement");

    // The net CAS is the first write.
    assert_eq!(fake.writes().first(), Some(&NET_EXTRA_BILLED_CAS_SQL));
    // K appends, the last calls before COMMIT.
    let appends = fake.appends();
    assert_eq!(appends.len(), 2);
    assert!(
        log[first_append..commit]
            .iter()
            .all(|c| matches!(c, Call::Append(_) | Call::Sql(FAKE_APPEND, _)))
    );
    assert_eq!(appends[0].object_id, T1.to_string());
    assert_eq!(appends[1].object_id, T2.to_string());
    assert_eq!(appends[0].version, Version::new(3));
    assert_eq!(appends[1].version, Version::new(5));
    for e in &appends {
        assert_eq!(e.action, "extra_short_settlement");
        assert_eq!(e.object_type, "trade");
        assert_eq!(
            e.after.as_deref(),
            Some(
                r#"{"kind":"EXTRA_BILLED","net_id":7,"inv_no":"INV/25-26/0042","petis_combined":4,"net_e4":1500,"rate_paise":15250000,"fix_p":15250000}"#
            )
        );
    }
    assert_eq!(
        log[bill],
        Call::Bill {
            net_id: NET,
            fix: FIX
        }
    );

    let w = fake.world();
    assert_eq!(w.net().status, "EXTRA_BILLED");
    assert_eq!(w.net().fix, Some((15_200_000, 50_000, 15_250_000)));
    assert_eq!(w.ask(FIX_ASK).state, "ANSWERED");
    assert_eq!(w.ask(FIX_ASK).answer.as_deref(), Some(FIX_JSON));
    assert_eq!(w.lines, 1);
    assert!(w.outbox.is_empty(), "a line has no outbox row");
    assert_eq!(fake.commits(), 1);
}

#[test]
fn net_ask_fix_link_issued_note_rows_in_order() {
    let fake = Fake::new(World::ef_linked());
    let asks = fake.asks_with(BillMode::Note, SettleMode::Settled, true);
    let out = block_on(asks.fix_reply(&fix_req("k1"))).unwrap();
    assert!(matches!(out, NetFixOutcome::Billed(_)));
    let log = fake.log();
    let ask_cas = pos(&log, |c| is_sql(c, FIX_ASK_ANSWER_CAS_SQL));
    let outbox = pos(&log, |c| is_sql(c, SEAM_OUTBOX_SQL));
    let finish = pos(&log, |c| is_sql(c, FAKE_FINISH));
    assert!(ask_cas < outbox && outbox < finish, "{log:#?}");
    let actions: Vec<String> = fake.appends().into_iter().map(|e| e.action).collect();
    assert_eq!(
        actions,
        [
            "extra_short_settlement",
            "extra_short_settlement",
            "note.issue"
        ]
    );
    let w = fake.world();
    assert_eq!(w.notes, 1);
    assert_eq!(w.outbox, [r#"render|{"note_id":9}"#]);
}

#[test]
fn net_ask_ask_update_pins_kind_and_net_id() {
    // Every ask UPDATE constant in net_ask pins kind and payload->>'net_id' (m4).
    let sql = include_str!("../../src/net_ask/sql.rs");
    let mut updates = 0;
    for stmt in sql.split("pub const ").skip(1) {
        let body = stmt.split(";\n").next().unwrap();
        if body.contains("\"UPDATE ask") {
            updates += 1;
            assert!(
                body.contains("kind = 'net_fix'") || body.contains("kind = 'carry_settle'"),
                "ask UPDATE without kind pin: {body}"
            );
            assert!(
                body.contains("payload->>'net_id'"),
                "ask UPDATE without net pin: {body}"
            );
        }
    }
    assert_eq!(updates, 3, "the answer CAS, the store and the pick CAS");
    for s in [
        FIX_ASK_ANSWER_CAS_SQL,
        FIX_ASK_STORE_SQL,
        PICK_ASK_ANSWER_CAS_SQL,
    ] {
        assert!(s.contains("payload->>'net_id' = $4"), "{s}");
    }

    // The ask id belongs to another net: 2030, nothing committed, no bill.
    for linked in [true, false] {
        let mut w = if linked {
            World::ef_linked()
        } else {
            World::ef()
        };
        w.asks.push(ask(21, "net_fix", OTHER_NET, "Q-021"));
        let fake = Fake::new(w.clone());
        assert_refused(block_on(fake.asks().fix_reply(&fix_req_for("k1", 21, NET))));
        assert_zero_writes(&fake, &w);
        assert_eq!(fake.bills(), 0);
        assert_eq!(fake.world().net().status, "AWAIT_FIX");
        assert!(fake.writes().is_empty());
    }

    // The ask id is this net's `carry_settle` ask: 2030 the same way.
    let mut w = World::with_net("AWAIT_FIX", 1_500);
    w.link(ROOT);
    w.asks.push(ask(22, "carry_settle", NET, "Q-022"));
    let fake = Fake::new(w.clone());
    assert_refused(block_on(fake.asks().fix_reply(&fix_req_for("k1", 22, NET))));
    assert_zero_writes(&fake, &w);
    assert_eq!(fake.bills(), 0);

    // The pinned CAS itself decides: with the plain read forced past, the CAS hits 0 rows on the
    // other net's ask and the net CAS and bill are rolled back.
    let mut w = World::ef_linked();
    w.asks.push(ask(21, "net_fix", OTHER_NET, "Q-021"));
    let fake = Fake::new(w.clone());
    fake.force(FIX_ASK_OPEN_READ_SQL, Forced::Value(Some(21)));
    assert_refused(block_on(fake.asks().fix_reply(&fix_req_for("k1", 21, NET))));
    assert_zero_writes(&fake, &w);
    assert_eq!(fake.count(FIX_ASK_ANSWER_CAS_SQL), 1);
    assert_eq!(fake.world().net().status, "AWAIT_FIX");
    assert_eq!(fake.world().net().fix, None);
}

#[test]
fn net_ask_fix_no_link_stores_answer() {
    let fake = Fake::new(World::ef());
    let out = block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    let NetFixOutcome::Stored(stored) = out else {
        panic!("expected Stored, got {out:?}");
    };
    assert_eq!(stored.http_status, Some(200));
    let w = fake.world();
    let a = w.ask(FIX_ASK);
    assert_eq!(a.state, "OPEN");
    assert_eq!(a.answer.as_deref(), Some(FIX_JSON));
    assert_eq!(w.net().status, "AWAIT_FIX");
    assert_eq!(w.net().fix, None);
    assert_eq!(fake.bills(), 0);
    assert!(fake.appends().is_empty());
    assert!(w.outbox.is_empty());
    assert_eq!(fake.writes(), [FIX_ASK_STORE_SQL]);
    assert_eq!(fake.commits(), 1);
    assert_eq!(
        parse_fix_answer_json(a.answer.as_deref().unwrap()),
        Some(FIX)
    );
}

#[test]
fn net_ask_second_fix_reply_is_2030() {
    // After a store: a different key is 2030 (not 2032), 0 writes.
    let fake = Fake::new(World::ef());
    block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    let before = fake.world();
    fake.clear_log();
    let r = block_on(fake.asks().fix_reply(&fix_req("k2")));
    assert_refused(r.clone());
    assert_ne!(r.unwrap_err().code(), 2032);
    assert_zero_writes(&fake, &before);
    assert!(fake.writes().is_empty());

    // The same key: the stored first result, no second transaction.
    fake.clear_log();
    let again = block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    assert!(matches!(again, NetFixOutcome::Stored(_)));
    assert_eq!(
        again.stored().result.as_deref(),
        Some(r#"{"fix":"stored","net_id":7,"ask_id":11}"#)
    );
    assert_eq!(fake.begins(), 0);
    assert!(fake.sqls().is_empty());

    // After a bill: a different key is 2030; the same key replays Billed.
    let fake = Fake::new(World::ef_linked());
    block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    let before = fake.world();
    fake.clear_log();
    assert_refused(block_on(fake.asks().fix_reply(&fix_req("k2"))));
    assert_zero_writes(&fake, &before);
    assert_eq!(fake.bills(), 0);
    fake.clear_log();
    let again = block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    assert!(matches!(again, NetFixOutcome::Billed(_)));
    assert_eq!(fake.begins(), 0);
}

#[test]
fn net_ask_fix_other_status_2030() {
    for (status, net_e4) in [
        ("EXTRA_BILLED", 1_500),
        ("AWAIT_PICK", -2_000),
        ("CARRIED", -2_000),
        ("SETTLED", -2_000),
        ("FULFILLED", -2_000),
        ("NET_ZERO", 0),
    ] {
        let mut w = World::with_net(status, net_e4);
        w.link(ROOT);
        w.asks.push(ask(FIX_ASK, "net_fix", NET, "Q-005"));
        let fake = Fake::new(w.clone());
        assert_refused(block_on(fake.asks().fix_reply(&fix_req("k1"))));
        assert_zero_writes(&fake, &w);
        assert!(fake.writes().is_empty(), "{status}: {:?}", fake.writes());
        assert_eq!(fake.bills(), 0, "{status}");
        assert_eq!(fake.world().net().status, status);
    }

    // A missing net is 2030 too.
    let mut w = World::ef();
    w.net = None;
    let fake = Fake::new(w.clone());
    assert_refused(block_on(fake.asks().fix_reply(&fix_req("k1"))));
    assert_zero_writes(&fake, &w);
}

#[test]
fn net_ask_fix_pd_hands_to_settle() {
    let fake = Fake::new(World::pd());
    let out = block_on(fake.asks().fix_reply(&fix_req("k1"))).unwrap();
    assert!(matches!(out, NetFixOutcome::Settled(_)), "{out:?}");
    let log = fake.log();
    let settles: Vec<&Call> = log
        .iter()
        .filter(|c| matches!(c, Call::Settle { .. }))
        .collect();
    assert_eq!(
        settles,
        [&Call::Settle {
            members: members(),
            fix: FIX
        }]
    );
    let net_fu = pos(&log, |c| is_sql(c, NET_LOCK_SQL));
    let settle = pos(&log, |c| matches!(c, Call::Settle { .. }));
    let ask_cas = pos(&log, |c| is_sql(c, FIX_ASK_ANSWER_CAS_SQL));
    let outbox = pos(&log, |c| is_sql(c, SEAM_OUTBOX_SQL));
    let finish = pos(&log, |c| is_sql(c, FAKE_FINISH));
    let first_append = pos(&log, |c| matches!(c, Call::Append(_)));
    let commit = pos(&log, |c| *c == Call::Commit);
    assert!(
        net_fu < settle && settle < ask_cas && ask_cas < outbox,
        "{log:#?}"
    );
    assert!(outbox < finish && finish < first_append && first_append < commit);
    let actions: Vec<String> = fake.appends().into_iter().map(|e| e.action).collect();
    assert_eq!(actions, ["settle.a", "settle.b"]);
    let w = fake.world();
    assert_eq!(w.net().status, "SETTLED");
    assert_eq!(w.ask(FIX_ASK).state, "ANSWERED");
    assert_eq!(fake.bills(), 0);

    for (mode, want) in [
        (SettleMode::Refused, 2030),
        (SettleMode::RateIncomplete, 2031),
    ] {
        let w = World::pd();
        let fake = Fake::new(w.clone());
        let r = block_on(
            fake.asks_with(BillMode::Line, mode, true)
                .fix_reply(&fix_req("k1")),
        );
        if want == 2030 {
            assert_refused(r);
        } else {
            assert_rate_incomplete(r);
        }
        assert_zero_writes(&fake, &w);
        assert_eq!(fake.count(FIX_ASK_ANSWER_CAS_SQL), 0);
    }
}

#[test]
fn net_ask_unparsable_reply_no_txn() {
    let fake = Fake::new(World::ef_linked());
    let asks = fake.asks();
    for text in ["152000", "abc 1", "", "100 -100", "1.5 2"] {
        // The caller's sequence: parse first, `fix_reply` only on Ok.
        match wa_parse_net_fix::parse_net_fix(text) {
            Ok(f) => {
                let req = NetFixReq {
                    fix: (f.mcx, f.prem, f.rate),
                    ..fix_req("k1")
                };
                let _ = block_on(asks.fix_reply(&req));
            }
            Err(e) => assert_eq!(e.code_num(), 2032),
        }
    }
    assert_eq!(fake.claims(), 0);
    assert_eq!(fake.begins(), 0);
    assert!(fake.sqls().is_empty());

    // The parsed reply goes through with exactly the parsed paise.
    let f = wa_parse_net_fix::parse_net_fix("1,52,000 500").unwrap();
    let req = NetFixReq {
        fix: (f.mcx, f.prem, f.rate),
        ..fix_req("k1")
    };
    assert!(block_on(asks.fix_reply(&req)).is_ok());
    assert_eq!(fake.claims(), 1);
    assert_eq!(
        fake.world().net().fix,
        Some((15_200_000, 50_000, 15_250_000))
    );
    assert_eq!(req.fix.2, Money::from_paise(15_250_000));
}

#[test]
fn net_ask_fix_fence_lost_and_seam_error() {
    let w = World::ef_linked();
    let fake = Fake::new(w.clone());
    fake.force(MSG_CLAIM_FENCE_SQL, Forced::Value(Some(99)));
    match block_on(fake.asks().fix_reply(&fix_req("k1"))) {
        Err(NetAskError::Port(e)) => assert_eq!(e.code, ErrorCode::ClaimLeaseLost),
        other => panic!("expected CLAIM_LEASE_LOST, got {other:?}"),
    }
    assert_zero_writes(&fake, &w);

    // A seam error passes through unchanged and drops the net CAS.
    let fake = Fake::new(w.clone());
    let r = block_on(
        fake.asks_with(BillMode::Fail, SettleMode::Settled, true)
            .fix_reply(&fix_req("k1")),
    );
    match r {
        Err(NetAskError::Port(e)) => {
            assert_eq!(e.code, ErrorCode::Busy);
            assert_eq!(e.detail, "bill: invoice superseded twice");
        }
        other => panic!("expected the seam's BUSY, got {other:?}"),
    }
    assert_zero_writes(&fake, &w);
}
