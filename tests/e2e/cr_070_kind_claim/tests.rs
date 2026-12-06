//! CR-070 holdout rows. Spec references: R = Requirement n, AC = acceptance
//! criterion n of `factory/jobs/304-cr-070-m21-kind/spec.md`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::time::Duration;

use sqlx::postgres::{PgPool, PgPoolOptions};
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::OutboxStore;
use toolaah_ports::{Error, ErrorCode};

use super::db::{ALL_KINDS, OUTBOX_KINDS, RowState, Sandbox};

const LEASE: Duration = Duration::from_secs(60);

/// The one call site of the constructor under test (spec R1 example).
fn scoped(pool: PgPool, kinds: &[&str]) -> Result<PgOutboxStore, Error> {
    PgOutboxStore::for_kinds(pool, kinds)
}

fn must_scoped(pool: &PgPool, kinds: &[&str]) -> PgOutboxStore {
    match scoped(pool.clone(), kinds) {
        Ok(s) => s,
        Err(e) => panic!("for_kinds({kinds:?}) refused a valid set: {e:?}"),
    }
}

/// Pool that never connects: nothing listens on port 1.
fn lazy_pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://cr070@127.0.0.1:1/cr070")
        .expect("connect_lazy builds without a server")
}

fn refused(kinds: &[&str]) -> Error {
    match scoped(lazy_pool(), kinds) {
        Ok(_) => panic!("for_kinds({kinds:?}) must be refused, got Ok"),
        Err(e) => e,
    }
}

fn assert_validation(e: &Error, kinds: &[&str]) {
    assert!(
        matches!(e.code, ErrorCode::Validation),
        "for_kinds({kinds:?}): code {:?}, want VALIDATION",
        e.code
    );
    assert_eq!(
        e.fields.len(),
        1,
        "for_kinds({kinds:?}): one FieldErr, got {:?}",
        e.fields
    );
    assert_eq!(
        e.fields[0].path, "kinds",
        "for_kinds({kinds:?}): FieldErr path"
    );
    for k in kinds {
        if k.is_empty() || ALL_KINDS.contains(k) {
            continue;
        }
        assert!(
            !e.detail.contains(k) && !e.fields[0].rule.contains(k),
            "for_kinds({kinds:?}): caller value {k:?} echoed in detail/rule: {e:?}"
        );
    }
}

async fn claim(store: &PgOutboxStore, limit: usize) -> Vec<i64> {
    let mut out = Vec::new();
    store
        .claim(limit, LEASE, &mut out)
        .await
        .unwrap_or_else(|e| panic!("claim(limit {limit}): {e:?}"));
    out.iter().map(|r| r.id.get()).collect()
}

async fn next_due(store: &PgOutboxStore) -> Option<i64> {
    store
        .next_due()
        .await
        .unwrap_or_else(|e| panic!("next_due: {e:?}"))
        .map(|t| t.unix_micros())
}

fn set(ids: &[i64]) -> BTreeSet<i64> {
    ids.iter().copied().collect()
}

/// Untouched by a claim: same state, lease, attempts and tuple version, and
/// never row-locked (`xmax` stays 0 on a row nobody updated or locked).
fn assert_untouched(before: &RowState, after: &RowState, who: &str) {
    assert_eq!(
        (&after.state, after.claim_until, after.attempts),
        (&before.state, before.claim_until, before.attempts),
        "{who} changed foreign {} row {}",
        before.kind,
        before.id
    );
    assert_eq!(
        after.xmin, before.xmin,
        "{who} rewrote foreign {} row {} (claimed then released?)",
        before.kind, before.id
    );
    assert_eq!(
        after.xmax, "0",
        "{who} row-locked foreign {} row {} (filter not inside the picked select?)",
        before.kind, before.id
    );
}

// ---------------------------------------------------------------- no DB

/// R2, AC9: an empty set is refused, never read as "all kinds".
#[tokio::test]
async fn cr070_h01_empty_set_is_validation() {
    let e = refused(&[]);
    assert_validation(&e, &[]);
}

/// R2, AC9: unknown kinds, and `booking_post` (outside the ten), are
/// refused with one fixed rule that does not echo the caller's text.
#[tokio::test]
async fn cr070_h02_unknown_and_booking_post_are_validation() {
    let nope = refused(&["nope"]);
    assert_validation(&nope, &["nope"]);
    let bp = refused(&["render", "booking_post"]);
    assert_validation(&bp, &["render", "booking_post"]);
    let qe = refused(&["query_escalate"]);
    assert_validation(&qe, &["query_escalate"]);
    assert_eq!(
        nope.fields[0].rule, bp.fields[0].rule,
        "rule text must be fixed, not built from the bad value"
    );
}

