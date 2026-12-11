//! Req 14.1: `SqlCarrySettleAskHook` locks the ASK series, inserts the OPEN ask and posts the M22
//! row only when it inserted one (txn.md §3). It never stamps and never commits.

use toolaah_delivery::carry_settle_ask::{
    ASK_INSERT_SQL, ASK_OPEN_EXISTS_SQL, ASK_OPEN_PATH, ASK_OUTBOX_SQL, ASK_SERIES_BUMP_SQL,
    ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, SqlCarrySettleAskHook, format_q_no,
};
use toolaah_delivery::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};
use toolaah_delivery::extra_short::closed_short_stamp::SETTLE_CLOSED_SHORT_STAMP_SQL;
use toolaah_ports::{ErrorCode, Param, Source, WriteCtx};
use toolaah_types::{IssuerId, Qty, TradeId};

use crate::{Call, Fake, Forced, JID, T1, World, block_on, slot_path};

const ISSUER: IssuerId = IssuerId::new(3);

fn hook() -> SqlCarrySettleAskHook {
    SqlCarrySettleAskHook::new(JID, ISSUER)
}

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Wa, "919800000001")
}

/// A trade with no ask yet and no ASK series row.
fn empty() -> World {
    World {
        trade_version: 1,
        pending: 2_000,
        attempt_id: 1,
        ..World::default()
    }
}

fn open(fake: &Fake, trade: TradeId, qty: i64) -> AskOpen {
    let mut tx = fake.tx_box();
    let out = block_on(hook().open_ask(&mut tx, &ctx(), trade, Qty::from_e4(qty))).unwrap();
    block_on(tx.commit()).unwrap();
    out
}

#[test]
fn carry_settle_ask_hook_opened_series_ask_outbox_order() {
    let fake = Fake::new(empty());
    let mut tx = fake.tx_box();
    let out = block_on(hook().open_ask(&mut tx, &ctx(), T1, Qty::from_e4(2_000))).unwrap();
    assert_eq!(out, AskOpen::Opened);
    let q = Param::Text("Q-001".into());
    let jid = Param::Text(JID.into());
    let issuer = Param::I64(ISSUER.get());
    assert_eq!(
        fake.log(),
        vec![
            Call::Begin,
            Call::Sql(ASK_SERIES_UPSERT_SQL, vec![issuer.clone()]),
            Call::Sql(ASK_SERIES_LOCK_SQL, vec![issuer.clone()]),
            Call::Sql(ASK_OPEN_EXISTS_SQL, vec![Param::Text("42".into())]),
            Call::Sql(ASK_SERIES_BUMP_SQL, vec![issuer]),
            Call::Sql(
                ASK_INSERT_SQL,
                vec![q.clone(), jid.clone(), Param::I64(42), Param::I64(2_000)]
            ),
            Call::Sql(
                ASK_OUTBOX_SQL,
                vec![jid, q, Param::I64(42), Param::I64(2_000)]
            ),
        ]
    );
    assert_eq!(slot_path(&fake), ASK_OPEN_PATH[1..].to_vec());
    assert_eq!(
        ASK_OPEN_PATH[0].0, "trade",
        "the caller holds the trade lock"
    );
    drop(tx);
    assert_eq!(fake.commits(), 0, "the hook never commits");
    assert_eq!(
        fake.world(),
        empty(),
        "nothing is kept without the caller's commit"
    );
}

#[test]
fn carry_settle_ask_hook_opened_writes_one_outbox_row() {
    let fake = Fake::new(empty());
    assert_eq!(open(&fake, T1, 2_000), AskOpen::Opened);
    let w = fake.world();
    assert_eq!(w.asks.len(), 1);
    assert_eq!(w.asks[0].state, "OPEN");
    assert_eq!(w.asks[0].q_no, "Q-001");
    assert_eq!(w.asks[0].short_qty_e4, 2_000);
    assert_eq!(w.outbox.len(), 1);
    assert_eq!(w.next_no, 2, "the series moves on by one");
}

#[test]
fn carry_settle_ask_hook_already_open_writes_no_outbox_and_no_bump() {
    let fake = Fake::new(empty());
    assert_eq!(open(&fake, T1, 2_000), AskOpen::Opened);
    fake.clear_log();
    assert_eq!(open(&fake, T1, 2_000), AskOpen::AlreadyOpen);
    let sqls = fake.sqls();
    assert!(!sqls.contains(&ASK_INSERT_SQL));
    assert!(!sqls.contains(&ASK_OUTBOX_SQL));
    assert!(!sqls.contains(&ASK_SERIES_BUMP_SQL));
    let w = fake.world();
    assert_eq!(w.asks.len(), 1, "one OPEN ask per trade");
    assert_eq!(w.outbox.len(), 1, "no second M22 post");
    assert_eq!(w.next_no, 2, "no series bump when the ask is already open");
}

#[test]
fn carry_settle_ask_hook_insert_conflict_is_already_open_with_no_outbox() {
    let fake = Fake::new(empty());
    fake.force(ASK_INSERT_SQL, Forced::Rows(0));
    assert_eq!(open(&fake, T1, 2_000), AskOpen::AlreadyOpen);
    assert!(!fake.sqls().contains(&ASK_OUTBOX_SQL));
}

#[test]
fn carry_settle_ask_hook_never_stamps_never_commits() {
    let fake = Fake::new(empty());
    let mut tx = fake.tx_box();
    block_on(hook().open_ask(&mut tx, &ctx(), T1, Qty::from_e4(2_000))).unwrap();
    assert!(!fake.sqls().contains(&SETTLE_CLOSED_SHORT_STAMP_SQL));
    assert_eq!(fake.commits(), 0);
    assert!(fake.appends().is_empty(), "no event from the hook");
    assert_eq!(fake.note_calls(), 0, "no note from the hook");
}

#[test]
fn carry_settle_ask_hook_consecutive_q_no_across_trades() {
    let fake = Fake::new(empty());
    assert_eq!(open(&fake, TradeId::new(1), 1_000), AskOpen::Opened);
    assert_eq!(open(&fake, TradeId::new(2), 1_000), AskOpen::Opened);
    let q: Vec<String> = fake.world().asks.into_iter().map(|a| a.q_no).collect();
    assert_eq!(q, vec!["Q-001", "Q-002"]);
}

#[test]
fn carry_settle_ask_hook_non_positive_qty_runs_nothing() {
    let fake = Fake::new(empty());
    let mut tx = fake.tx_box();
    let e = block_on(hook().open_ask(&mut tx, &ctx(), T1, Qty::from_e4(0))).unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(fake.sqls().is_empty());
}

#[test]
fn carry_settle_ask_q_no_format() {
    assert_eq!(format_q_no(1), "Q-001");
    assert_eq!(format_q_no(12), "Q-012");
    assert_eq!(format_q_no(999), "Q-999");
    assert_eq!(format_q_no(1234), "Q-1234");
}
