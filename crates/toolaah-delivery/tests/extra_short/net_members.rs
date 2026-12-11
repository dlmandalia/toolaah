//! CR-060: a delivery-net member (FR-163) gets no per-trade FR-56 ask, the U2.64 net settle stamps
//! each member with `resid_e4 - Σcredit_e4`, and `extra_short` branches on the shared FR-56
//! predicate (12-delta-v061-data.md §0, §1; -txn.md §3 step 9; -txn2.md §5 step 4). Each test name
//! starts with its case letter from the CR-060 spec, Requirement 7 (a)-(i).

use std::sync::Arc;

use toolaah_delivery::extra_short::carry_settle_ask_hook::AskOpen;
use toolaah_delivery::extra_short::net_member::{NET_MEMBER_EXISTS_SQL, is_net_member};
use toolaah_delivery::extra_short::net_settle_stamp::{
    NET_MEMBERS_STAMP_SQL, stamp_net_members_closed_short,
};
use toolaah_delivery::extra_short::{ExtraShort, Settlement, TradeRow, is_fr56_final_short};
use toolaah_ports::{Db, ErrorCode, Param, Side, Tx};
use toolaah_types::{Qty, TradeId};

use crate::{
    Fake, MockAskHook, MockDb, MockStore, MockTx, QTY_7, R2, T1, V1, block_on, ctx, err, kg, rates,
    trade,
};

/// 0.2 kg short of the 7 kg trade on a 6.8 kg final delivery.
const SHORT: Qty = Qty::from_e4(2_000);
const NET: i64 = 42;
const OTHER_NET: i64 = 43;

fn member_read() -> (&'static str, Vec<Param>) {
    (NET_MEMBER_EXISTS_SQL, vec![Param::I64(T1.get())])
}

/// A mocked `ExtraShort` on `trade(side)` whose single transaction is `tx`.
fn mock_core(side: Side, tx: MockTx, hook: MockAskHook) -> ExtraShort<MockStore> {
    let mut db = MockDb::new();
    let mut store = MockStore::new();
    db.expect_tx()
        .times(1)
        .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
    store
        .expect_lock_trade()
        .times(1)
        .return_once(move |_, _| Ok(Some(trade(side))));
    store
        .expect_extra_rates()
        .returning(|_, _| Ok(rates(Some(R2))));
    store.expect_save().returning(|_, _, _| Ok(()));
    ExtraShort::new(store, Arc::new(db), Arc::new(hook))
}

/// (a) A member's final short reads membership once, opens no ask, commits once and returns `Ok(())`;
/// nothing is written.
#[test]
fn a_member_final_short_opens_no_ask_and_commits() {
    for side in [Side::Buy, Side::Sell] {
        let mut tx = MockTx::new();
        tx.expect_fetch_i64()
            .withf(|sql, params| sql == NET_MEMBER_EXISTS_SQL && params == [Param::I64(T1.get())])
            .times(1)
            .returning(|_, _| Ok(Some(1)));
        tx.expect_execute().times(0);
        tx.expect_commit().times(1).returning(|| Ok(()));
        let mut hook = MockAskHook::new();
        hook.expect_open_ask().times(0);
        let core = mock_core(side, tx, hook);
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );

        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.add_net_member(NET, T1, SHORT.e4());
        let before = fake.committed();
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
        assert_eq!(fake.fetched(), vec![member_read()], "{side:?}");
        assert!(fake.ask_calls().is_empty(), "{side:?}");
        assert!(fake.asks().is_empty(), "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");
        assert_eq!(fake.committed(), before, "{side:?}");
    }
}

/// (a) Membership in a net of any status counts, and a second final short still opens nothing.
#[test]
fn a_member_of_any_net_never_gets_an_ask() {
    let fake = Fake::with_trade(trade(Side::Sell), rates(Some(R2)));
    fake.add_net_member(OTHER_NET, T1, 0);
    for _ in 0..2 {
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(())
        );
    }
    assert!(fake.ask_calls().is_empty());
    assert!(fake.asks().is_empty());
}

