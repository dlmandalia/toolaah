//! CR-034: the FR-159 settle stamp hook sets `trade.closed_short_at` and `short_closed_qty` once
//! (04-lld/10-delta-v053-txn.md §2 step 3), and no `extra_short` path runs it: a final short opens the
//! carry/settle ask instead (CR-035; txn.md §1).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use toolaah_delivery::extra_short::ExtraShort;
use toolaah_delivery::extra_short::carry_settle_ask_hook::AskOpen;
use toolaah_delivery::extra_short::closed_short_stamp::{
    SETTLE_CLOSED_SHORT_STAMP_SQL, stamp_settle_closed_short,
};
use toolaah_delivery::handover::{AllocState, Handover, HandoverRow, HandoverStore, Release};
use toolaah_ports::{Db, Error, ErrorCode, IstDate, Param, Side, Tx, UtcTime, WriteCtx};
use toolaah_types::{AllocationId, Qty, Version};

use crate::{
    Fake, MockAskHook, MockDb, MockStore, MockTx, R2, T1, V1, block_on, ctx, err,
    expect_non_member, kg, rates, trade,
};

/// 2 kg pending short, re-read by the settle caller.
const PENDING: Qty = Qty::from_e4(20_000);

fn settle_call(rows: u64) -> (&'static str, Vec<Param>, u64) {
    (
        SETTLE_CLOSED_SHORT_STAMP_SQL,
        vec![Param::I64(T1.get()), Param::I64(PENDING.e4())],
        rows,
    )
}

/// (6a) The statement text, and the hook binds `$1` = trade id and `$2` = pending e4; nothing is
/// interpolated.
#[test]
fn settle_stamp_exact_sql_and_params() {
    assert_eq!(
        SETTLE_CLOSED_SHORT_STAMP_SQL,
        "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = $2, version = version + 1 WHERE id = $1 AND closed_short_at IS NULL"
    );
    let mut tx = MockTx::new();
    tx.expect_execute()
        .withf(|sql, params| {
            sql == SETTLE_CLOSED_SHORT_STAMP_SQL
                && params == [Param::I64(T1.get()), Param::I64(PENDING.e4())]
        })
        .times(1)
        .returning(|_, _| Ok(1));
    tx.expect_commit().never();
    let mut tx: Box<dyn Tx> = Box::new(tx);
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Ok(true)
    );
}

/// (6b) The first call returns `true`; after commit the stamp is set, `short_closed_qty` is the pending
/// e4 and the trade version went up by 1.
#[test]
fn settle_stamp_first_call_commits_stamp_qty_version() {
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Ok(true)
    );
    assert_eq!(fake.stamp(T1), None, "staged until commit");
    assert_eq!(fake.short_closed_qty(T1), None, "staged until commit");
    assert_eq!(fake.version(T1), V1, "staged until commit");
    block_on(tx.commit()).unwrap();
    assert!(fake.stamp(T1).is_some());
    assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()));
    assert_eq!(fake.version(T1), V1.next().unwrap());
    assert_eq!(fake.executed(), vec![settle_call(1)]);
}

/// (6c) A transaction dropped without commit after a `true` call leaves no stamp, no qty and the
/// version unchanged.
#[test]
fn settle_stamp_rollback_leaves_nothing() {
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let before = fake.committed();
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Ok(true)
    );
    drop(tx);
    assert_eq!(fake.stamp(T1), None);
    assert_eq!(fake.short_closed_qty(T1).unwrap_or(0), 0);
    assert_eq!(fake.version(T1), V1);
    assert_eq!(fake.committed(), before);
}

/// (6d) A second settle, in the same transaction and in a later one, returns `false`; stamp, qty and
/// version keep the first values, and the row counts are `[1, 0]`.
#[test]
fn settle_stamp_second_settle_returns_false() {
    // One transaction.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Ok(true)
    );
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, Qty::from_e4(5_000))),
        Ok(false)
    );
    block_on(tx.commit()).unwrap();
    let rows: Vec<u64> = fake.executed().into_iter().map(|e| e.2).collect();
    assert_eq!(rows, vec![1, 0]);
    assert!(fake.stamp(T1).is_some());
    assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()));
    assert_eq!(fake.version(T1), V1.next().unwrap());

    // Two transactions.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Ok(true)
    );
    block_on(tx.commit()).unwrap();
    let first = fake.stamp(T1);
    assert!(first.is_some());
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, Qty::from_e4(5_000))),
        Ok(false)
    );
    block_on(tx.commit()).unwrap();
    let rows: Vec<u64> = fake.executed().into_iter().map(|e| e.2).collect();
    assert_eq!(rows, vec![1, 0]);
    assert_eq!(fake.stamp(T1), first);
    assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()));
    assert_eq!(fake.version(T1), V1.next().unwrap());
}