/// R2: matching is exact. Case, padding and empty entries are not kinds,
/// and one bad entry spoils an otherwise good set.
#[tokio::test]
async fn cr070_h03_near_miss_kinds_are_refused() {
    for kinds in [
        &["Render"][..],
        &["REALLOT"][..],
        &[" reallot"][..],
        &["reallot "][..],
        &["reallot", ""][..],
        &[
            "render",
            "vault_deliver",
            "sheet_mirror",
            "digest",
            "reminder",
            "render;",
        ][..],
        &["reallot' or '1'='1"][..],
    ] {
        let e = refused(kinds);
        assert_validation(&e, kinds);
    }
}

/// R1, R2, AC9: valid sets build without touching the database; duplicates
/// are allowed; each of the ten kinds is accepted alone and all together.
#[tokio::test]
async fn cr070_h04_valid_sets_build_without_db() {
    for kinds in [
        &["reallot"][..],
        &OUTBOX_KINDS[..],
        &["holding"][..],
        &["reallot", "reallot"][..],
        &["digest", "render", "digest"][..],
        &ALL_KINDS[..],
    ] {
        if let Err(e) = scoped(lazy_pool(), kinds) {
            panic!("for_kinds({kinds:?}) must build, got {e:?}");
        }
    }
    for k in ALL_KINDS {
        if let Err(e) = scoped(lazy_pool(), &[k]) {
            panic!("for_kinds([{k:?}]) must build, got {e:?}");
        }
    }
    // The unscoped constructor keeps its signature.
    let _unscoped: PgOutboxStore = PgOutboxStore::new(lazy_pool());
}

// ---------------------------------------------------------------- Postgres

/// AC2, AC7, R4: two scoped stores on one table claim exactly their kinds;
/// `holding` and `wa_reply` stay untouched (not even row-locked); then a
/// `holding` store and the unscoped store still claim what is left.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h10_two_stores_claim_only_their_kinds() {
    let db = Sandbox::new("h10").await;
    let mut outbox_ids = Vec::new();
    for (i, k) in OUTBOX_KINDS.iter().enumerate() {
        outbox_ids.push(db.new_row(k, -100 + i as i64).await);
    }
    let reallot_id = db.new_row("reallot", -103).await;
    let holding_id = db.new_row("holding", -200).await;
    let wa_id = db.new_row("wa_reply", -300).await;
    let wa_late = db.new_row("wa_reply", -1).await;

    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let ra = must_scoped(&db.pool, &["reallot"]);

    let foreign_before = db.rows(&[holding_id, wa_id, wa_late]).await;
    let reallot_before = db.row(reallot_id).await;

    let got_ob = claim(&ob, 32).await;
    assert_eq!(
        set(&got_ob),
        set(&outbox_ids),
        "outbox store must claim exactly the five outbox-kind rows"
    );
    assert_eq!(got_ob.len(), 5, "no row returned twice");
    assert_untouched(&reallot_before, &db.row(reallot_id).await, "outbox store");

    let got_ra = claim(&ra, 32).await;
    assert_eq!(
        got_ra,
        vec![reallot_id],
        "reallot store must claim exactly the reallot row"
    );

    for (b, a) in foreign_before
        .iter()
        .zip(db.rows(&[holding_id, wa_id, wa_late]).await.iter())
    {
        assert_untouched(b, a, "outbox/reallot stores");
        assert_eq!(a.state, "NEW");
        assert_eq!(a.claim_until, None);
        assert_eq!(a.attempts, 0);
    }
    for r in db
        .rows(&outbox_ids)
        .await
        .iter()
        .chain([db.row(reallot_id).await].iter())
    {
        assert_eq!(r.state, "CLAIMED", "own row {} must be CLAIMED", r.id);
        assert!(
            r.claim_until.is_some(),
            "own row {} must carry a lease",
            r.id
        );
    }

    // Nothing more for either scoped store.
    assert!(
        claim(&ob, 32).await.is_empty(),
        "outbox store re-claimed under a live lease"
    );
    assert!(
        claim(&ra, 32).await.is_empty(),
        "reallot store re-claimed under a live lease"
    );

    // Holding is unaffected: a holding store claims it, and only it.
    let ho = must_scoped(&db.pool, &["holding"]);
    assert_eq!(
        claim(&ho, 32).await,
        vec![holding_id],
        "holding store claims the holding row only"
    );

    // The unscoped store still claims every kind (here: the wa_reply rows).
    let un = PgOutboxStore::new(db.pool.clone());
    assert_eq!(
        set(&claim(&un, 32).await),
        set(&[wa_id, wa_late]),
        "unscoped store claims what is left"
    );
    db.drop_schema().await;
}

