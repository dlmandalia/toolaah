//! AT-FR-85-a: silver and gold take the same code path; only the data differs.

use toolaah_alloc::commit::{Committer, RunSnapshot};
use toolaah_ports::Plan;
use toolaah_types::{CommodityId, LegalEntityId};

use crate::support::{
    Calls, Conn, FakeDb, GOLD, SILVER, ctx, gold_plan, gold_snapshot, run, silver_plan,
    silver_snapshot,
};

/// Commits `plan` over a fresh fake and returns the committed excess as
/// `(qty_delta e4, commodity, legal co)` in `alloc_id` order, plus the calls made.
async fn commit_through(
    snap: RunSnapshot,
    plan: Plan,
) -> (Vec<(i64, CommodityId, LegalEntityId)>, Calls) {
    let db = FakeDb::new(&snap);
    let conn = db.conn(snap);
    let committer: Committer<Conn> = conn.committer(Ok(plan.clone()));
    let out = committer.commit(&ctx(), run(2)).await.unwrap();
    assert_eq!(out, plan);
    let mut excess = db.committed().excess;
    excess.sort_by_key(|e| e.alloc_id);
    let rows = excess
        .iter()
        .map(|e| (e.qty_delta.e4(), e.commodity_id, e.legal_entity_id))
        .collect();
    (rows, conn.calls())
}

#[tokio::test]
async fn commit_at_fr_85_a() {
    let sequence = Calls {
        snapshot: 1,
        solve: 1,
        tx: 1,
        save: 1,
        post: 2,
        append: 1,
        commit: 1,
    };

    // GC-04a: 30.0351 and 30.0422 kg bars on a 30 kg package give 0.0351 and 0.0422.
    let (silver, calls) = commit_through(silver_snapshot(), silver_plan()).await;
    assert_eq!(calls, sequence);
    let le = LegalEntityId::new(501);
    assert_eq!(silver, vec![(351, SILVER, le), (422, SILVER, le)]);

    // Gold in grams: 1000.0150 g and 999.9875 g on a 1000 g package give weight - package.
    let (gold, calls) = commit_through(gold_snapshot(), gold_plan()).await;
    assert_eq!(calls, sequence);
    let le = LegalEntityId::new(502);
    assert_eq!(
        gold,
        vec![
            (10_000_150 - 10_000_000, GOLD, le),
            (9_999_875 - 10_000_000, GOLD, le)
        ]
    );
}