/// (6e) A rewrite or clear of a set `closed_short_at` or `short_closed_qty` is rejected, as
/// `trg_trade_closed_short_immut` does, and leaves both unchanged: for a committed stamp and for a
/// stamp only staged in the open transaction.
#[test]
fn settle_stamp_rewrite_rejected() {
    assert!(SETTLE_CLOSED_SHORT_STAMP_SQL.contains("closed_short_at IS NULL"));
    const STATEMENTS: [&str; 4] = [
        "UPDATE trade SET closed_short_at = clock_timestamp() WHERE id = $1",
        "UPDATE trade SET closed_short_at = NULL WHERE id = $1",
        "UPDATE trade SET short_closed_qty = $2 WHERE id = $1",
        "UPDATE trade SET short_closed_qty = 0 WHERE id = $1",
    ];
    let params = [Param::I64(T1.get()), Param::I64(1)];

    // Committed stamp.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    fake.set_stamp(T1, 3, PENDING.e4());
    for sql in STATEMENTS {
        let mut tx = block_on(fake.tx()).unwrap();
        let e = block_on(tx.execute(sql, &params)).unwrap_err();
        assert!(
            e.to_string().contains("trg_trade_closed_short_immut"),
            "{sql} {e:?}"
        );
        block_on(tx.commit()).unwrap();
        assert_eq!(fake.stamp(T1), Some(3), "{sql}");
        assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()), "{sql}");
    }

    // Stamp only staged in the open transaction.
    for sql in STATEMENTS {
        let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
        let mut tx = block_on(fake.tx()).unwrap();
        assert_eq!(
            block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
            Ok(true)
        );
        let e = block_on(tx.execute(sql, &params)).unwrap_err();
        assert!(
            e.to_string().contains("trg_trade_closed_short_immut"),
            "{sql} {e:?}"
        );
        block_on(tx.commit()).unwrap();
        assert!(fake.stamp(T1).is_some(), "{sql}");
        assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()), "{sql}");
        assert_eq!(fake.version(T1), V1.next().unwrap(), "{sql}");
    }
}

/// (6f) A pending of 0 or below is a caller bug: `Internal`, and no statement runs.
#[test]
fn settle_stamp_pending_not_positive_is_internal() {
    for e4 in [0, -1, -20_000] {
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        tx.expect_commit().never();
        let mut tx: Box<dyn Tx> = Box::new(tx);
        let e = block_on(stamp_settle_closed_short(&mut tx, T1, Qty::from_e4(e4))).unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal, "{e4} {e:?}");
    }
}

/// (6g) An `execute` error comes back unchanged, and the dropped transaction leaves nothing.
#[test]
fn settle_stamp_error_returned_unchanged() {
    let mut tx = MockTx::new();
    tx.expect_execute()
        .times(1)
        .returning(|_, _| Err(err(ErrorCode::Deadline)));
    let mut tx: Box<dyn Tx> = Box::new(tx);
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Err(err(ErrorCode::Deadline))
    );

    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    fake.faults(|f| f.stamp = Some(err(ErrorCode::Deadline)));
    let before = fake.committed();
    let mut tx = block_on(fake.tx()).unwrap();
    assert_eq!(
        block_on(stamp_settle_closed_short(&mut tx, T1, PENDING)),
        Err(err(ErrorCode::Deadline))
    );
    drop(tx);
    assert_eq!(fake.committed(), before);
}

/// (f) No `extra_short` path executes the stamp: FR-55 extra, exact (final or not), short-not-final,
/// and the final short, which opens the carry/settle ask instead (CR-035).
#[test]
fn closed_short_stamp_never_run_by_extra_short() {
    let cases = [
        (72_000, true),
        (72_000, false),
        (70_000, true),
        (70_000, false),
        (68_000, false),
        (68_000, true),
    ];
    for (delivered, is_final) in cases {
        let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
        block_on(fake.core().extra_short(&ctx(), T1, kg(delivered), is_final)).unwrap();
        assert!(fake.executed().is_empty(), "{delivered} {is_final}");
        assert_eq!(fake.stamp(T1), None, "{delivered} {is_final}");

        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        if delivered < 70_000 && is_final {
            expect_non_member(&mut tx);
        }
        tx.expect_commit().returning(|| Ok(()));
        db.expect_tx()
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        store
            .expect_lock_trade()
            .return_once(|_, _| Ok(Some(trade(Side::Buy))));
        store
            .expect_extra_rates()
            .returning(|_, _| Ok(rates(Some(R2))));
        store.expect_save().returning(|_, _, _| Ok(()));
        let mut hook = MockAskHook::new();
        hook.expect_open_ask()
            .returning(|_, _, _, _| Ok(AskOpen::Opened));
        let core = ExtraShort::new(store, Arc::new(db), Arc::new(hook));
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(delivered), is_final)),
            Ok(()),
            "{delivered} {is_final}"
        );
    }
}

