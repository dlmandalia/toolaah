//! AT-FR-11-a: the holding row falls due 45 s after the message arrived, and a save marks it DONE
//! (02-prd FR-11; contracts/sql/0012_outbox.sql; 04-lld/00-contracts-db-ledger §3 step 5, §4).

use std::time::Duration;

use toolaah_outbox::queue::{BATCH, RowState};

use crate::{clock, mem, queue, tx};

#[tokio::test]
async fn queue_at_fr_11_a_holding_due() {
    // e = 10 s: due at now + 35 s, not a microsecond earlier.
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut batch = Vec::with_capacity(BATCH);

    let mut t = tx(&store);
    let held = q
        .enqueue_holding(&mut t, r#"{"msg":1}"#.to_string(), Duration::from_secs(10))
        .await
        .unwrap();
    t.commit().await.unwrap();

    clock.advance(Duration::from_micros(34_999_999));
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "claimed before due: {batch:?}");
    assert_eq!(next, Some(crate::at(Duration::from_secs(35))));

    clock.advance(Duration::from_micros(1));
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].id, held);
    assert_eq!(batch[0].kind, "holding");

    // e = 50 s (past the 45 s budget): due at once, no panic.
    let clock = crate::clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let late = q
        .enqueue_holding(&mut t, "{}".to_string(), Duration::from_secs(50))
        .await
        .unwrap();
    t.commit().await.unwrap();
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.iter().map(|r| r.id).collect::<Vec<_>>(), vec![late]);

    // Saved before due: the save txn marks the holding row DONE and it is never claimed.
    let clock = crate::clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let saved = q
        .enqueue_holding(&mut t, "{}".to_string(), Duration::from_secs(10))
        .await
        .unwrap();
    t.commit().await.unwrap();
    clock.advance(Duration::from_secs(5));
    let mut save = tx(&store);
    q.holding_done(&mut save, saved).await.unwrap();
    save.commit().await.unwrap();
    assert_eq!(store.snapshot().unwrap()[0].state, RowState::Done);
    clock.advance(Duration::from_secs(3600));
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "DONE holding row claimed: {batch:?}");
    assert_eq!(next, None);
    // Marking it again in a later txn changes nothing.
    let before = store.snapshot().unwrap();
    let mut again = tx(&store);
    q.holding_done(&mut again, saved).await.unwrap();
    again.commit().await.unwrap();
    assert_eq!(store.snapshot().unwrap(), before);
}
