//! Flag off is the v053 path: `PgDelivery::new` and `PgDelivery::new(..).with_delivery_net(false,
//! ..)` give the same results, allocation rows and events on two identically seeded schemas, and
//! never touch `Idem`, `delivery_net*` or `msg_claim`.

use std::sync::Arc;

use toolaah_ports::{DeliveryService, Error, ErrorCode, NewEvent};

use super::support::{
    AllocRow, Counts, HANDOVER, PETI, TestDb, aids, alloc, counts, ctx, masters, rows, test_db,
    trade,
};

/// What one schema gave: each call's result, the allocation rows and the recorded events.
type Run = (Vec<Result<(), Error>>, Vec<AllocRow>, Vec<NewEvent>);

/// The cases of `tests/pg/port.rs::adapter_handover_against_schema` (two booked rows released, a
/// repeat is `RELEASED_LOCKED`, an unknown id `NOT_FOUND`), then a handover with no `msg_id`.
async fn run(t: &TestDb, svc: Arc<dyn DeliveryService>) -> Run {
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, &m, 4 * PETI, 1).await;
    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(alloc(&t.pool, &m, tr, PETI + 1_000, true, "COMMITTED", None).await);
    }
    let [a1, a2, a3, a4] = ids[..] else {
        unreachable!()
    };
    let wa = ctx(Some("wamid.off"));
    let results = vec![
        svc.handover(&wa, aids(&[a2, a1]), HANDOVER).await,
        svc.handover(&wa, aids(&[a1, a2]), HANDOVER).await,
        svc.handover(&wa, aids(&[a3, a3 + 100]), HANDOVER).await,
        svc.handover(&ctx(None), aids(&[a4]), HANDOVER).await,
    ];
    (results, rows(&t.pool).await, t.ledger.events())
}

/// AC 1: flag off equals v053 on the existing handover cases.
#[tokio::test]
async fn pg_delivery_net_flag_off_equals_v053() {
    let Some(v053) = test_db("off_v053").await else {
        return;
    };
    let Some(off) = test_db("off_false").await else {
        return;
    };

    let want = run(&v053, v053.plain()).await;
    let got = run(&off, off.service(false, 1)).await;

    let codes: Vec<_> = want
        .0
        .iter()
        .map(|r| r.as_ref().map_err(|e| e.code).copied())
        .collect();
    assert_eq!(
        codes,
        vec![
            Ok(()),
            Err(ErrorCode::ReleasedLocked),
            Err(ErrorCode::NotFound),
            Ok(())
        ]
    );
    assert_eq!(got.0, want.0, "results");
    assert_eq!(got.1, want.1, "allocation rows");
    assert_eq!(got.2, want.2, "events");
    assert_eq!(want.2.len(), 2);
    for t in [&v053, &off] {
        assert_eq!(t.idem.calls(), 0, "Idem is never called with the flag off");
        assert_eq!(
            counts(&t.pool).await,
            Counts {
                released: 3,
                nets: 0,
                members: 0,
                credits: 0,
                links: 0,
                asks: 0,
                claims: 0,
                excess: 0,
                lines: 0,
            }
        );
    }
    v053.drop_schema().await;
    off.drop_schema().await;
}
