//! txn2 §4: the net `carry_settle` pick (Req 13; criteria 11-15).

use toolaah_delivery::net_ask::{
    ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, MSG_CLAIM_FENCE_SQL, NET_FIX_ASK_INSERT_SQL,
    NET_FIX_ASK_OUTBOX_SQL, NetAskError, NetPickKind, P_REM_SQL, PICK_ASK_ANSWER_CAS_SQL,
    PICK_NET_CAS_SQL, PickChannel, TRADE_LOCK_SQL,
};
use toolaah_ports::ErrorCode;

use crate::*;

#[test]
fn net_ask_price_diff_precheck_2031() {
    let w = World::sp();
    let fake = Fake::new(w.clone());
    let asks = fake.asks_with(BillMode::Line, SettleMode::Settled, false);
    let r = block_on(asks.pick(&pick_req("p1", NetPickKind::PriceDiff, PickChannel::Wa)));
    assert_rate_incomplete(r);
    assert_zero_writes(&fake, &w);
    assert!(fake.writes().is_empty(), "{:?}", fake.writes());
    assert!(fake.log().contains(&Call::Rates(2)));
    assert_eq!(fake.world().net().status, "AWAIT_PICK");
    assert_eq!(fake.count(PICK_NET_CAS_SQL), 0);
}