/// AC7: the unscoped store keeps today's behaviour on a mixed table: all
/// due rows of every kind, in `(due_at, id)` order.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h11_unscoped_store_claims_every_kind() {
    let db = Sandbox::new("h11").await;
    let mut ids = Vec::new();
    for (i, k) in ALL_KINDS.iter().enumerate() {
        ids.push(db.new_row(k, -50 + (i as i64 % 3)).await);
    }
    let future = db.new_row("reallot", 600).await;
    let un = PgOutboxStore::new(db.pool.clone());
    let got = claim(&un, 32).await;
    assert_eq!(
        set(&got),
        set(&ids),
        "unscoped store must claim all ten due rows"
    );
    let mut keyed = Vec::new();
    for id in &got {
        keyed.push(db.due_of(*id).await);
    }
    let mut sorted = keyed.clone();
    sorted.sort();
    assert_eq!(keyed, sorted, "claim output must be sorted by (due_at, id)");
    assert_eq!(
        db.row(future).await.state,
        "NEW",
        "future row must not be claimed"
    );
    db.drop_schema().await;
}

/// AC3: concurrent claims by the two scoped stores are disjoint, each holds
/// only its kinds, and together they hold every row of both groups; foreign
/// kinds on the table are never touched. Several rounds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h12_concurrent_scoped_claims_never_cross() {
    let db = Sandbox::new("h12").await;
    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let ra = must_scoped(&db.pool, &["reallot"]);
    for round in 0..5i64 {
        let mut ob_rows = Vec::new();
        let mut ra_rows = Vec::new();
        let mut foreign = Vec::new();
        for i in 0..20i64 {
            // Interleaved due_at: outbox, reallot, foreign, outbox, ...
            let base = -10_000 + round * 100 + i * 3;
            ob_rows.push(db.new_row(OUTBOX_KINDS[(i as usize) % 5], base).await);
            ra_rows.push(db.new_row("reallot", base + 1).await);
            let fk = if i % 2 == 0 { "holding" } else { "wa_reply" };
            foreign.push(db.new_row(fk, base + 2).await);
        }
        let foreign_before = db.rows(&foreign).await;

        let mut va = Vec::new();
        let mut vb = Vec::new();
        let (a, b) = tokio::join!(
            ob.claim(1000, LEASE, &mut va),
            ra.claim(1000, LEASE, &mut vb)
        );
        a.unwrap_or_else(|e| panic!("round {round}: outbox claim: {e:?}"));
        b.unwrap_or_else(|e| panic!("round {round}: reallot claim: {e:?}"));

        let ida: Vec<i64> = va.iter().map(|r| r.id.get()).collect();
        let idb: Vec<i64> = vb.iter().map(|r| r.id.get()).collect();
        assert_eq!(
            ida.len(),
            set(&ida).len(),
            "round {round}: outbox store returned a row twice"
        );
        assert_eq!(
            idb.len(),
            set(&idb).len(),
            "round {round}: reallot store returned a row twice"
        );
        assert!(
            set(&ida).is_disjoint(&set(&idb)),
            "round {round}: a row was claimed by both stores"
        );
        assert_eq!(
            set(&ida),
            set(&ob_rows),
            "round {round}: outbox store must hold exactly its 20 rows"
        );
        assert_eq!(
            set(&idb),
            set(&ra_rows),
            "round {round}: reallot store must hold exactly its 20 rows"
        );
        for r in &va {
            assert!(
                OUTBOX_KINDS.contains(&r.kind),
                "round {round}: outbox store got kind {}",
                r.kind
            );
        }
        for r in &vb {
            assert_eq!(
                r.kind, "reallot",
                "round {round}: reallot store got kind {}",
                r.kind
            );
        }
        for (bf, af) in foreign_before.iter().zip(db.rows(&foreign).await.iter()) {
            assert_untouched(bf, af, "concurrent scoped claims");
        }
        // Release the round's foreign rows so later rounds see only fresh ones.
        let sql = format!(
            "update {}.outbox set state = 'DONE' where state = 'NEW'",
            db.schema
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&db.admin)
            .await
            .expect("close round");
    }
    db.drop_schema().await;
}