/// (b) A non-member's final short, sell and buy, opens exactly the v053 ask after one membership
/// read, even when another trade is a member.
#[test]
fn b_non_member_final_short_opens_the_v053_ask() {
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        let t2 = TradeId::new(2);
        fake.add_trade(TradeRow {
            id: t2,
            ..trade(side)
        });
        fake.add_net_member(NET, t2, SHORT.e4());
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
        assert_eq!(fake.fetched(), vec![member_read()], "{side:?}");
        assert_eq!(fake.ask_calls(), vec![(T1, SHORT)], "{side:?}");
        assert_eq!(fake.asks(), vec![(T1, SHORT)], "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
        assert_eq!(fake.version(T1), V1, "{side:?}");

        let mut tx = MockTx::new();
        tx.expect_fetch_i64()
            .withf(|sql, params| sql == NET_MEMBER_EXISTS_SQL && params == [Param::I64(T1.get())])
            .times(1)
            .returning(|_, _| Ok(None));
        tx.expect_execute().never();
        tx.expect_commit().times(1).returning(|| Ok(()));
        let mut hook = MockAskHook::new();
        hook.expect_open_ask()
            .withf(|_, _, id, qty| *id == T1 && *qty == SHORT)
            .times(1)
            .returning(|_, _, _, _| Ok(AskOpen::Opened));
        let core = mock_core(side, tx, hook);
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
    }
}

/// (c) FR-55 extra, exact and short-not-final make no membership read, member or not, and behave as
/// before: the extra bills, the others write nothing.
#[test]
fn c_other_paths_make_no_membership_read() {
    let cases = [
        (72_000, true),
        (72_000, false),
        (70_000, true),
        (70_000, false),
        (68_000, false),
    ];
    for side in [Side::Buy, Side::Sell] {
        for (delivered, is_final) in cases {
            for member in [false, true] {
                let fake = Fake::with_trade(trade(side), rates(Some(R2)));
                if member {
                    fake.add_net_member(NET, T1, SHORT.e4());
                }
                assert_eq!(
                    block_on(fake.core().extra_short(&ctx(), T1, kg(delivered), is_final)),
                    Ok(()),
                    "{side:?} {delivered} {is_final} {member}"
                );
                assert!(
                    fake.fetched().is_empty(),
                    "{side:?} {delivered} {is_final} {member}"
                );
                assert!(
                    fake.ask_calls().is_empty(),
                    "{side:?} {delivered} {is_final} {member}"
                );
                let saved = fake.saved();
                if delivered > 70_000 {
                    assert!(
                        matches!(saved.as_slice(), [Settlement::Extra(b)] if b.trade_id == T1),
                        "{side:?} {delivered} {is_final} {member}: {saved:?}"
                    );
                } else {
                    assert!(saved.is_empty(), "{side:?} {delivered} {is_final} {member}");
                }
            }

            let mut tx = MockTx::new();
            tx.expect_fetch_i64().never();
            tx.expect_execute().never();
            tx.expect_commit().returning(|| Ok(()));
            let mut hook = MockAskHook::new();
            hook.expect_open_ask().never();
            let core = mock_core(side, tx, hook);
            assert_eq!(
                block_on(core.extra_short(&ctx(), T1, kg(delivered), is_final)),
                Ok(()),
                "{side:?} {delivered} {is_final}"
            );
        }
    }
}

/// (c) Validation and unknown-trade failures stop before any membership read.
#[test]
fn c_failures_make_no_membership_read() {
    let fake = Fake::with_trade(
        TradeRow {
            void: true,
            ..trade(Side::Buy)
        },
        rates(Some(R2)),
    );
    fake.add_net_member(NET, T1, SHORT.e4());
    assert!(block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).is_err());
    assert!(block_on(fake.core().extra_short(&ctx(), T1, kg(0), true)).is_err());
    assert!(
        block_on(
            fake.core()
                .extra_short(&ctx(), TradeId::new(9), kg(68_000), true)
        )
        .is_err()
    );
    assert!(fake.fetched().is_empty());
    assert!(fake.ask_calls().is_empty());
}

