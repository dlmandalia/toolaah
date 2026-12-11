//! `Committer::commit` against the port mocks: call order, rows, event, and that it fits
//! `AllocService::commit` as `Arc<dyn AllocService>`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mockall::Sequence;
use toolaah_alloc::commit::{CommitStore, Committer, NewAllocation, SavedAllocation};
use toolaah_ports::{
    AllocService, AllotRun, Error, ErrorCode, ExcessEntryIn, MockAllocEngine, MockDb,
    MockExcessLedger, MockLedger, MockTx, NewEvent, Plan, Source, Tx, WriteCtx,
};
use toolaah_types::{
    AllocationId, BarId, CommodityId, EventSeq, ExcessEntryId, LegalEntityId, Qty, TradeId, Version,
};

use crate::support::{
    FixedClock, MockStore, NOW, RUN_DATE, SILVER, SILVER_PACKAGE, ctx, plan, run, snapshot, trade,
};

/// Test-local port impl: `commit` delegates in one line.
struct Service<S: CommitStore>(Committer<S>);

#[async_trait]
impl<S: CommitStore> AllocService for Service<S> {
    async fn commit(&self, ctx: &WriteCtx, run: AllotRun) -> Result<Plan, Error> {
        self.0.commit(ctx, run).await
    }

    async fn reallot(&self, _trade_id: TradeId, _version: Version) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not in U1.23"))
    }

    async fn path_b(&self, _ctx: &WriteCtx, _xlsx: Vec<u8>) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "not in U1.23"))
    }
}

fn row(bar: i64, trade: i64) -> NewAllocation {
    NewAllocation {
        bar_id: BarId::new(bar),
        trade_id: TradeId::new(trade),
        pinned: false,
        delivery_date: RUN_DATE,
        trade_version: Version::new(3),
        // The hook stamps the fixture's silver package from the snapshot.
        package_qty: Some(SILVER_PACKAGE),
    }
}

fn entry(le: i64, delta: i64, alloc: i64) -> ExcessEntryIn {
    ExcessEntryIn::new(
        LegalEntityId::new(le),
        CommodityId::new(1),
        Qty::from_e4(delta),
        AllocationId::new(alloc),
    )
}

#[tokio::test]
async fn commit_implements_port_against_mock() {
    // Trade 11 (legal co 501) and 12 (legal co 503); free bars 103 and 101; bar 105 pinned to 12.
    let snap = snapshot(
        &[trade(11, 501), trade(12, 503)],
        &[
            (103, 300_100, SILVER, SILVER_PACKAGE),
            (101, 300_351, SILVER, SILVER_PACKAGE),
        ],
        &[(105, 12, SILVER, SILVER_PACKAGE)],
    );
    let solved = plan(&[(105, 12, true), (103, 11, false), (101, 12, false)]);
    let mut seq = Sequence::new();

    let mut store = MockStore::new();
    let mut engine = MockAllocEngine::new();
    let mut db = MockDb::new();
    // The txn is built after `append` so its `commit` comes last in the sequence.
    let tx_slot: Arc<Mutex<Option<MockTx>>> = Arc::default();
    let tx_take = tx_slot.clone();
    let mut excess = MockExcessLedger::new();
    let mut ledger = MockLedger::new();

    store
        .expect_snapshot()
        .withf(|r| *r == run(2))
        .times(1)
        .in_sequence(&mut seq)
        .return_once(move |_| Ok(snap));
    let returned = solved.clone();
    engine
        .expect_solve()
        .times(1)
        .in_sequence(&mut seq)
        .return_once(move |_| Ok(returned));
    db.expect_tx()
        .times(1)
        .in_sequence(&mut seq)
        .return_once(move || Ok(Box::new(tx_take.lock().unwrap().take().unwrap()) as Box<dyn Tx>));
    // Pin 105 is not re-inserted; rows are sorted by bar_id and dated with the run date.
    store
        .expect_save()
        .withf(|_, rows| rows == [row(101, 12), row(103, 11)])
        .times(1)
        .in_sequence(&mut seq)
        .return_once(|_, _| {
            Ok(vec![
                SavedAllocation {
                    alloc_id: AllocationId::new(501),
                    bar_id: BarId::new(101),
                },
                SavedAllocation {
                    alloc_id: AllocationId::new(500),
                    bar_id: BarId::new(103),
                },
            ])
        });
    // Excess in ascending alloc_id: 500 (bar 103, trade 11) then 501 (bar 101, trade 12).
    excess
        .expect_post()
        .withf(|_, e| *e == entry(501, 100, 500))
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(ExcessEntryId::new(1)));
    excess
        .expect_post()
        .withf(|_, e| *e == entry(503, 351, 501))
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(ExcessEntryId::new(2)));
    let mut event = NewEvent::new(
        NOW,
        "919800000001",
        Source::Wa,
        "allocation.commit",
        "allotment",
        "7:2026-11-28",
        Version::INITIAL,
    );
    event.msg_id = Some("wamid.1".to_owned());
    event.after = Some(
        concat!(
            r#"{"date":"2026-11-28","party":7,"peti":2,"lines":["#,
            r#"{"bar_id":105,"trade_id":12,"alloc_id":null,"pinned":true},"#,
            r#"{"bar_id":103,"trade_id":11,"alloc_id":500,"pinned":false},"#,
            r#"{"bar_id":101,"trade_id":12,"alloc_id":501,"pinned":false}]}"#
        )
        .to_owned(),
    );
    ledger
        .expect_append()
        .withf(move |_, e| *e == event && e.before.is_none())
        .times(1)
        .in_sequence(&mut seq)
        .returning(|_, _| Ok(EventSeq::new(9)));
    let mut tx = MockTx::new();
    tx.expect_commit()
        .times(1)
        .in_sequence(&mut seq)
        .returning(|| Ok(()));
    *tx_slot.lock().unwrap() = Some(tx);

    let committer = Committer::new(
        store,
        Arc::new(db),
        Arc::new(engine),
        Arc::new(excess),
        Arc::new(ledger),
        Arc::new(FixedClock),
    );
    let service: Arc<dyn AllocService> = Arc::new(Service(committer));
    let out = service.commit(&ctx(), run(2)).await.unwrap();
    assert_eq!(out, solved, "the solver's plan is returned unchanged");
}
