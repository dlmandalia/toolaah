//! Req 14.2, 14.3, 14.5-14.8: the settle and carry picks in the txn.md §2 order, the NFR-17 replay,
//! double settle, carry then a later short, and a zero-diff settle.

use toolaah_delivery::carry_settle_ask::{
    ASK_ANSWER_CAS_SQL, ASK_OPEN_READ_SQL, CARRY_UI_PATH, CARRY_WA_PATH, MSG_CLAIM_FENCE_SQL,
    NOTE_OUTBOX_SQL, PENDING_READ_SQL, PickChannel, SETTLE_UI_PATH, SETTLE_WA_PATH,
    SqlCarrySettleAskHook, TRADE_LOCK_SQL,
};
use toolaah_delivery::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};
use toolaah_delivery::extra_short::closed_short_stamp::SETTLE_CLOSED_SHORT_STAMP_SQL;
use toolaah_ports::{Param, Source, WriteCtx};
use toolaah_types::{AskId, IssuerId, Qty, Version};

use crate::{
    AT, Call, FAKE_APPEND, FAKE_FINISH, FAKE_NOTE, FAKE_NOTE_NUMBER, FAKE_SERIES, Fake, JID,
    NoteMode, PENDING, T1, World, block_on, client, rates, req, req_for, slot_path, stored_200,
};

const SETTLE_BODY: &str = r#"{"pick":"settle","trade_id":42,"ask_id":1}"#;
const CARRY_BODY: &str = r#"{"pick":"carry","trade_id":42,"ask_id":1}"#;

fn settle(fake: &Fake, mode: NoteMode, key: &str, ch: PickChannel) {
    let out = block_on(fake.picks(mode).settle(&req(key, ch), &rates(), &client())).unwrap();
    assert_eq!(out, stored_200(SETTLE_BODY));
}

