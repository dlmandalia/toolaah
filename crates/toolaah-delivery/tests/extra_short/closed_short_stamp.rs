//! CR-034: `trade.closed_short_at` is stamped in the FR-56 short-close transaction, once, and never by
//! another path (04-lld/10-delta-v053-data.md §1, R14).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use toolaah_delivery::extra_short::ExtraShort;
use toolaah_delivery::extra_short::Settlement;
use toolaah_delivery::extra_short::closed_short_stamp::{
    CLOSED_SHORT_STAMP_SQL, stamp_closed_short,
};
use toolaah_delivery::handover::{AllocState, Handover, HandoverRow, HandoverStore, Release};
use toolaah_ports::{Db, Error, ErrorCode, IstDate, Param, Side, Tx, UtcTime, WriteCtx};
use toolaah_types::{AllocationId, Version};

use crate::{Fake, MockDb, MockStore, MockTx, R2, T1, block_on, ctx, err, kg, rates, trade};

/// (a) CR-038: a short final delivery saves the FR-56 credit but runs no `Tx::execute`, so
/// `closed_short_at` stays NULL; only the CR-034 FR-159 settle txn sets it.
#[test]
fn closed_short_stamp_not_set_on_short_final() {
    assert_eq!(
        CLOSED_SHORT_STAMP_SQL,
        "UPDATE trade SET closed_short_at = clock_timestamp() WHERE id = $1 AND closed_short_at IS NULL"
    );
    for side in [Side::Buy, Side::Sell] {
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(())
        );
        let saved = fake.saved();
        assert!(
            matches!(saved.as_slice(), [Settlement::Short(c)] if c.trade_id == T1),
            "{saved:?}"
        );
        // A later delivery is allowed (no 2028): the 2028 guard is a plain `IF EXISTS` on the stamp
        // (U2.54/0212), so a NULL committed stamp is the whole precondition.
        assert_eq!(fake.stamp(T1), None, "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");

        // A stamp set earlier is left as it was.
        let fake = Fake::with_trade(trade(side), rates(Some(R2)));
        fake.set_stamp(T1, 7);
        assert_eq!(
            block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(())
        );
        assert_eq!(fake.stamp(T1), Some(7), "{side:?}");
        assert!(fake.executed().is_empty(), "{side:?}");

        // Mock: `tx -> lock_trade -> save -> commit`, never `execute`.
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        tx.expect_commit().times(1).returning(|| Ok(()));
        db.expect_tx()
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        store
            .expect_lock_trade()
            .return_once(move |_, _| Ok(Some(trade(side))));
        store.expect_extra_rates().never();
        store.expect_save().times(1).returning(|_, _, _| Ok(()));
        let core = ExtraShort::new(store, Arc::new(db));
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(()),
            "{side:?}"
        );
    }
}

/// (b) A stamp, save or commit fault leaves no credit and no stamp; the error comes back unchanged.
#[test]
fn closed_short_stamp_rolls_back_with_credit() {
    for name in ["stamp", "save", "commit"] {
        let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
        fake.faults(|f| {
            let slot = match name {
                "stamp" => &mut f.stamp,
                "save" => &mut f.save,
                _ => &mut f.commit,
            };
            *slot = Some(err(ErrorCode::Deadline));
        });
        let before = fake.committed();
        let e = block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap_err();
        assert_eq!(e, err(ErrorCode::Deadline), "{name}");
        assert!(fake.saved().is_empty(), "{name}");
        assert_eq!(fake.stamp(T1), None, "{name}");
        assert_eq!(fake.committed(), before, "{name}");
    }

    // Mock: a stamp error stops the flow before `save` and `commit`.
    let mut db = MockDb::new();
    let mut store = MockStore::new();
    let mut tx = MockTx::new();
    tx.expect_execute()
        .times(1)
        .returning(|_, _| Err(err(ErrorCode::Deadline)));
    tx.expect_commit().never();
    db.expect_tx()
        .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
    store
        .expect_lock_trade()
        .return_once(|_, _| Ok(Some(trade(Side::Buy))));
    store.expect_save().never();
    let core = ExtraShort::new(store, Arc::new(db));
    let e = block_on(core.extra_short(&ctx(), T1, kg(68_000), true)).unwrap_err();
    assert_eq!(e, err(ErrorCode::Deadline));
}

