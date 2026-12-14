//! `PgOutboxStore`: the six `OutboxStore` methods over `outbox` (queue/store.rs; sql/0012, 0203).

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use toolaah_outbox::queue::{ClaimedRow, OutboxStore};
use toolaah_ports::ErrorCode;
use toolaah_types::OutboxId;

use crate::{assert_code, count, db_now, hold_outbox, must, seed, seed_kind, stored, test_db};

const SEC: i64 = 1_000_000;

fn ids(rows: &[ClaimedRow]) -> Vec<OutboxId> {
    rows.iter().map(|r| r.id).collect()
}

// ---- insert ----

#[tokio::test]
async fn pg_insert_commit_is_new_row_due_now_plus_delay() {
    let Some(db) = test_db("insert_commit").await else {
        return;
    };
    let store = db.store();
    let before = db_now(&db.pool).await;
    let mut tx = db.tx().await;
    let id = store
        .insert(
            &mut tx,
            "wa_reply",
            "{\"to\":\"x\"}".to_string(),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let after = db_now(&db.pool).await;

    let row = must(&db.pool, id).await;
    assert_eq!(row.kind, "wa_reply");
    assert_eq!(row.state, "NEW");
    assert_eq!(row.attempts, 0);
    assert_eq!(row.claim_until, None);
    assert_eq!(row.dest_class, None);
    assert_eq!(row.party_id, None);
    assert_eq!(row.gate_version, None);
    let payload: serde_json::Value = serde_json::from_str(&row.payload).unwrap();
    assert_eq!(payload, serde_json::json!({"to": "x"}));
    assert!(
        row.due_at >= before + 5 * SEC && row.due_at <= after + 5 * SEC,
        "{row:?}"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_uncommitted_is_not_claimed() {
    let Some(db) = test_db("insert_uncommitted").await else {
        return;
    };
    let store = db.store();
    let mut tx = db.tx().await;
    let id = store
        .insert(&mut tx, "holding", "{}".to_string(), Duration::ZERO)
        .await
        .unwrap();
    let mut out = Vec::new();
    store
        .claim(10, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert!(out.is_empty(), "{out:?}");

    tx.commit().await.unwrap();
    store
        .claim(10, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![id]);
    assert_eq!(out[0].kind, "holding");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_rollback_leaves_no_row() {
    let Some(db) = test_db("insert_rollback").await else {
        return;
    };
    let store = db.store();
    let mut tx = db.tx().await;
    let id = store
        .insert(&mut tx, "digest", "{}".to_string(), Duration::ZERO)
        .await
        .unwrap();
    drop(tx);
    assert_eq!(stored(&db.pool, id).await, None);
    assert_eq!(count(&db.pool).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_bad_payload_is_err_and_writes_nothing() {
    let Some(db) = test_db("insert_bad_payload").await else {
        return;
    };
    let store = db.store();
    let mut tx = db.tx().await;
    let r = store
        .insert(&mut tx, "wa_reply", "not json".to_string(), Duration::ZERO)
        .await;
    assert_code(r, ErrorCode::Internal);
    drop(tx);
    assert_eq!(count(&db.pool).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_delay_overflow_is_internal() {
    let Some(db) = test_db("insert_overflow").await else {
        return;
    };
    let store = db.store();
    let mut tx = db.tx().await;
    let r = store
        .insert(&mut tx, "wa_reply", "{}".to_string(), Duration::MAX)
        .await;
    assert_code(r, ErrorCode::Internal);
    drop(tx);
    assert_eq!(count(&db.pool).await, 0);
    db.drop_schema().await;
}

// ---- claim ----

#[tokio::test]
async fn pg_claim_order_limit_and_lease() {
    let Some(db) = test_db("claim_order").await else {
        return;
    };
    let store = db.store();
    let c = seed(&db.pool, "NEW", -SEC, None).await;
    let a = seed(&db.pool, "NEW", -3 * SEC, None).await;
    let b = seed(&db.pool, "NEW", -2 * SEC, None).await;
    let d = seed(&db.pool, "NEW", -SEC / 2, None).await;
    sqlx::query(
        "UPDATE outbox SET due_at = (SELECT due_at FROM outbox WHERE id = $1) WHERE id = $2",
    )
    .bind(c.get())
    .bind(d.get())
    .execute(&db.pool)
    .await
    .unwrap();

    let before = db_now(&db.pool).await;
    let mut out = Vec::new();
    store
        .claim(3, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    let after = db_now(&db.pool).await;
    // c and d share a due_at; ties go by id.
    assert_eq!(ids(&out), vec![a, b, c]);
    assert!(
        out.iter()
            .all(|r| r.attempts == 0 && r.kind == "wa_reply" && r.payload.contains("\"n\""))
    );
    for id in [a, b, c] {
        let row = must(&db.pool, id).await;
        assert_eq!(row.state, "CLAIMED");
        let until = row.claim_until.unwrap();
        assert!(
            until >= before + 60 * SEC && until <= after + 60 * SEC,
            "{row:?}"
        );
    }
    assert_eq!(must(&db.pool, d).await.state, "NEW");

    // `out` is appended to, not cleared.
    store
        .claim(3, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![a, b, c, d]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_expired_lease_is_reclaimed_live_is_not() {
    let Some(db) = test_db("claim_expired_lease").await else {
        return;
    };
    let store = db.store();
    let expired = seed(&db.pool, "CLAIMED", -10 * SEC, Some(-SEC)).await;
    let live = seed(&db.pool, "CLAIMED", -10 * SEC, Some(30 * SEC)).await;
    sqlx::query("UPDATE outbox SET attempts = 2 WHERE id = $1")
        .bind(expired.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let live_before = must(&db.pool, live).await;

    let mut out = Vec::new();
    store
        .claim(10, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![expired]);
    assert_eq!(out[0].attempts, 2);
    let row = must(&db.pool, expired).await;
    assert_eq!(row.state, "CLAIMED");
    assert!(row.claim_until.unwrap() > db_now(&db.pool).await + 50 * SEC);
    assert_eq!(must(&db.pool, live).await, live_before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_empty_leaves_out_unchanged() {
    let Some(db) = test_db("claim_empty").await else {
        return;
    };
    let store = db.store();
    let sentinel = ClaimedRow {
        id: OutboxId::new(99),
        kind: "digest",
        payload: "{}".to_string(),
        attempts: 7,
    };
    let mut out = vec![sentinel.clone()];
    store
        .claim(32, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(out, vec![sentinel.clone()]);

    // limit 0 claims nothing even with a due row.
    let id = seed(&db.pool, "NEW", -SEC, None).await;
    store
        .claim(0, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(out, vec![sentinel]);
    assert_eq!(must(&db.pool, id).await.state, "NEW");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_skips_states_and_future_rows() {
    let Some(db) = test_db("claim_skips_states").await else {
        return;
    };
    let store = db.store();
    let mut others = Vec::new();
    for state in ["DONE", "DEAD"] {
        others.push(seed(&db.pool, state, -SEC, None).await);
    }
    others.push(crate::seed_held(&db.pool, db_now(&db.pool).await - SEC).await);
    let expired_held = crate::seed_held(&db.pool, db_now(&db.pool).await - SEC).await;
    sqlx::query("UPDATE outbox SET state = 'HELD_EXPIRED' WHERE id = $1")
        .bind(expired_held.get())
        .execute(&db.pool)
        .await
        .unwrap();
    others.push(expired_held);
    others.push(seed(&db.pool, "NEW", 60 * SEC, None).await);
    let mut before = Vec::new();
    for id in &others {
        before.push(must(&db.pool, *id).await);
    }

    let mut out = Vec::new();
    store
        .claim(32, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert!(out.is_empty(), "{out:?}");
    for (id, row) in others.iter().zip(before) {
        assert_eq!(must(&db.pool, *id).await, row);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_skip_locked_row() {
    let Some(db) = test_db("claim_skip_locked").await else {
        return;
    };
    let store = db.store();
    let locked = seed(&db.pool, "NEW", -2 * SEC, None).await;
    let free = seed(&db.pool, "NEW", -SEC, None).await;
    let holder = hold_outbox(&db.pool, locked).await;

    let mut out = Vec::new();
    store
        .claim(32, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![free]);
    drop(holder);
    assert_eq!(must(&db.pool, locked).await.state, "NEW");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_concurrent_sets_are_disjoint_and_complete() {
    let Some(db) = test_db("claim_concurrent").await else {
        return;
    };
    let store = db.store();
    let mut all = BTreeSet::new();
    for _ in 0..20 {
        all.insert(seed(&db.pool, "NEW", -SEC, None).await);
    }
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let (rx, ry) = tokio::join!(
        store.claim(20, Duration::from_secs(60), &mut x),
        store.claim(20, Duration::from_secs(60), &mut y)
    );
    rx.unwrap();
    ry.unwrap();
    let xs: BTreeSet<_> = ids(&x).into_iter().collect();
    let ys: BTreeSet<_> = ids(&y).into_iter().collect();
    assert_eq!(xs.len() + ys.len(), 20, "{xs:?} {ys:?}");
    assert!(xs.is_disjoint(&ys));
    assert_eq!(xs.union(&ys).copied().collect::<BTreeSet<_>>(), all);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_gated_null_version_row_is_skipped_batch_goes_on() {
    let Some(db) = test_db("claim_gated_null_version").await else {
        return;
    };
    let store = db.store();
    let gated = seed(&db.pool, "NEW", -3 * SEC, None).await;
    let lks = seed(&db.pool, "NEW", -2 * SEC, None).await;
    let plain = seed(&db.pool, "NEW", -SEC, None).await;
    let stamped = seed(&db.pool, "NEW", -SEC / 2, None).await;
    sqlx::query("UPDATE outbox SET dest_class = 'wa_jid' WHERE id = $1")
        .bind(gated.get())
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE outbox SET dest_class = 'lks_group' WHERE id = $1")
        .bind(lks.get())
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE outbox SET dest_class = 'email', gate_version = 3 WHERE id = $1")
        .bind(stamped.get())
        .execute(&db.pool)
        .await
        .unwrap();

    let mut out = Vec::new();
    store
        .claim(32, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![lks, plain, stamped]);
    let row = must(&db.pool, gated).await;
    assert_eq!(row.state, "NEW");
    assert_eq!(row.claim_until, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_lease_overflow_is_internal_and_claims_nothing() {
    let Some(db) = test_db("claim_overflow").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "NEW", -SEC, None).await;
    let mut out = Vec::new();
    assert_code(
        store.claim(32, Duration::MAX, &mut out).await,
        ErrorCode::Internal,
    );
    assert!(out.is_empty());
    assert_eq!(must(&db.pool, id).await.state, "NEW");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_claim_maps_every_kind() {
    let Some(db) = test_db("claim_kinds").await else {
        return;
    };
    let store = db.store();
    let kinds = [
        "wa_reply",
        "wa_react",
        "wa_file",
        "holding",
        "render",
        "reallot",
        "vault_deliver",
        "sheet_mirror",
        "digest",
        "reminder",
    ];
    let mut tx = db.tx().await;
    for k in kinds {
        store
            .insert(&mut tx, k, "{}".to_string(), Duration::ZERO)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let mut out = Vec::new();
    store
        .claim(32, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    let got: BTreeSet<&str> = out.iter().map(|r| r.kind).collect();
    assert_eq!(got, kinds.into_iter().collect());
    db.drop_schema().await;
}

// ---- complete ----

#[tokio::test]
async fn pg_complete_new_and_claimed_become_done() {
    let Some(db) = test_db("complete").await else {
        return;
    };
    let store = db.store();
    let new = seed(&db.pool, "NEW", -SEC, None).await;
    let claimed = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    for id in [new, claimed] {
        store.complete(id).await.unwrap();
        let row = must(&db.pool, id).await;
        assert_eq!(row.state, "DONE");
        assert_eq!(row.claim_until, None);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_complete_final_rows_unchanged() {
    let Some(db) = test_db("complete_final").await else {
        return;
    };
    let store = db.store();
    for state in ["DONE", "DEAD"] {
        let id = seed(&db.pool, state, -SEC, None).await;
        let before = must(&db.pool, id).await;
        store.complete(id).await.unwrap();
        assert_eq!(must(&db.pool, id).await, before);
    }
    let held = crate::seed_held(&db.pool, db_now(&db.pool).await).await;
    let before = must(&db.pool, held).await;
    store.complete(held).await.unwrap();
    assert_eq!(must(&db.pool, held).await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_complete_unknown_is_not_found() {
    let Some(db) = test_db("complete_unknown").await else {
        return;
    };
    let err = assert_code(
        db.store().complete(OutboxId::new(404)).await,
        ErrorCode::NotFound,
    );
    assert_eq!(err.detail, "outbox row not found");
    db.drop_schema().await;
}

// ---- complete_kinds ----

/// The kinds the bridge outbox source serves (core-bin `bridge::KINDS`).
const WA: [&str; 3] = ["wa_reply", "wa_react", "wa_file"];

#[tokio::test]
async fn pg_complete_kinds_other_kind_is_not_found_and_row_unchanged() {
    let Some(db) = test_db("complete_kinds_other").await else {
        return;
    };
    let store = db.store();
    for kind in ["holding", "render"] {
        let new = seed_kind(&db.pool, kind, "NEW", -SEC, None).await;
        let claimed = seed_kind(&db.pool, kind, "CLAIMED", -SEC, Some(30 * SEC)).await;
        for id in [new, claimed] {
            let before = must(&db.pool, id).await;
            let err = assert_code(store.complete_kinds(id, &WA).await, ErrorCode::NotFound);
            assert_eq!(err.detail, "outbox row not found");
            assert_eq!(must(&db.pool, id).await, before, "{kind} row changed");
        }
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_complete_kinds_unscoped_claimed_other_kind_is_not_found() {
    let Some(db) = test_db("complete_kinds_claimed").await else {
        return;
    };
    let store = db.store();
    let id = seed_kind(&db.pool, "holding", "NEW", -SEC, None).await;
    let mut out = Vec::new();
    store
        .claim(10, Duration::from_secs(60), &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![id]);
    let before = must(&db.pool, id).await;
    assert_eq!(before.state, "CLAIMED");
    assert_code(store.complete_kinds(id, &WA).await, ErrorCode::NotFound);
    assert_eq!(must(&db.pool, id).await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_complete_kinds_wa_rows_become_done_repeat_ok() {
    let Some(db) = test_db("complete_kinds_wa").await else {
        return;
    };
    let store = db.store();
    for kind in WA {
        let new = seed_kind(&db.pool, kind, "NEW", -SEC, None).await;
        let claimed = seed_kind(&db.pool, kind, "CLAIMED", -SEC, Some(30 * SEC)).await;
        for id in [new, claimed] {
            store.complete_kinds(id, &WA).await.unwrap();
            let row = must(&db.pool, id).await;
            assert_eq!(row.state, "DONE");
            assert_eq!(row.claim_until, None);
            store.complete_kinds(id, &WA).await.unwrap();
            assert_eq!(must(&db.pool, id).await, row);
        }
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_complete_kinds_unknown_is_not_found() {
    let Some(db) = test_db("complete_kinds_unknown").await else {
        return;
    };
    let err = assert_code(
        db.store().complete_kinds(OutboxId::new(404), &WA).await,
        ErrorCode::NotFound,
    );
    assert_eq!(err.detail, "outbox row not found");
    db.drop_schema().await;
}

// ---- fail ----

#[tokio::test]
async fn pg_fail_retry_bumps_attempts_and_reschedules() {
    let Some(db) = test_db("fail_retry").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    sqlx::query("UPDATE outbox SET attempts = 3 WHERE id = $1")
        .bind(id.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let calls = Mutex::new(Vec::new());
    let retry = |n: u32| {
        calls.lock().unwrap().push(n);
        Some(Duration::from_secs(8))
    };
    let before = db_now(&db.pool).await;
    store.fail(id, &retry).await.unwrap();
    let after = db_now(&db.pool).await;
    assert_eq!(*calls.lock().unwrap(), vec![4]);
    let row = must(&db.pool, id).await;
    assert_eq!(row.state, "NEW");
    assert_eq!(row.attempts, 4);
    assert_eq!(row.claim_until, None);
    assert!(
        row.due_at >= before + 8 * SEC && row.due_at <= after + 8 * SEC,
        "{row:?}"
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_dead_when_retry_is_none() {
    let Some(db) = test_db("fail_dead").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    let due = must(&db.pool, id).await.due_at;
    store.fail(id, &|_| None).await.unwrap();
    let row = must(&db.pool, id).await;
    assert_eq!(row.state, "DEAD");
    assert_eq!(row.attempts, 1);
    assert_eq!(row.claim_until, None);
    assert_eq!(row.due_at, due);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_final_row_unchanged_retry_not_called() {
    let Some(db) = test_db("fail_final").await else {
        return;
    };
    let store = db.store();
    let done = seed(&db.pool, "DONE", -SEC, None).await;
    let held = crate::seed_held(&db.pool, db_now(&db.pool).await).await;
    for id in [done, held] {
        let before = must(&db.pool, id).await;
        let calls = Mutex::new(0u32);
        let retry = |_: u32| {
            *calls.lock().unwrap() += 1;
            Some(Duration::from_secs(1))
        };
        store.fail(id, &retry).await.unwrap();
        assert_eq!(*calls.lock().unwrap(), 0);
        assert_eq!(must(&db.pool, id).await, before);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_unknown_is_not_found() {
    let Some(db) = test_db("fail_unknown").await else {
        return;
    };
    let err = assert_code(
        db.store().fail(OutboxId::new(404), &|_| None).await,
        ErrorCode::NotFound,
    );
    assert_eq!(err.detail, "outbox row not found");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_retry_overflow_is_internal_and_row_unchanged() {
    let Some(db) = test_db("fail_overflow").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    let before = must(&db.pool, id).await;
    assert_code(
        store.fail(id, &|_| Some(Duration::MAX)).await,
        ErrorCode::Internal,
    );
    assert_eq!(must(&db.pool, id).await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_lock_timeout_is_busy_and_row_unchanged() {
    let Some(db) = test_db("fail_lock_timeout").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    let before = must(&db.pool, id).await;
    let holder = hold_outbox(&db.pool, id).await;
    let t0 = db_now(&db.pool).await;
    assert_code(store.fail(id, &|_| None).await, ErrorCode::Busy);
    let waited = db_now(&db.pool).await - t0;
    assert!((900_000..5 * SEC).contains(&waited), "waited {waited} us");
    drop(holder);
    assert_eq!(must(&db.pool, id).await, before);
    db.drop_schema().await;
}

// ---- mark_done ----

#[tokio::test]
async fn pg_mark_done_commit_sets_done() {
    let Some(db) = test_db("mark_done_commit").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "CLAIMED", -SEC, Some(30 * SEC)).await;
    let mut tx = db.tx().await;
    store.mark_done(&mut tx, id).await.unwrap();
    assert_eq!(must(&db.pool, id).await.state, "CLAIMED");
    tx.commit().await.unwrap();
    let row = must(&db.pool, id).await;
    assert_eq!(row.state, "DONE");
    assert_eq!(row.claim_until, None);

    // Already final: left as is, Ok.
    let dead = seed(&db.pool, "DEAD", -SEC, None).await;
    let mut tx = db.tx().await;
    store.mark_done(&mut tx, dead).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(must(&db.pool, dead).await.state, "DEAD");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_mark_done_rollback_leaves_row() {
    let Some(db) = test_db("mark_done_rollback").await else {
        return;
    };
    let store = db.store();
    let id = seed(&db.pool, "NEW", -SEC, None).await;
    let before = must(&db.pool, id).await;
    let mut tx = db.tx().await;
    store.mark_done(&mut tx, id).await.unwrap();
    drop(tx);
    assert_eq!(must(&db.pool, id).await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_mark_done_unknown_is_not_found() {
    let Some(db) = test_db("mark_done_unknown").await else {
        return;
    };
    let mut tx = db.tx().await;
    let err = assert_code(
        db.store().mark_done(&mut tx, OutboxId::new(404)).await,
        ErrorCode::NotFound,
    );
    assert_eq!(err.detail, "outbox row not found");
    drop(tx);
    db.drop_schema().await;
}

// ---- next_due ----

#[tokio::test]
async fn pg_next_due_is_earliest_future_new() {
    let Some(db) = test_db("next_due").await else {
        return;
    };
    let store = db.store();
    seed(&db.pool, "NEW", -SEC, None).await;
    let later = seed(&db.pool, "NEW", 120 * SEC, None).await;
    let soon = seed(&db.pool, "NEW", 30 * SEC, None).await;
    seed(&db.pool, "DEAD", 10 * SEC, None).await;
    seed(&db.pool, "CLAIMED", 10 * SEC, Some(SEC)).await;
    let want = must(&db.pool, soon).await.due_at;
    let got = store.next_due().await.unwrap().unwrap();
    assert_eq!(got.unix_micros(), want);
    assert!(must(&db.pool, later).await.due_at > want);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_next_due_empty_is_none() {
    let Some(db) = test_db("next_due_empty").await else {
        return;
    };
    let store = db.store();
    assert_eq!(store.next_due().await.unwrap(), None);
    seed(&db.pool, "NEW", -SEC, None).await;
    seed(&db.pool, "CLAIMED", 10 * SEC, Some(SEC)).await;
    seed(&db.pool, "DONE", 10 * SEC, None).await;
    seed(&db.pool, "DEAD", 10 * SEC, None).await;
    assert_eq!(store.next_due().await.unwrap(), None);
    db.drop_schema().await;
}