/// AC4, R3, R4: older foreign rows ahead of N own rows do not use up the
/// limit; `limit = N` returns all N own rows in `(due_at, id)` order and the
/// foreign rows are neither changed nor locked.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h13_limit_counts_only_own_kind_rows() {
    let db = Sandbox::new("h13").await;
    let mut foreign = Vec::new();
    for (i, k) in [
        "reallot", "holding", "wa_reply", "reallot", "wa_file", "holding",
    ]
    .iter()
    .enumerate()
    {
        foreign.push(db.new_row(k, -1000 + i as i64).await);
    }
    // Same due_at for two own rows: id breaks the tie.
    let r1 = db.new_row("render", -500).await;
    let r2 = db.new_row("digest", -400).await;
    let r3 = db.new_row("reminder", -400).await;
    let later = db.new_row("render", -300).await;
    let before = db.rows(&foreign).await;

    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let got = claim(&ob, 3).await;
    assert_eq!(
        got,
        vec![r1, r2, r3],
        "limit 3 must return the 3 oldest own rows, in (due_at, id) order"
    );
    assert_eq!(
        db.row(later).await.state,
        "NEW",
        "limit must still cap own rows"
    );
    for (b, a) in before.iter().zip(db.rows(&foreign).await.iter()) {
        assert_untouched(b, a, "outbox store, limit 3");
    }

    // The reallot store with limit 1 takes the oldest reallot row only.
    let ra = must_scoped(&db.pool, &["reallot"]);
    assert_eq!(
        claim(&ra, 1).await,
        vec![foreign[0]],
        "reallot limit 1 takes the oldest reallot row"
    );
    assert_eq!(
        db.row(foreign[3]).await.state,
        "NEW",
        "second reallot row stays NEW under limit 1"
    );
    db.drop_schema().await;
}

/// AC5: an expired `CLAIMED` lease is re-claimed only by the store that
/// serves its kind; a live lease is re-claimed by nobody.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h14_expired_lease_reclaimed_only_by_owner() {
    let db = Sandbox::new("h14").await;
    let ra_expired = db
        .insert("reallot", "CLAIMED", -120, Some(-10), 2, None, None)
        .await;
    let ra_live = db
        .insert("reallot", "CLAIMED", -120, Some(300), 1, None, None)
        .await;
    let ob_expired = db
        .insert("render", "CLAIMED", -110, Some(-5), 3, None, None)
        .await;
    let ob_live = db
        .insert("digest", "CLAIMED", -110, Some(300), 1, None, None)
        .await;
    let ho_expired = db
        .insert("holding", "CLAIMED", -130, Some(-20), 1, None, None)
        .await;

    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let ra = must_scoped(&db.pool, &["reallot"]);

    let before_ra = db.rows(&[ra_expired, ra_live, ho_expired]).await;
    assert_eq!(
        claim(&ob, 32).await,
        vec![ob_expired],
        "outbox store re-claims only its expired render row"
    );
    for (b, a) in before_ra
        .iter()
        .zip(db.rows(&[ra_expired, ra_live, ho_expired]).await.iter())
    {
        assert_untouched(b, a, "outbox store on expired foreign leases");
    }
    let live = db.row(ob_live).await;
    assert_eq!(live.state, "CLAIMED");

    let before_ho = db.row(ho_expired).await;
    assert_eq!(
        claim(&ra, 32).await,
        vec![ra_expired],
        "reallot store re-claims its expired row only"
    );
    let after = db.row(ra_expired).await;
    assert_eq!(after.state, "CLAIMED");
    let old = before_ra[0].claim_until.expect("seeded lease");
    assert!(
        after.claim_until.is_some_and(|u| u > old),
        "re-claimed reallot row must carry a new, later lease"
    );
    assert_untouched(
        &before_ho,
        &db.row(ho_expired).await,
        "reallot store on expired holding lease",
    );
    db.drop_schema().await;
}