#[test]
fn carry_settle_ask_settle_wa_exact_sequence() {
    let fake = Fake::new(World::with_open_ask());
    settle(&fake, NoteMode::Issued, "k1", PickChannel::Wa);
    let sqls = fake.sqls();
    assert_eq!(
        sqls,
        vec![
            MSG_CLAIM_FENCE_SQL,
            TRADE_LOCK_SQL,
            ASK_OPEN_READ_SQL,
            PENDING_READ_SQL,
            SETTLE_CLOSED_SHORT_STAMP_SQL,
            FAKE_SERIES,
            FAKE_NOTE,
            FAKE_NOTE_NUMBER,
            ASK_ANSWER_CAS_SQL,
            FAKE_FINISH,
            NOTE_OUTBOX_SQL,
            FAKE_APPEND,
            FAKE_APPEND,
        ]
    );
    assert_eq!(slot_path(&fake), SETTLE_WA_PATH.to_vec());
    let log = fake.log();
    assert_eq!(
        log.first(),
        Some(&Call::Claim("k1".into())),
        "claim before BEGIN"
    );
    assert_eq!(log.get(1), Some(&Call::Begin));
    assert_eq!(log.last(), Some(&Call::Commit));
    let before_commit = &log[log.len() - 2];
    assert!(
        matches!(before_commit, Call::Sql(s, _) if *s == FAKE_APPEND),
        "Ledger::append is the last call before COMMIT"
    );
    // Step params: fence on the key, ask read binds the trade id as text, stamp gets pending.
    assert!(log.contains(&Call::Sql(
        MSG_CLAIM_FENCE_SQL,
        vec![Param::Text("k1".into())]
    )));
    assert!(log.contains(&Call::Sql(
        ASK_OPEN_READ_SQL,
        vec![Param::I64(1), Param::Text("42".into())]
    )));
    assert!(log.contains(&Call::Sql(
        SETTLE_CLOSED_SHORT_STAMP_SQL,
        vec![Param::I64(42), Param::I64(PENDING)]
    )));
    assert!(log.contains(&Call::Sql(
        ASK_ANSWER_CAS_SQL,
        vec![
            Param::I64(1),
            Param::Text(r#"{"pick":"settle"}"#.into()),
            Param::Text("919800000002".into()),
        ]
    )));
    assert!(log.contains(&Call::Note {
        stamped: true,
        pending: PENDING
    }));
    // SHORT_PRICE_DIFF first, then the note's events.
    let appends = fake.appends();
    assert_eq!(appends.len(), 2);
    assert_eq!(appends[0].action, "extra_short_settlement");
    assert_eq!(
        appends[0].after.as_deref(),
        Some(
            r#"{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":2000,"sign_rule":"client_pays"}"#
        )
    );
    assert_eq!(appends[0].object_id, "42");
    assert_eq!(
        appends[0].version,
        Version::new(2),
        "the stamp bumped the trade version"
    );
    assert_eq!(appends[0].at, AT);
    assert_eq!(appends[0].source, Source::Wa);
    assert_eq!(appends[0].msg_id.as_deref(), Some("wamid.k1"));
    assert_eq!(appends[1].action, "note.issue");
    let w = fake.world();
    assert!(w.stamped);
    assert_eq!(w.notes, 1);
    assert_eq!(w.asks[0].state, "ANSWERED");
    assert_eq!(w.outbox.len(), 1, "the note's outbox row");
    assert_eq!(w.done.get("k1").map(String::as_str), Some(SETTLE_BODY));
}

#[test]
fn carry_settle_ask_settle_ui_exact_sequence() {
    let fake = Fake::new(World::with_open_ask());
    settle(&fake, NoteMode::Issued, "u1", PickChannel::Ui);
    let sqls = fake.sqls();
    assert!(
        !sqls.contains(&MSG_CLAIM_FENCE_SQL),
        "the UI pick drops step 0"
    );
    assert_eq!(sqls.first(), Some(&TRADE_LOCK_SQL));
    assert_eq!(slot_path(&fake), SETTLE_UI_PATH.to_vec());
    assert_eq!(fake.log().first(), Some(&Call::Claim("u1".into())));
    assert_eq!(fake.commits(), 1);
    assert_eq!(fake.appends()[0].source, Source::Ui);
}

#[test]
fn carry_settle_ask_carry_wa_sequence_no_stamp_no_note() {
    let fake = Fake::new(World::with_open_ask());
    let out = block_on(
        fake.picks(NoteMode::Issued)
            .carry(&req("c1", PickChannel::Wa)),
    )
    .unwrap();
    assert_eq!(out, stored_200(CARRY_BODY));
    assert_eq!(
        fake.sqls(),
        vec![
            MSG_CLAIM_FENCE_SQL,
            TRADE_LOCK_SQL,
            ASK_OPEN_READ_SQL,
            PENDING_READ_SQL,
            ASK_ANSWER_CAS_SQL,
            FAKE_FINISH,
            FAKE_APPEND,
        ]
    );
    assert_eq!(slot_path(&fake), CARRY_WA_PATH.to_vec());
    assert_eq!(fake.note_calls(), 0, "carry issues no note");
    let appends = fake.appends();
    assert_eq!(appends.len(), 1);
    assert_eq!(
        appends[0].after.as_deref(),
        Some(r#"{"kind":"SHORT_CARRY_FWD","short_qty_e4":2000}"#)
    );
    assert_eq!(
        appends[0].version,
        Version::new(1),
        "carry leaves the trade version"
    );
    let w = fake.world();
    assert!(!w.stamped, "carry never stamps");
    assert_eq!(w.pending, PENDING, "carry keeps the short pending");
    assert_eq!(w.asks[0].state, "ANSWERED");
    assert_eq!(w.asks[0].answer.as_deref(), Some(r#"{"pick":"carry"}"#));
    assert_eq!(fake.log().last(), Some(&Call::Commit));
}

#[test]
fn carry_settle_ask_carry_ui_sequence() {
    let fake = Fake::new(World::with_open_ask());
    block_on(
        fake.picks(NoteMode::Issued)
            .carry(&req("c1", PickChannel::Ui)),
    )
    .unwrap();
    assert!(!fake.sqls().contains(&MSG_CLAIM_FENCE_SQL));
    assert!(!fake.sqls().contains(&SETTLE_CLOSED_SHORT_STAMP_SQL));
    assert_eq!(slot_path(&fake), CARRY_UI_PATH.to_vec());
}

#[test]
fn carry_settle_ask_claim_done_replays_stored_200_without_tx() {
    let mut w = World::with_open_ask();
    w.done.insert("k1".into(), SETTLE_BODY.into());
    w.asks[0].state = "ANSWERED";
    let fake = Fake::new(w.clone());
    let out = block_on(fake.picks(NoteMode::Issued).settle(
        &req("k1", PickChannel::Wa),
        &rates(),
        &client(),
    ))
    .unwrap();
    assert_eq!(out, stored_200(SETTLE_BODY), "NFR-17 200, never 2030");
    assert_eq!(fake.begins(), 0, "no Db::tx on a replay");
    assert_eq!(fake.log(), vec![Call::Claim("k1".into())]);
    assert_eq!(fake.world(), w);
    let out = block_on(
        fake.picks(NoteMode::Issued)
            .carry(&req("k1", PickChannel::Ui)),
    )
    .unwrap();
    assert_eq!(out, stored_200(SETTLE_BODY));
    assert_eq!(fake.begins(), 0);
}

#[test]
fn carry_settle_ask_double_settle_one_note_one_event() {
    let fake = Fake::new(World::with_open_ask());
    settle(&fake, NoteMode::Issued, "k1", PickChannel::Wa);
    // Same key again: the stored 200.
    settle(&fake, NoteMode::Issued, "k1", PickChannel::Wa);
    assert_eq!(fake.note_calls(), 1, "exactly one ShortSettleNote::issue");
    let price_diffs = fake
        .appends()
        .into_iter()
        .filter(|e| {
            e.after
                .as_deref()
                .is_some_and(|a| a.contains("SHORT_PRICE_DIFF"))
        })
        .count();
    assert_eq!(price_diffs, 1, "exactly one SHORT_PRICE_DIFF append");
    let w = fake.world();
    assert_eq!(w.notes, 1);
    assert_eq!(
        w.events
            .iter()
            .filter(|(_, a)| a.contains("SHORT_PRICE_DIFF"))
            .count(),
        1
    );
}

#[test]
fn carry_settle_ask_carry_then_later_short_opens_second_ask_and_event() {
    let fake = Fake::new(World::with_open_ask());
    block_on(
        fake.picks(NoteMode::Issued)
            .carry(&req("c1", PickChannel::Wa)),
    )
    .unwrap();
    // A later final short on the same trade opens a new ask (the first one is ANSWERED).
    let hook = SqlCarrySettleAskHook::new(JID, IssuerId::new(3));
    let mut tx = fake.tx_box();
    let opened = block_on(hook.open_ask(
        &mut tx,
        &WriteCtx::new(Source::System, "system"),
        T1,
        Qty::from_e4(PENDING),
    ))
    .unwrap();
    assert_eq!(opened, AskOpen::Opened);
    block_on(tx.commit()).unwrap();
    let w = fake.world();
    assert_eq!(w.asks.len(), 2);
    assert_eq!(w.asks[1].state, "OPEN");
    assert_eq!(w.asks[1].q_no, "Q-002");
    let out = block_on(fake.picks(NoteMode::Issued).carry(&req_for(
        "c2",
        PickChannel::Wa,
        AskId::new(2),
    )))
    .unwrap();
    assert_eq!(
        out,
        stored_200(r#"{"pick":"carry","trade_id":42,"ask_id":2}"#)
    );
    let w = fake.world();
    let carries: Vec<_> = w
        .events
        .iter()
        .filter(|(_, a)| a.contains("SHORT_CARRY_FWD"))
        .collect();
    assert_eq!(carries.len(), 2, "a second carry appends a second event");
    assert!(w.asks.iter().all(|a| a.state == "ANSWERED"));
}

#[test]
fn carry_settle_ask_zero_diff_still_stamps_cas_and_appends() {
    let fake = Fake::new(World::with_open_ask());
    settle(&fake, NoteMode::ZeroDiff, "z1", PickChannel::Ui);
    let sqls = fake.sqls();
    assert!(sqls.contains(&SETTLE_CLOSED_SHORT_STAMP_SQL));
    assert!(sqls.contains(&ASK_ANSWER_CAS_SQL));
    assert!(!sqls.contains(&FAKE_NOTE), "no note on a zero diff");
    assert!(!sqls.contains(&NOTE_OUTBOX_SQL));
    let appends = fake.appends();
    assert_eq!(appends.len(), 1);
    assert_eq!(
        appends[0].after.as_deref(),
        Some(
            r#"{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":2000,"sign_rule":"deliverer_pays"}"#
        )
    );
    let w = fake.world();
    assert!(w.stamped);
    assert_eq!(w.notes, 0);
    assert_eq!(w.asks[0].state, "ANSWERED");
    assert_eq!(fake.commits(), 1);
}