#[test]
fn net_ask_pick_carry() {
    let mut w = World::sp();
    w.net.as_mut().unwrap().credits = 1_000;
    let fake = Fake::new(w);
    let stored = block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::Carry, PickChannel::Wa)),
    )
    .unwrap();
    assert_eq!(
        stored.result.as_deref(),
        Some(r#"{"pick":"carry","net_id":7,"ask_id":12}"#)
    );
    let log = fake.log();
    let net_cas = pos(&log, |c| is_sql(c, PICK_NET_CAS_SQL));
    let ask_cas = pos(&log, |c| is_sql(c, PICK_ASK_ANSWER_CAS_SQL));
    let first_append = pos(&log, |c| matches!(c, Call::Append(_)));
    let commit = pos(&log, |c| *c == Call::Commit);
    assert!(net_cas < ask_cas && ask_cas < first_append && first_append < commit);
    assert_eq!(
        fake.writes(),
        [PICK_NET_CAS_SQL, PICK_ASK_ANSWER_CAS_SQL],
        "no series statement, no ask INSERT"
    );
    assert_eq!(fake.count(ASK_SERIES_UPSERT_SQL), 0);
    assert_eq!(fake.count(ASK_SERIES_LOCK_SQL), 0);
    assert_eq!(fake.count(NET_FIX_ASK_INSERT_SQL), 0);

    let appends = fake.appends();
    assert_eq!(appends.len(), 2);
    assert_eq!(appends[0].object_id, T1.to_string());
    assert_eq!(appends[1].object_id, T2.to_string());
    for e in &appends {
        assert_eq!(
            e.after.as_deref(),
            Some(
                r#"{"kind":"SHORT_CARRY_FWD","net_id":7,"inv_no":"-","petis_combined":4,"net_e4":-2000,"net_short_e4":1000}"#
            )
        );
    }
    let w = fake.world();
    assert_eq!(w.net().status, "CARRIED");
    assert_eq!(w.ask(PICK_ASK).state, "ANSWERED");
    assert_eq!(
        w.ask(PICK_ASK).answer.as_deref(),
        Some(r#"{"pick":"carry"}"#)
    );
    assert!(w.outbox.is_empty());
    assert_eq!(w.asks.len(), 1);
}

#[test]
fn net_ask_pick_carry_linked_inv_no() {
    let mut w = World::sp();
    w.link(ROOT);
    let fake = Fake::new(w);
    block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::Carry, PickChannel::Ui)),
    )
    .unwrap();
    for e in fake.appends() {
        assert!(
            e.after
                .as_deref()
                .unwrap()
                .contains(r#""inv_no":"INV/25-26/0042","#),
            "{:?}",
            e.after
        );
        assert!(
            e.after
                .as_deref()
                .unwrap()
                .contains(r#""net_short_e4":2000}"#)
        );
    }
    // UI arm: no fence.
    assert_eq!(fake.count(MSG_CLAIM_FENCE_SQL), 0);
}

#[test]
fn net_ask_pick_price_diff_opens_net_fix() {
    let fake = Fake::new(World::sp());
    let stored = block_on(fake.asks().pick(&pick_req(
        "p1",
        NetPickKind::PriceDiff,
        PickChannel::Wa,
    )))
    .unwrap();
    assert_eq!(
        stored.result.as_deref(),
        Some(r#"{"pick":"price_diff","net_id":7,"ask_id":12}"#)
    );
    let log = fake.log();
    let rates = pos(&log, |c| matches!(c, Call::Rates(_)));
    let net_cas = pos(&log, |c| is_sql(c, PICK_NET_CAS_SQL));
    let series = pos(&log, |c| is_sql(c, ASK_SERIES_LOCK_SQL));
    let ask_cas = pos(&log, |c| is_sql(c, PICK_ASK_ANSWER_CAS_SQL));
    let insert = pos(&log, |c| is_sql(c, NET_FIX_ASK_INSERT_SQL));
    let outbox = pos(&log, |c| is_sql(c, NET_FIX_ASK_OUTBOX_SQL));
    let finish = pos(&log, |c| is_sql(c, FAKE_FINISH));
    let commit = pos(&log, |c| *c == Call::Commit);
    assert!(
        rates < net_cas && net_cas < series && series < ask_cas,
        "{log:#?}"
    );
    assert!(ask_cas < insert && insert < outbox && outbox < finish && finish < commit);
    assert!(fake.appends().is_empty(), "price diff writes no event");
    assert_eq!(fake.count(NET_FIX_ASK_INSERT_SQL), 1);
    assert_eq!(fake.count(NET_FIX_ASK_OUTBOX_SQL), 1);

    let w = fake.world();
    assert_eq!(w.net().status, "PRICE_DIFF_AWAIT_FIX");
    assert_eq!(w.ask(PICK_ASK).state, "ANSWERED");
    let new = w.asks.iter().find(|a| a.kind == "net_fix").unwrap();
    assert_eq!(
        (new.net_id, new.state, new.q_no.as_str()),
        (NET, "OPEN", "Q-009")
    );
    assert_eq!(w.next_no, 10);
    // The M22 text equals net_fix_ask_text("Q-009", p_rem, petis, "kg", false).
    assert_eq!(
        w.outbox,
        [format!(
            "wa_reply|{JID}|Q-009 Net short 0.2 kg, 4 peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\"."
        )]
    );
    // The outbox SQL builds the same words in SQL.
    assert!(NET_FIX_ASK_OUTBOX_SQL.contains(" Net short "));
    assert!(
        NET_FIX_ASK_OUTBOX_SQL.contains(
            " peti. Reply to this message with MCX and premium, e.g. \\\"1,52,000 500\\\".'"
        ) || NET_FIX_ASK_OUTBOX_SQL
            .contains(" peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\".'")
    );
}

#[test]
fn net_ask_pick_net_fix_insert_zero_rows_500() {
    let w = World::sp();
    let fake = Fake::new(w.clone());
    fake.force(NET_FIX_ASK_INSERT_SQL, Forced::Rows(0));
    let r = block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::PriceDiff, PickChannel::Wa)),
    );
    match r {
        Err(e @ NetAskError::Port(_)) => {
            let NetAskError::Port(ref inner) = e else {
                unreachable!()
            };
            assert_eq!(inner.code, ErrorCode::Internal);
            assert_eq!(e.code(), 9001);
            assert_eq!(e.name(), "INTERNAL");
            assert!(inner.detail.starts_with("alert:"), "{}", inner.detail);
        }
        other => panic!("expected INTERNAL alert, got {other:?}"),
    }
    assert_zero_writes(&fake, &w);
    let after = fake.world();
    assert_eq!(after.net().status, "AWAIT_PICK");
    assert_eq!(after.ask(PICK_ASK).state, "OPEN");
    assert!(after.outbox.is_empty());
    assert_eq!(fake.count(NET_FIX_ASK_OUTBOX_SQL), 0);
}

