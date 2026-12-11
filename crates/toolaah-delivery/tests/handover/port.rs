//! `Handover::handover` fits `DeliveryService::handover` and calls tx -> lock -> release -> commit.

use std::sync::Arc;

use async_trait::async_trait;
use mockall::Sequence;
use toolaah_delivery::handover::{AllocState, Handover, HandoverRow, Release};
use toolaah_ports::{DeliveryService, Error, ErrorCode, IstDate, UnitQty, WriteCtx};
use toolaah_types::{AllocationId, TradeId, Version};

use crate::{DO_DATE, HANDOVER_DATE, MockDb, MockStore, MockTx, aid, block_on, ctx};

/// What the integrator's joint `impl DeliveryService` will do: delegate `handover` in one line.
struct Svc(Handover<MockStore>);

#[async_trait]
impl DeliveryService for Svc {
    async fn handover(
        &self,
        ctx: &WriteCtx,
        allocations: Vec<AllocationId>,
        delivery_date: IstDate,
    ) -> Result<(), Error> {
        self.0.handover(ctx, allocations, delivery_date).await
    }

    async fn extra_short(
        &self,
        _ctx: &WriteCtx,
        _trade_id: TradeId,
        _delivered: UnitQty,
        _is_final: bool,
    ) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "extra_short is U1.41"))
    }
}

fn locked(id: i64, state: AllocState, version: i32) -> HandoverRow {
    HandoverRow {
        id: aid(id),
        trade_id: TradeId::new(9),
        state,
        delivery_date: DO_DATE,
        version: Version::new(version),
    }
}

#[test]
fn handover_implements_port_against_mock() {
    let mut seq = Sequence::new();
    let mut db = MockDb::new();
    let mut store = MockStore::new();
    let mut tx = MockTx::new();

    let tx_call = db.expect_tx();
    tx_call.times(1).in_sequence(&mut seq);

    store
        .expect_lock()
        .times(1)
        .in_sequence(&mut seq)
        .withf(|_, ids| ids == [aid(3), aid(5), aid(7)])
        .returning(|_, _| {
            Ok(vec![
                locked(7, AllocState::Billed, 4),
                locked(3, AllocState::Committed, 2),
                locked(5, AllocState::Billed, 3),
            ])
        });

    let want_ctx = ctx();
    let want = vec![
        Release {
            id: aid(3),
            delivery_date: HANDOVER_DATE,
            expected_version: Version::new(2),
        },
        Release {
            id: aid(5),
            delivery_date: HANDOVER_DATE,
            expected_version: Version::new(3),
        },
        Release {
            id: aid(7),
            delivery_date: HANDOVER_DATE,
            expected_version: Version::new(4),
        },
    ];
    store
        .expect_release()
        .times(1)
        .in_sequence(&mut seq)
        .withf(move |_, c, rows| *c == want_ctx && rows == want.as_slice())
        .returning(|_, _, _| Ok(()));

    tx.expect_commit()
        .times(1)
        .in_sequence(&mut seq)
        .returning(|| Ok(()));
    tx_call.return_once(move || Ok(Box::new(tx)));
    db.expect_quorum_probe().never();

    let svc: Arc<dyn DeliveryService> = Arc::new(Svc(Handover::new(store, Arc::new(db))));
    block_on(svc.handover(&ctx(), vec![aid(7), aid(3), aid(5)], HANDOVER_DATE)).unwrap();
}