/// CR-038 revert test: a short final leaves `closed_short_at` NULL, runs no statement, saves nothing
/// and opens one OPEN carry/settle ask; the trade stays open, so a later delivery is accepted. The 2028
/// guard keys only on the committed stamp (U2.54), so the NULL stamp is its precondition. A stamp set
/// earlier is left as it was.
#[test]
fn closed_short_stamp_not_set_on_short_final() {
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
        assert_eq!(fake.stamp(T1), None, "{side:?}");
        assert_eq!(fake.short_closed_qty(T1).unwrap_or(0), 0, "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");
        assert!(fake.saved().is_empty(), "{side:?}");
        assert_eq!(fake.asks(), vec![(T1, Qty::from_e4(2_000))], "{side:?}");
        assert!(!fake.committed().trades[&T1].settled, "{side:?}");
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(70_000), true)),
            Ok(()),
            "{side:?} later delivery"
        );
        assert_eq!(fake.stamp(T1), None, "{side:?} later delivery");

        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_stamp(T1, 7, PENDING.e4());
        block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap();
        assert_eq!(fake.stamp(T1), Some(7), "{side:?}");
        assert_eq!(fake.short_closed_qty(T1), Some(PENDING.e4()), "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");

        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        expect_non_member(&mut tx);
        tx.expect_commit().times(1).returning(|| Ok(()));
        db.expect_tx()
            .times(1)
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        store
            .expect_lock_trade()
            .times(1)
            .return_once(move |_, _| Ok(Some(trade(side))));
        store.expect_extra_rates().never();
        store.expect_save().never();
        let mut hook = MockAskHook::new();
        hook.expect_open_ask()
            .withf(|_, _, id, qty| *id == T1 && *qty == Qty::from_e4(2_000))
            .times(1)
            .returning(|_, _, _, _| Ok(AskOpen::Opened));
        let core = ExtraShort::new(store, Arc::new(db), Arc::new(hook));
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
    }
}

/// `Tx` that records every statement and whether it committed.
struct RecTx {
    log: Arc<Mutex<(Vec<&'static str>, bool)>>,
}

#[async_trait]
impl Tx for RecTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.log.lock().unwrap().1 = true;
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, _params: &[Param]) -> Result<u64, Error> {
        self.log.lock().unwrap().0.push(sql);
        Ok(1)
    }
}

struct RecDb {
    log: Arc<Mutex<(Vec<&'static str>, bool)>>,
}

#[async_trait]
impl Db for RecDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(RecTx {
            log: Arc::clone(&self.log),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Every asked-for allocation is `COMMITTED`; `release` accepts.
struct StubHandoverStore;

#[async_trait]
impl HandoverStore for StubHandoverStore {
    async fn lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<Vec<HandoverRow>, Error> {
        Ok(ids
            .iter()
            .map(|id| HandoverRow {
                id: *id,
                trade_id: T1,
                state: AllocState::Committed,
                delivery_date: IstDate::from_utc(UtcTime::from_unix_micros(0)),
                version: Version::INITIAL,
            })
            .collect())
    }

    async fn release(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _rows: &[Release],
    ) -> Result<(), Error> {
        Ok(())
    }
}

/// (g, 6h) The handover path commits without any statement on `closed_short_at` or `short_closed_qty`.
#[test]
fn closed_short_stamp_not_written_by_handover() {
    let log = Arc::new(Mutex::new((Vec::new(), false)));
    let db = RecDb {
        log: Arc::clone(&log),
    };
    let core = Handover::new(StubHandoverStore, Arc::new(db));
    let date = IstDate::from_utc(UtcTime::from_unix_micros(86_400_000_000));
    block_on(core.handover(
        &ctx(),
        vec![AllocationId::new(1), AllocationId::new(2)],
        date,
    ))
    .unwrap();
    let (statements, committed) = log.lock().unwrap().clone();
    assert!(committed);
    assert!(
        !statements.iter().any(|s| s.contains("closed_short_at")),
        "{statements:?}"
    );
    assert!(
        !statements.iter().any(|s| s.contains("short_closed_qty")),
        "{statements:?}"
    );
}