#[test]
fn net_ask_pick_stale_2030() {
    // Not SP.
    for status in ["CARRIED", "PRICE_DIFF_AWAIT_FIX", "FULFILLED"] {
        for kind in [NetPickKind::Carry, NetPickKind::PriceDiff] {
            let mut w = World::sp();
            w.net.as_mut().unwrap().status = status;
            let fake = Fake::new(w.clone());
            assert_refused(block_on(fake.asks().pick(&pick_req(
                "p1",
                kind,
                PickChannel::Wa,
            ))));
            assert_zero_writes(&fake, &w);
        }
    }
    // The `carry_settle` ask already ANSWERED.
    for kind in [NetPickKind::Carry, NetPickKind::PriceDiff] {
        let mut w = World::sp();
        w.asks[0].state = "ANSWERED";
        let fake = Fake::new(w.clone());
        assert_refused(block_on(fake.asks().pick(&pick_req(
            "p1",
            kind,
            PickChannel::Ui,
        ))));
        assert_zero_writes(&fake, &w);
        assert_eq!(fake.count(PICK_ASK_ANSWER_CAS_SQL), 1);
        assert_eq!(fake.count(NET_FIX_ASK_INSERT_SQL), 0);
    }
    // A missing net.
    let mut w = World::sp();
    w.net = None;
    let fake = Fake::new(w.clone());
    assert_refused(block_on(fake.asks().pick(&pick_req(
        "p1",
        NetPickKind::Carry,
        PickChannel::Wa,
    ))));
    assert_zero_writes(&fake, &w);

    // The same key replays the stored 200 with no transaction; another key is 2030.
    let fake = Fake::new(World::sp());
    let first = block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::Carry, PickChannel::Wa)),
    )
    .unwrap();
    fake.clear_log();
    let again = block_on(fake.asks().pick(&pick_req(
        "p1",
        NetPickKind::PriceDiff,
        PickChannel::Wa,
    )))
    .unwrap();
    assert_eq!(again, first);
    assert_eq!(fake.begins(), 0);
    let before = fake.world();
    assert_refused(block_on(fake.asks().pick(&pick_req(
        "p2",
        NetPickKind::Carry,
        PickChannel::Wa,
    ))));
    assert_zero_writes(&fake, &before);
}

#[test]
fn net_ask_pick_p_rem_zero_is_500_alert() {
    let w = World::sp();
    let fake = Fake::new(w.clone());
    fake.force(P_REM_SQL, Forced::Value(Some(0)));
    match block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::Carry, PickChannel::Wa)),
    ) {
        Err(NetAskError::Port(e)) => {
            assert_eq!(e.code, ErrorCode::Internal);
            assert!(e.detail.starts_with("alert:"));
        }
        other => panic!("expected INTERNAL alert, got {other:?}"),
    }
    assert_zero_writes(&fake, &w);
}

#[test]
fn net_ask_pick_no_net_lock_before_cas() {
    let fake = Fake::new(World::sp());
    block_on(
        fake.asks()
            .pick(&pick_req("p1", NetPickKind::Carry, PickChannel::Wa)),
    )
    .unwrap();
    let sqls = fake.sqls();
    assert!(
        !sqls
            .iter()
            .any(|s| s.contains("FROM delivery_net WHERE id = $1 FOR UPDATE")),
        "the pick's CAS takes the net row lock"
    );
    assert_eq!(fake.count(TRADE_LOCK_SQL), 1);
}
