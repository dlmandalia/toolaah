//! `extra_short` behind `Arc<dyn DeliveryService>`, with mocked `Db`, `Tx` and store: call order per path (03-hld-modules §2 M18).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mockall::Sequence;
use toolaah_delivery::extra_short::carry_settle_ask_hook::AskOpen;
use toolaah_delivery::extra_short::net_member::NET_MEMBER_EXISTS_SQL;
use toolaah_delivery::extra_short::{ExtraShort, RateSource, Settlement};
use toolaah_ports::{
    DeliveryService, Error, ErrorCode, IstDate, Param, Side, Tx, UnitQty, UtcTime, WriteCtx,
};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

use crate::{
    MockAskHook, MockDb, MockStore, MockTx, R2, T1, block_on, ctx, expect_non_member, kg, rates,
    trade,
};

/// The integrator's joint impl, reduced to this unit: `extra_short` delegates in one line.
struct Svc(ExtraShort<MockStore>);

#[async_trait]
impl DeliveryService for Svc {
    async fn handover(
        &self,
        _ctx: &WriteCtx,
        _allocations: Vec<AllocationId>,
        _delivery_date: IstDate,
    ) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "handover is U1.40"))
    }

    async fn extra_short(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        delivered: UnitQty,
        is_final: bool,
    ) -> Result<(), Error> {
        self.0.extra_short(ctx, trade_id, delivered, is_final).await
    }
}

/// Locked trade at version 5, so `expected_version` is visibly the locked one.
const LOCKED: Version = Version::new(5);

fn svc(store: MockStore, db: MockDb, hook: MockAskHook) -> Arc<dyn DeliveryService> {
    Arc::new(Svc(ExtraShort::new(store, Arc::new(db), Arc::new(hook))))
}

#[test]
fn extra_short_implements_port_against_mock() {
    // Extra path: tx -> lock_trade -> extra_rates -> save -> commit.
    {
        let mut seq = Sequence::new();
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        // `Sequence` follows registration order, so `tx` is registered first and its mock handed over later.
        let slot: Arc<Mutex<Option<MockTx>>> = Arc::new(Mutex::new(None));
        let take = Arc::clone(&slot);
        db.expect_tx()
            .times(1)
            .in_sequence(&mut seq)
            .return_once(move || Ok(Box::new(take.lock().unwrap().take().unwrap()) as Box<dyn Tx>));
        let mut row = trade(Side::Buy);
        row.version = LOCKED;
        store
            .expect_lock_trade()
            .withf(|_, id| *id == T1)
            .times(1)
            .in_sequence(&mut seq)
            .return_once(move |_, _| Ok(Some(row)));
        store
            .expect_extra_rates()
            .times(1)
            .in_sequence(&mut seq)
            .returning(|_, _| Ok(rates(Some(R2))));
        let want = ctx();
        store
            .expect_save()
            .withf(move |_, c, s| {
                *c == want
                    && matches!(s, Settlement::Extra(b)
                        if b.expected_version == LOCKED
                            && b.extra_qty == Qty::from_e4(2_000)
                            && b.rate == R2
                            && b.rate_source == RateSource::InvoiceExtra)
            })
            .times(1)
            .in_sequence(&mut seq)
            .returning(|_, _, _| Ok(()));
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        tx.expect_commit()
            .times(1)
            .in_sequence(&mut seq)
            .returning(|| Ok(()));
        *slot.lock().unwrap() = Some(tx);
        let mut hook = MockAskHook::new();
        hook.expect_open_ask().never();
        let port = svc(store, db, hook);
        assert_eq!(
            block_on(port.extra_short(&ctx(), T1, kg(72_000), false)),
            Ok(())
        );
    }

    // Short-final path: tx -> lock_trade -> membership read -> open_ask -> commit; no rates, no stamp,
    // no save (CR-035; CR-060 non-member).
    {
        let mut seq = Sequence::new();
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        // `Sequence` follows registration order, so `tx` is registered first and its mock handed over later.
        let slot: Arc<Mutex<Option<MockTx>>> = Arc::new(Mutex::new(None));
        let take = Arc::clone(&slot);
        db.expect_tx()
            .times(1)
            .in_sequence(&mut seq)
            .return_once(move || Ok(Box::new(take.lock().unwrap().take().unwrap()) as Box<dyn Tx>));
        let mut row = trade(Side::Sell);
        row.version = LOCKED;
        store
            .expect_lock_trade()
            .times(1)
            .in_sequence(&mut seq)
            .return_once(move |_, _| Ok(Some(row)));
        store.expect_extra_rates().never();
        store.expect_save().never();
        let mut tx = MockTx::new();
        tx.expect_fetch_i64()
            .withf(|sql, params| sql == NET_MEMBER_EXISTS_SQL && params == [Param::I64(T1.get())])
            .times(1)
            .in_sequence(&mut seq)
            .returning(|_, _| Ok(None));
        let mut hook = MockAskHook::new();
        let want = ctx();
        hook.expect_open_ask()
            .withf(move |_, c, id, q| *c == want && *id == T1 && *q == Qty::from_e4(2_000))
            .times(1)
            .in_sequence(&mut seq)
            .returning(|_, _, _, _| Ok(AskOpen::Opened));
        tx.expect_execute().never();
        tx.expect_commit()
            .times(1)
            .in_sequence(&mut seq)
            .returning(|| Ok(()));
        *slot.lock().unwrap() = Some(tx);
        let port = svc(store, db, hook);
        assert_eq!(
            block_on(port.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(())
        );
    }

    // An ask already OPEN is success too: the delivery still commits.
    {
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
            .return_once(|_, _| Ok(Some(trade(Side::Buy))));
        store.expect_extra_rates().never();
        store.expect_save().never();
        let mut hook = MockAskHook::new();
        hook.expect_open_ask()
            .times(1)
            .returning(|_, _, _, _| Ok(AskOpen::AlreadyOpen));
        let port = svc(store, db, hook);
        assert_eq!(
            block_on(port.extra_short(&ctx(), T1, kg(68_000), true)),
            Ok(())
        );
    }

    // Exact delivery, and short but not final: nothing saved, no ask, nothing committed.
    for (delivered, is_final) in [(70_000, true), (70_000, false), (68_000, false)] {
        let mut db = MockDb::new();
        let mut store = MockStore::new();
        let mut tx = MockTx::new();
        tx.expect_execute().never();
        tx.expect_commit().never();
        db.expect_tx()
            .times(1)
            .return_once(move || Ok(Box::new(tx) as Box<dyn Tx>));
        store
            .expect_lock_trade()
            .times(1)
            .return_once(|_, _| Ok(Some(trade(Side::Buy))));
        store.expect_extra_rates().never();
        store.expect_save().never();
        let mut hook = MockAskHook::new();
        hook.expect_open_ask().never();
        let port = svc(store, db, hook);
        assert_eq!(
            block_on(port.extra_short(&ctx(), T1, kg(delivered), is_final)),
            Ok(()),
            "{delivered} {is_final}"
        );
    }

    // `handover` is not this unit.
    let port = svc(MockStore::new(), MockDb::new(), MockAskHook::new());
    let date = IstDate::from_utc(UtcTime::from_unix_micros(0));
    let res = block_on(port.handover(&ctx(), vec![AllocationId::new(1)], date));
    assert_eq!(res.unwrap_err().code, ErrorCode::Internal);
}
