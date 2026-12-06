//! CR-070 kind-scoped `PgOutboxStore`: `for_kinds` claims and wakes only for its kinds, filtered in
//! SQL; other kinds' rows are never changed or row-locked. The kind sets below are test data
//! (core-bin `workers/outbox.rs` `KINDS` and `reallot`), not the production wiring (U2.00q).

use std::collections::BTreeSet;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::{ClaimedRow, OutboxStore};
use toolaah_ports::ErrorCode;
use toolaah_types::OutboxId;

use crate::{assert_code, must, seed_kind, test_db, xmax};

const SEC: i64 = 1_000_000;
const LEASE: Duration = Duration::from_secs(60);
const OUTBOX: [&str; 5] = [
    "render",
    "vault_deliver",
    "sheet_mirror",
    "digest",
    "reminder",
];
const REALLOT: [&str; 1] = ["reallot"];

fn ids(rows: &[ClaimedRow]) -> Vec<OutboxId> {
    rows.iter().map(|r| r.id).collect()
}

fn id_set(rows: &[ClaimedRow]) -> BTreeSet<OutboxId> {
    rows.iter().map(|r| r.id).collect()
}

/// Asserts row `id` is `NEW`, unleased, never tried and never updated or row-locked.
async fn untouched(pool: &sqlx::PgPool, id: OutboxId) {
    let row = must(pool, id).await;
    assert_eq!(row.state, "NEW", "{row:?}");
    assert_eq!(row.claim_until, None, "{row:?}");
    assert_eq!(row.attempts, 0, "{row:?}");
    assert_eq!(xmax(pool, id).await, "0", "{row:?}");
}

// ---- constructor (no DB) ----

#[tokio::test]
async fn pg_for_kinds_refuses_empty_and_unknown_sets() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://nobody@127.0.0.1:1/none")
        .unwrap();
    for bad in [
        &[][..],
        &["nope"][..],
        &["render", "booking_post"][..],
        &["Render"][..],
    ] {
        let err = assert_code(
            PgOutboxStore::for_kinds(pool.clone(), bad),
            ErrorCode::Validation,
        );
        assert_eq!(err.fields.len(), 1, "{err:?}");
        assert_eq!(err.fields[0].path, "kinds", "{err:?}");
        let text = format!("{err:?}");
        for k in bad {
            assert!(!err.detail.contains(k), "{text}");
            assert!(!err.fields[0].rule.contains(k), "{text}");
        }
    }
    for good in [
        &REALLOT[..],
        &OUTBOX[..],
        &["holding"][..],
        &["digest", "digest"][..],
    ] {
        assert!(PgOutboxStore::for_kinds(pool.clone(), good).is_ok());
    }
}

// ---- claim ----