/// (d) A membership-read error comes back unchanged: no ask, no commit, nothing written.
#[test]
fn d_membership_read_error_returned_unchanged() {
    for side in [Side::Buy, Side::Sell] {
        let mut tx = MockTx::new();
        tx.expect_fetch_i64()
            .times(1)
            .returning(|_, _| Err(err(ErrorCode::Deadline)));
        tx.expect_execute().never();
        tx.expect_commit().times(0);
        let mut hook = MockAskHook::new();
        hook.expect_open_ask().times(0);
        let core = mock_core(side, tx, hook);
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
            Err(err(ErrorCode::Deadline)),
            "{side:?}"
        );

        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.faults(|f| f.member = Some(err(ErrorCode::Deadline)));
        let before = fake.committed();
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Err(err(ErrorCode::Deadline)),
            "{side:?}"
        );
        assert!(fake.ask_calls().is_empty(), "{side:?}");
        assert_eq!(fake.committed(), before, "{side:?}");
    }
}

/// (e) The membership read and the net stamp statements, with `$1` the only bind (12-delta-v061-data.md
/// §1; -txn2.md §5 step 4). The read casts to `bigint` because `Tx::fetch_i64` decodes column 0 as
/// `bigint` and a bare `1` is `int4` in Postgres.
#[test]
fn e_exact_sql() {
    assert_eq!(
        NET_MEMBER_EXISTS_SQL,
        "SELECT 1::bigint FROM delivery_net_trade WHERE trade_id = $1 LIMIT 1"
    );
    assert_eq!(
        NET_MEMBERS_STAMP_SQL,
        "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = (dnt.resid_e4 - COALESCE(cr.c, 0))::bigint, version = version + 1 FROM delivery_net_trade dnt LEFT JOIN (SELECT trade_id, SUM(credit_e4)::bigint c FROM delivery_net_credit WHERE net_id = $1 GROUP BY trade_id) cr ON cr.trade_id = dnt.trade_id WHERE dnt.net_id = $1 AND trade.id = dnt.trade_id AND dnt.resid_e4 - COALESCE(cr.c, 0) > 0 AND trade.closed_short_at IS NULL"
    );
}

/// (e) `is_net_member` runs the read once with the trade id: a row is `true`, no row is `false`, and
/// an error comes back unchanged.
#[test]
fn e_is_net_member_reads_once() {
    for (answer, want) in [(Some(1), true), (None, false)] {
        let mut tx = MockTx::new();
        tx.expect_fetch_i64()
            .withf(|sql, params| sql == NET_MEMBER_EXISTS_SQL && params == [Param::I64(T1.get())])
            .times(1)
            .returning(move |_, _| Ok(answer));
        tx.expect_execute().never();
        tx.expect_commit().never();
        let mut tx: Box<dyn Tx> = Box::new(tx);
        assert_eq!(block_on(is_net_member(&mut tx, T1)), Ok(want), "{answer:?}");
    }
    let mut tx = MockTx::new();
    tx.expect_fetch_i64()
        .times(1)
        .returning(|_, _| Err(err(ErrorCode::Deadline)));
    let mut tx: Box<dyn Tx> = Box::new(tx);
    assert_eq!(
        block_on(is_net_member(&mut tx, T1)),
        Err(err(ErrorCode::Deadline))
    );
}

/// (f) The net stamp makes one `execute` binding only the net id, no fetch and no commit, and returns
/// the row count; 0 rows is `Ok(0)`.
#[test]
fn f_net_stamp_one_execute_returns_row_count() {
    for rows in [0, 1, 3] {
        let mut tx = MockTx::new();
        tx.expect_execute()
            .withf(|sql, params| sql == NET_MEMBERS_STAMP_SQL && params == [Param::I64(NET)])
            .times(1)
            .returning(move |_, _| Ok(rows));
        tx.expect_fetch_i64().never();
        tx.expect_commit().never();
        let mut tx: Box<dyn Tx> = Box::new(tx);
        assert_eq!(
            block_on(stamp_net_members_closed_short(&mut tx, NET)),
            Ok(rows)
        );
    }
}

/// (g) An `execute` error comes back unchanged, and the dropped transaction leaves nothing.
#[test]
fn g_net_stamp_error_returned_unchanged() {
    let mut tx = MockTx::new();
    tx.expect_execute()
        .times(1)
        .returning(|_, _| Err(err(ErrorCode::Deadline)));
    tx.expect_commit().never();
    let mut tx: Box<dyn Tx> = Box::new(tx);
    assert_eq!(
        block_on(stamp_net_members_closed_short(&mut tx, NET)),
        Err(err(ErrorCode::Deadline))
    );

    let fake = Fake::with_trade(trade(Side::Sell), rates(Some(R2)));
    fake.add_net_member(NET, T1, 30_000);
    fake.faults(|f| f.stamp = Some(err(ErrorCode::Deadline)));
    let before = fake.committed();
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_net_members_closed_short(&mut tx, NET)),
        Err(err(ErrorCode::Deadline))
    );
    drop(tx);
    assert_eq!(fake.committed(), before);
}

