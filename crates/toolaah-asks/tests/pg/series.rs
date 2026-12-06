//! `next_q_seq`: numbering (8a), the shared delivery ASK row (8b) and concurrency (8c).

use std::collections::BTreeSet;

use toolaah_asks::open_answer::AskStore;

use crate::harness::test_db;

#[tokio::test]
async fn t8a_next_q_seq_starts_at_1_and_never_reuses() {
    let Some(db) = test_db("seq_start").await else {
        return;
    };
    let store = db.store();
    let mut got = Vec::new();
    for _ in 0..3 {
        got.push(store.next_q_seq().await.unwrap());
    }
    assert_eq!(got, vec![1, 2, 3]);
    // A second store over the same row continues the series.
    assert_eq!(db.store().next_q_seq().await.unwrap(), 4);
    let fy = db.delivery_fy().await;
    assert_eq!(db.ask_series().await, vec![(fy, 5)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8b_next_q_seq_shares_the_delivery_ask_series_row() {
    let Some(db) = test_db("seq_shared").await else {
        return;
    };
    db.seed_ask_series(7).await;
    assert_eq!(db.store().next_q_seq().await.unwrap(), 7);
    let fy = db.delivery_fy().await;
    assert_eq!(db.ask_series().await, vec![(fy, 8)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn t3_next_q_seq_bad_next_no_is_internal_and_not_committed() {
    let Some(db) = test_db("seq_bad").await else {
        return;
    };
    db.seed_ask_series(0).await;
    let e = db.store().next_q_seq().await.unwrap_err();
    assert_eq!(e.code, toolaah_ports::ErrorCode::Internal);
    let fy = db.delivery_fy().await;
    assert_eq!(db.ask_series().await, vec![(fy, 0)]);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8c_twenty_concurrent_next_q_seq_are_distinct_1_to_20() {
    let Some(db) = test_db("seq_conc").await else {
        return;
    };
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let store = db.store();
        tasks.push(tokio::spawn(async move { store.next_q_seq().await }));
    }
    let mut got = BTreeSet::new();
    for t in tasks {
        got.insert(t.await.unwrap().unwrap());
    }
    assert_eq!(got, (1..=20).collect::<BTreeSet<u64>>());
    let fy = db.delivery_fy().await;
    assert_eq!(db.ask_series().await, vec![(fy, 21)]);
    db.drop_schema().await;
}