#[tokio::test]
async fn pg_scoped_stores_claim_only_their_kinds_holding_unaffected() {
    let Some(db) = test_db("scoped_claim").await else {
        return;
    };
    let mut seeded = Vec::new();
    for (i, k) in OUTBOX
        .iter()
        .chain(&REALLOT)
        .chain(&["holding", "wa_reply"])
        .enumerate()
    {
        let due = -SEC * (10 - i64::try_from(i).unwrap());
        seeded.push((*k, seed_kind(&db.pool, k, "NEW", due, None).await));
    }
    let of = |want: &[&str]| -> BTreeSet<OutboxId> {
        seeded
            .iter()
            .filter(|(k, _)| want.contains(k))
            .map(|(_, id)| *id)
            .collect()
    };

    let mut out = Vec::new();
    db.scoped(&OUTBOX).claim(32, LEASE, &mut out).await.unwrap();
    assert_eq!(id_set(&out), of(&OUTBOX));
    assert!(out.iter().all(|r| OUTBOX.contains(&r.kind)), "{out:?}");

    let mut out = Vec::new();
    db.scoped(&REALLOT)
        .claim(32, LEASE, &mut out)
        .await
        .unwrap();
    assert_eq!(id_set(&out), of(&REALLOT));
    assert_eq!(out[0].kind, "reallot");

    for id in of(&["holding", "wa_reply"]) {
        untouched(&db.pool, id).await;
    }
    for id in of(&OUTBOX).into_iter().chain(of(&REALLOT)) {
        assert_eq!(must(&db.pool, id).await.state, "CLAIMED");
    }

    // A holding-scoped store claims the holding row and leaves wa_reply.
    let mut out = Vec::new();
    db.scoped(&["holding"])
        .claim(32, LEASE, &mut out)
        .await
        .unwrap();
    assert_eq!(id_set(&out), of(&["holding"]));
    for id in of(&["wa_reply"]) {
        untouched(&db.pool, id).await;
    }

    // The unscoped store still claims holding (and every other kind).
    let holding = seed_kind(&db.pool, "holding", "NEW", -SEC, None).await;
    let mut out = Vec::new();
    db.store().claim(32, LEASE, &mut out).await.unwrap();
    let mut want = of(&["wa_reply"]);
    want.insert(holding);
    assert_eq!(id_set(&out), want);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_scoped_concurrent_claims_never_cross() {
    let Some(db) = test_db("scoped_concurrent").await else {
        return;
    };
    let (mut outbox_ids, mut reallot_ids) = (BTreeSet::new(), BTreeSet::new());
    for i in 0..20i64 {
        let k = OUTBOX[usize::try_from(i).unwrap() % OUTBOX.len()];
        outbox_ids.insert(seed_kind(&db.pool, k, "NEW", -SEC * (60 - 2 * i), None).await);
        reallot_ids.insert(seed_kind(&db.pool, "reallot", "NEW", -SEC * (59 - 2 * i), None).await);
    }
    let (outbox, reallot) = (db.scoped(&OUTBOX), db.scoped(&REALLOT));
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let (rx, ry) = tokio::join!(
        outbox.claim(100, LEASE, &mut x),
        reallot.claim(100, LEASE, &mut y)
    );
    rx.unwrap();
    ry.unwrap();
    let (xs, ys) = (id_set(&x), id_set(&y));
    assert!(xs.is_disjoint(&ys), "{xs:?} {ys:?}");
    assert!(x.iter().all(|r| OUTBOX.contains(&r.kind)), "{x:?}");
    assert!(y.iter().all(|r| r.kind == "reallot"), "{y:?}");
    assert_eq!(xs, outbox_ids);
    assert_eq!(ys, reallot_ids);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_scoped_limit_counts_only_own_kinds() {
    let Some(db) = test_db("scoped_limit").await else {
        return;
    };
    let mut foreign = Vec::new();
    for i in 0..5i64 {
        foreign.push(seed_kind(&db.pool, "reallot", "NEW", -SEC * (20 - i), None).await);
    }
    let mut own = Vec::new();
    for i in 0..3i64 {
        own.push(seed_kind(&db.pool, "render", "NEW", -SEC * (3 - i), None).await);
    }
    let store = db.scoped(&OUTBOX);

    // limit 0 claims nothing.
    let mut out = Vec::new();
    store.claim(0, LEASE, &mut out).await.unwrap();
    assert!(out.is_empty());

    store.claim(3, LEASE, &mut out).await.unwrap();
    assert_eq!(ids(&out), own);
    for id in foreign {
        untouched(&db.pool, id).await;
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_scoped_expired_lease_reclaimed_only_by_owner() {
    let Some(db) = test_db("scoped_expired").await else {
        return;
    };
    let id = seed_kind(&db.pool, "reallot", "CLAIMED", -10 * SEC, Some(-SEC)).await;
    let before = must(&db.pool, id).await;

    let mut out = Vec::new();
    db.scoped(&OUTBOX).claim(32, LEASE, &mut out).await.unwrap();
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(must(&db.pool, id).await, before);
    assert_eq!(xmax(&db.pool, id).await, "0");

    db.scoped(&REALLOT)
        .claim(32, LEASE, &mut out)
        .await
        .unwrap();
    assert_eq!(ids(&out), vec![id]);
    let row = must(&db.pool, id).await;
    assert_eq!(row.state, "CLAIMED");
    assert!(row.claim_until > before.claim_until, "{row:?}");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_scoped_gated_null_version_row_is_skipped_batch_goes_on() {
    let Some(db) = test_db("scoped_gated").await else {
        return;
    };
    let gated = seed_kind(&db.pool, "render", "NEW", -3 * SEC, None).await;
    let plain = seed_kind(&db.pool, "digest", "NEW", -2 * SEC, None).await;
    let stamped = seed_kind(&db.pool, "render", "NEW", -SEC, None).await;
    sqlx::query("UPDATE outbox SET dest_class = 'wa_jid' WHERE id = $1")
        .bind(gated.get())
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE outbox SET dest_class = 'email', gate_version = 3 WHERE id = $1")
        .bind(stamped.get())
        .execute(&db.pool)
        .await
        .unwrap();

    let mut out = Vec::new();
    db.scoped(&OUTBOX).claim(32, LEASE, &mut out).await.unwrap();
    assert_eq!(ids(&out), vec![plain, stamped]);
    let row = must(&db.pool, gated).await;
    assert_eq!(row.state, "NEW");
    assert_eq!(row.claim_until, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_scoped_lease_overflow_is_internal_and_claims_nothing() {
    let Some(db) = test_db("scoped_overflow").await else {
        return;
    };
    let id = seed_kind(&db.pool, "reallot", "NEW", -SEC, None).await;
    let mut out = Vec::new();
    assert_code(
        db.scoped(&REALLOT).claim(32, Duration::MAX, &mut out).await,
        ErrorCode::Internal,
    );
    assert!(out.is_empty());
    untouched(&db.pool, id).await;
    db.drop_schema().await;
}

// ---- complete / fail: not kind-filtered ----

#[tokio::test]
async fn pg_scoped_complete_and_fail_are_not_kind_filtered() {
    let Some(db) = test_db("scoped_complete").await else {
        return;
    };
    let store = db.scoped(&REALLOT);
    let done = seed_kind(&db.pool, "holding", "CLAIMED", -SEC, Some(30 * SEC)).await;
    store.complete(done).await.unwrap();
    assert_eq!(must(&db.pool, done).await.state, "DONE");

    let dead = seed_kind(&db.pool, "render", "CLAIMED", -SEC, Some(30 * SEC)).await;
    store.fail(dead, &|_| None).await.unwrap();
    let row = must(&db.pool, dead).await;
    assert_eq!(row.state, "DEAD");
    assert_eq!(row.attempts, 1);
    db.drop_schema().await;
}

// ---- next_due ----

#[tokio::test]
async fn pg_scoped_next_due_ignores_other_kinds() {
    let Some(db) = test_db("scoped_next_due").await else {
        return;
    };
    let soon = seed_kind(&db.pool, "reallot", "NEW", 10 * SEC, None).await;
    let later = seed_kind(&db.pool, "render", "NEW", 60 * SEC, None).await;
    let soon_at = must(&db.pool, soon).await.due_at;
    let later_at = must(&db.pool, later).await.due_at;

    let got = db.scoped(&REALLOT).next_due().await.unwrap().unwrap();
    assert_eq!(got.unix_micros(), soon_at);
    let got = db.scoped(&OUTBOX).next_due().await.unwrap().unwrap();
    assert_eq!(got.unix_micros(), later_at);
    assert_eq!(db.scoped(&["digest"]).next_due().await.unwrap(), None);
    let got = db.store().next_due().await.unwrap().unwrap();
    assert_eq!(got.unix_micros(), soon_at);
    db.drop_schema().await;
}