/// (c) A trade already stamped but not settled: the close goes on, the statement hits 0 rows and the
/// stamp keeps its value.
#[test]
fn closed_short_stamp_already_set_is_noop() {
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    fake.set_stamp(T1, 7);
    block_on(fake.core().extra_short(&ctx(), T1, kg(68_000), true)).unwrap();
    assert_eq!(fake.saved().len(), 1);
    assert_eq!(fake.stamp(T1), Some(7));
    assert_eq!(
        fake.executed(),
        vec![(CLOSED_SHORT_STAMP_SQL, vec![Param::I64(T1.get())], 0)]
    );

    // Mock: 0 rows is not an error; `save` and `commit` still run.
    let mut db = MockDb::new();
    let mut store = MockStore::new();
    let mut tx = MockTx::new();
    tx.expect_execute().times(1).returning(|_, _| Ok(0));
    tx.expect_commit().times(1).returning(|| Ok(()));
    db.expect_tx()
        .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
    store
        .expect_lock_trade()
        .return_once(|_, _| Ok(Some(trade(Side::Buy))));
    store.expect_save().times(1).returning(|_, _, _| Ok(()));
    let core = ExtraShort::new(store, Arc::new(db));
    assert_eq!(
        block_on(core.extra_short(&ctx(), T1, kg(68_000), true)),
        Ok(())
    );
}

/// (d) The hook twice, in one transaction and in two: the second call hits 0 rows, the stamp is unchanged.
#[test]
fn closed_short_stamp_second_call_hits_zero_rows() {
    // One transaction.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let mut tx = block_on(fake.tx()).unwrap();
    block_on(stamp_closed_short(&mut tx, T1)).unwrap();
    block_on(stamp_closed_short(&mut tx, T1)).unwrap();
    block_on(tx.commit()).unwrap();
    let rows: Vec<u64> = fake.executed().into_iter().map(|e| e.2).collect();
    assert_eq!(rows, vec![1, 0]);
    let first = fake.stamp(T1);
    assert!(first.is_some());

    // Two transactions.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    for _ in 0..2 {
        let mut tx = block_on(fake.tx()).unwrap();
        block_on(stamp_closed_short(&mut tx, T1)).unwrap();
        block_on(tx.commit()).unwrap();
    }
    let rows: Vec<u64> = fake.executed().into_iter().map(|e| e.2).collect();
    assert_eq!(rows, vec![1, 0]);
    assert_eq!(fake.stamp(T1), first);
}

/// (e) A rewrite or clear of a set stamp is rejected and leaves it unchanged; the hook's statement
/// only ever sets a NULL stamp.
#[test]
fn closed_short_stamp_rewrite_rejected() {
    assert!(CLOSED_SHORT_STAMP_SQL.contains("closed_short_at IS NULL"));
    const REWRITE: &str = "UPDATE trade SET closed_short_at = clock_timestamp() WHERE id = $1";
    const CLEAR: &str = "UPDATE trade SET closed_short_at = NULL WHERE id = $1";

    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    fake.set_stamp(T1, 3);
    for sql in [REWRITE, CLEAR] {
        let mut tx = block_on(fake.tx()).unwrap();
        let e = block_on(tx.execute(sql, &[Param::I64(T1.get())])).unwrap_err();
        assert!(
            e.to_string().contains("trg_trade_closed_short_immut"),
            "{e:?}"
        );
        block_on(tx.commit()).unwrap();
        assert_eq!(fake.stamp(T1), Some(3), "{sql}");
    }

    // Also when the stamp is only staged in the open transaction.
    let fake = Fake::with_trade(trade(Side::Buy), rates(Some(R2)));
    let mut tx = block_on(fake.tx()).unwrap();
    block_on(stamp_closed_short(&mut tx, T1)).unwrap();
    assert!(block_on(tx.execute(CLEAR, &[Param::I64(T1.get())])).is_err());
    block_on(tx.commit()).unwrap();
    assert!(fake.stamp(T1).is_some());

    // The hook binds the id; nothing is interpolated.
    let mut tx = MockTx::new();
    tx.expect_execute()
        .withf(|sql, params| sql == CLOSED_SHORT_STAMP_SQL && params == [Param::I64(T1.get())])
        .times(1)
        .returning(|_, _| Ok(1));
    let mut tx: Box<dyn Tx> = Box::new(tx);
    assert_eq!(block_on(stamp_closed_short(&mut tx, T1)), Ok(()));
}

/// (f) FR-55 extra, exact (final or not) and short-not-final never stamp.
#[test]
fn closed_short_stamp_only_on_short_final() {
    let cases = [
        (72_000, true),
        (72_000, false),
        (70_000, true),
        (70_000, false),
        (68_000, false),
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
        let core = ExtraShort::new(store, Arc::new(db));
        assert_eq!(
            block_on(core.extra_short(&ctx(), T1, kg(delivered), is_final)),
            Ok(()),
            "{delivered} {is_final}"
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

/// (g) The handover path commits without any statement on `closed_short_at`.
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
}