/// (h) Against the fake schema: credits are summed per member before the remainder, a 0 remainder or
/// an existing stamp is skipped, another net's member is untouched, and the count is returned.
#[test]
fn h_net_stamp_semantics() {
    let t2 = TradeId::new(2);
    let t3 = TradeId::new(3);
    let t4 = TradeId::new(4);
    let t5 = TradeId::new(5);
    let fake = Fake::with_trade(trade(Side::Sell), rates(Some(R2)));
    for id in [t2, t3, t4, t5] {
        fake.add_trade(TradeRow {
            id,
            ..trade(Side::Sell)
        });
    }
    // T1: 3 kg left, two credits 1 kg + 0.5 kg; a credit in another net does not count.
    fake.add_net_member(NET, T1, 30_000);
    fake.add_net_credit(NET, T1, 10_000);
    fake.add_net_credit(NET, T1, 5_000);
    fake.add_net_credit(OTHER_NET, T1, 1_000);
    // T2: fully credited, remainder 0.
    fake.add_net_member(NET, t2, 20_000);
    fake.add_net_credit(NET, t2, 20_000);
    // T3: already stamped by an earlier settle.
    fake.add_net_member(NET, t3, 10_000);
    fake.set_stamp(t3, 5, 777);
    // T4: member of another net.
    fake.add_net_member(OTHER_NET, t4, 30_000);
    // T5: no credits.
    fake.add_net_member(NET, t5, 5_000);

    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_net_members_closed_short(&mut tx, NET)),
        Ok(2)
    );
    block_on(tx.commit()).unwrap();

    assert!(fake.stamp(T1).is_some());
    assert_eq!(fake.short_closed_qty(T1), Some(15_000));
    assert_eq!(fake.version(T1), V1.next().unwrap());
    assert!(fake.stamp(t5).is_some());
    assert_eq!(fake.short_closed_qty(t5), Some(5_000));
    assert_eq!(fake.version(t5), V1.next().unwrap());
    assert_eq!(fake.stamp(t2), None);
    assert_eq!(fake.version(t2), V1);
    assert_eq!(fake.stamp(t3), Some(5));
    assert_eq!(fake.short_closed_qty(t3), Some(777));
    assert_eq!(fake.version(t3), V1);
    assert_eq!(fake.stamp(t4), None);
    assert_eq!(fake.version(t4), V1);
    assert_eq!(
        fake.executed(),
        vec![(NET_MEMBERS_STAMP_SQL, vec![Param::I64(NET)], 2)]
    );
    assert!(fake.fetched().is_empty());

    // A second settle of the same net, and a net with nothing qualifying, stamp nothing: `Ok(0)`.
    for net in [NET, 99] {
        let before = fake.committed();
        let mut tx = block_on(fake.tx()).unwrap();
        assert_eq!(
            block_on(stamp_net_members_closed_short(&mut tx, net)),
            Ok(0),
            "{net}"
        );
        block_on(tx.commit()).unwrap();
        assert_eq!(fake.committed(), before, "{net}");
    }
}

/// (i) The FR-56 final-short truth table, and `extra_short` agrees with it on the ask.
#[test]
fn i_fr56_final_short_predicate() {
    let cases = [
        (68_000, true, true),
        (70_000, true, false),
        (72_000, true, false),
        (68_000, false, false),
        (70_000, false, false),
        (72_000, false, false),
    ];
    for (delivered, is_final, want) in cases {
        assert_eq!(
            is_fr56_final_short(QTY_7, Qty::from_e4(delivered), is_final),
            want,
            "{delivered} {is_final}"
        );
        let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
        block_on(fake.core().extra_short(&ctx(), T1, kg(delivered), is_final)).unwrap();
        assert_eq!(!fake.ask_calls().is_empty(), want, "{delivered} {is_final}");
    }
}
