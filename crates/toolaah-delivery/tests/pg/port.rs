//! `PgDelivery` as `Arc<dyn DeliveryService>`: handover against the schema, `extra_short` delegation.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_delivery::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};
use toolaah_delivery::extra_short::{
    ExtraRates, ExtraShort, ExtraShortStore, Settlement, TradeRow,
};
use toolaah_delivery::pg::PgDelivery;
use toolaah_ports::{DeliveryService, Error, ErrorCode, Tx, UnitQty, WriteCtx};
use toolaah_types::{Qty, TradeId};

use crate::support::{
    DO_DATE, FixedClock, HANDOVER, RecordingLedger, TestDb, aid, alloc, ctx, masters, row, test_db,
    trade,
};

/// `ExtraShortStore` with no trades; only `lock_trade` is reached.
struct NoTrades;

#[async_trait]
impl ExtraShortStore for NoTrades {
    async fn lock_trade(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        Ok(None)
    }

    async fn extra_rates(&self, _tx: &mut Box<dyn Tx>, _id: TradeId) -> Result<ExtraRates, Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }

    async fn save(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _s: &Settlement,
    ) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }
}

/// Ask hook that is never reached on these paths.
struct NoAsk;

#[async_trait]
impl CarrySettleAskHook for NoAsk {
    async fn open_ask(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _trade_id: TradeId,
        _short_qty: Qty,
    ) -> Result<AskOpen, Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }
}

fn service(t: &TestDb, ledger: Arc<RecordingLedger>) -> Arc<dyn DeliveryService> {
    Arc::new(PgDelivery::new(
        t.db(),
        ledger,
        Arc::new(FixedClock),
        NoTrades,
        Arc::new(NoAsk),
    ))
}

/// i. Handover releases two booked rows; a repeat is `RELEASED_LOCKED`, an unknown id `NOT_FOUND`.
#[tokio::test]
async fn adapter_handover_against_schema() {
    let Some(t) = test_db("port_handover").await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let a1 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let a2 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let a3 = alloc(&t.pool, m, tr, "COMMITTED").await;
    let ledger = Arc::new(RecordingLedger::default());
    let svc = service(&t, ledger.clone());

    svc.handover(&ctx(), vec![aid(a2), aid(a1)], HANDOVER)
        .await
        .unwrap();
    for id in [a1, a2] {
        assert_eq!(
            row(&t.pool, id).await,
            ("RELEASED".to_owned(), "2027-01-15".to_owned(), 2)
        );
    }
    assert_eq!(ledger.calls(), 1);

    let again = svc
        .handover(&ctx(), vec![aid(a1), aid(a2)], HANDOVER)
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::ReleasedLocked);

    let unknown = svc
        .handover(&ctx(), vec![aid(a3), aid(a3 + 100)], HANDOVER)
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);

    assert_eq!(ledger.calls(), 1);
    for id in [a1, a2] {
        assert_eq!(
            row(&t.pool, id).await,
            ("RELEASED".to_owned(), "2027-01-15".to_owned(), 2)
        );
    }
    assert_eq!(
        row(&t.pool, a3).await,
        ("COMMITTED".to_owned(), DO_DATE.to_owned(), 1)
    );
    t.drop_schema().await;
}

/// j. `extra_short` returns what `ExtraShort` returns for a trade the store does not find.
#[tokio::test]
async fn adapter_extra_short_delegates() {
    let Some(t) = test_db("port_extra_short").await else {
        return;
    };
    let ledger = Arc::new(RecordingLedger::default());
    let svc = service(&t, ledger.clone());
    let delivered = || UnitQty::new(Qty::from_e4(10_000), "g");

    let got = svc
        .extra_short(&ctx(), TradeId::new(77), delivered(), true)
        .await
        .unwrap_err();
    let want = ExtraShort::new(NoTrades, t.db(), Arc::new(NoAsk))
        .extra_short(&ctx(), TradeId::new(77), delivered(), true)
        .await
        .unwrap_err();

    assert_eq!(want.code, ErrorCode::NotFound);
    assert_eq!(got, want);
    assert_eq!(ledger.calls(), 0);
    t.drop_schema().await;
}