/// AC6, R5: the U2.00j gate rule holds for a scoped store: a gated own-kind
/// row with NULL `gate_version` is skipped, later own rows are still claimed
/// in the same batch; ungated / `lks_group` / `internal` / versioned rows
/// are claimed.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h15_scoped_store_keeps_gate_rule() {
    let db = Sandbox::new("h15").await;
    let gated = db
        .insert("render", "NEW", -900, None, 0, Some("wa_jid"), None)
        .await;
    let gated_email = db
        .insert("reallot", "NEW", -890, None, 0, Some("email"), None)
        .await;
    let plain = db.new_row("render", -800).await;
    let lks = db
        .insert("digest", "NEW", -700, None, 0, Some("lks_group"), None)
        .await;
    let internal = db
        .insert("reminder", "NEW", -600, None, 0, Some("internal"), None)
        .await;
    let versioned = db
        .insert(
            "vault_deliver",
            "NEW",
            -500,
            None,
            0,
            Some("wa_jid"),
            Some(7),
        )
        .await;
    let ra_plain = db.new_row("reallot", -400).await;

    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let got = claim(&ob, 32).await;
    assert_eq!(
        got,
        vec![plain, lks, internal, versioned],
        "gated NULL-version row skipped, batch goes on"
    );
    let g = db.row(gated).await;
    assert_eq!(
        (g.state.as_str(), g.claim_until),
        ("NEW", None),
        "gated row stays NEW with no lease"
    );

    let ra = must_scoped(&db.pool, &["reallot"]);
    assert_eq!(
        claim(&ra, 32).await,
        vec![ra_plain],
        "reallot store skips its gated row too"
    );
    let ge = db.row(gated_email).await;
    assert_eq!((ge.state.as_str(), ge.claim_until), ("NEW", None));
    db.drop_schema().await;
}

/// AC8, R6: a scoped `next_due` looks only at its own kinds' future `NEW`
/// rows; the unscoped one still sees every kind.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h16_scoped_next_due_ignores_other_kinds() {
    let db = Sandbox::new("h16").await;
    let soonest_wa = db.new_row("wa_reply", 2).await;
    let _holding = db.new_row("holding", 5).await;
    let reallot10 = db.new_row("reallot", 10).await;
    let render60 = db.new_row("render", 60).await;
    let _render90 = db.new_row("render", 90).await;
    // A claimed future reminder row is not NEW and must not count.
    let _ = db
        .insert("reminder", "CLAIMED", 20, Some(600), 1, None, None)
        .await;

    let micros = |r: RowState| r.due_at;
    let want_ra = micros(db.row(reallot10).await);
    let want_ob = micros(db.row(render60).await);
    let want_un = micros(db.row(soonest_wa).await);

    let ra = must_scoped(&db.pool, &["reallot"]);
    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let dg = must_scoped(&db.pool, &["digest"]);
    let un = PgOutboxStore::new(db.pool.clone());

    assert_eq!(
        next_due(&ra).await,
        Some(want_ra),
        "reallot store: the 10 s reallot row"
    );
    assert_eq!(
        next_due(&ob).await,
        Some(want_ob),
        "outbox store: the 60 s render row"
    );
    assert_eq!(
        next_due(&dg).await,
        None,
        "digest store: nothing of its kind is due"
    );
    assert_eq!(
        next_due(&un).await,
        Some(want_un),
        "unscoped store: earliest of any kind"
    );
    db.drop_schema().await;
}

/// R5: `limit == 0` on a scoped store returns nothing and changes nothing.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h17_scoped_limit_zero_claims_nothing() {
    let db = Sandbox::new("h17").await;
    let a = db.new_row("render", -10).await;
    let b = db.new_row("reallot", -10).await;
    let before = db.rows(&[a, b]).await;
    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    assert!(
        claim(&ob, 0).await.is_empty(),
        "limit 0 must return no rows"
    );
    for (x, y) in before.iter().zip(db.rows(&[a, b]).await.iter()) {
        assert_untouched(x, y, "limit 0");
    }
    db.drop_schema().await;
}

/// R7: `complete` is not kind-filtered: a reallot-scoped store completes a
/// render row the outbox store claimed.
#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_DB_URL"]
async fn cr070_h18_complete_is_not_kind_filtered() {
    let db = Sandbox::new("h18").await;
    let id = db.new_row("render", -10).await;
    let ob = must_scoped(&db.pool, &OUTBOX_KINDS);
    let ra = must_scoped(&db.pool, &["reallot"]);
    let mut out = Vec::new();
    ob.claim(8, LEASE, &mut out).await.expect("claim");
    assert_eq!(out.len(), 1, "outbox store claims the render row");
    let row_id = out[0].id;
    ra.complete(row_id)
        .await
        .unwrap_or_else(|e| panic!("complete through a reallot store: {e:?}"));
    assert_eq!(
        db.row(id).await.state,
        "DONE",
        "complete must not be kind-filtered"
    );
    db.drop_schema().await;
}
