//! CR-082 DO-to-invoice link (ADR-024 amended 07-12 06:45): pack links one current invoice and
//! stamps `invoice.do_id`; unlinked and ambiguous block with the reason in the body; a second DO on
//! a linked invoice is the 2019 conflict (CR-095), with one alert event and one LKS outbox row; the
//! pack lock sequence follows `contracts/sql/lock_order.txt`.

use std::path::PathBuf;
use std::sync::Arc;

use toolaah_do::checks::{
    COLLECTOR_MISMATCH, DoChecks, INVOICE_AMOUNT_MISMATCH, INVOICE_BARS_MISMATCH, INVOICE_UNLINKED,
};
use toolaah_do::issue::{DoStore, Reissue};
use toolaah_do::pg::{
    DO_INVOICE_CONFLICT, INVOICE_AMBIGUOUS, OUTBOX_NOTIFY_LKS, PACK_LOCK_SEQUENCE, PgDoFactsLookup,
    PgDoService,
};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DoWarning, DocRef, Error,
    ErrorCode, Source, WriteCtx,
};
use toolaah_types::{TradeId, VaultId, Version};

use crate::adapters::{EventLedger, FakeAsks, FakeSettings, FixedClock, PgTestDb};
use crate::harness::{TestDb, test_db};
use crate::store::{INVOICE_NO, new_do_for, snapshot_for, store};

/// toolaah-docs' invoice statements, read as text (no crate dependency).
const DOCS_SQL: &str = include_str!("../../../toolaah-docs/src/invoice/sql.rs");

/// The string literal of `pub const <name>: &str` in [`DOCS_SQL`].
fn docs_sql(name: &str) -> String {
    let head = format!("pub const {name}: &str =");
    let rest = &DOCS_SQL[DOCS_SQL.find(&head).unwrap() + head.len()..];
    let open = rest.find('"').unwrap() + 1;
    let close = rest.find("\";").unwrap();
    rest[open..close].to_owned()
}

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

pub fn body(trades: &[i64]) -> DoCreate {
    DoCreate::new(
        trades.iter().map(|t| TradeId::new(*t)).collect(),
        VaultId::new(1),
    )
}

/// [`body`] with a matching collector and authority letter, so rule 9 passes in pack (CR-094).
pub fn pack_body(trades: &[i64]) -> DoCreate {
    body(trades).with_collector(
        Some(Collector::new(
            " ramesh kumar ".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
        )),
        Some(AuthorityLetter::new(
            "Ramesh  Kumar".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
            "AL-1".to_owned(),
        )),
    )
}

pub fn service(db: &TestDb, issuer: i64) -> Arc<dyn DoService> {
    Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        Arc::new(EventLedger::default()),
        Arc::new(FakeAsks),
        Arc::new(FixedClock),
        Arc::new(FakeSettings::new(Some(issuer))),
    ))
}

async fn checks(db: &TestDb, trades: &[i64]) -> Error {
    DoChecks::new(PgDoFactsLookup::new(db.pool.clone()))
        .checks(&body(trades))
        .await
        .unwrap_err()
}

pub fn rule(e: &Error) -> &str {
    assert_eq!(e.fields.len(), 1, "{e:?}");
    e.fields[0].rule.as_ref()
}

/// Issuer, party and a priced trade with one allotted bar `B1` of weight 300000.
pub async fn base(name: &str) -> Option<(TestDb, i64, i64, i64)> {
    let db = test_db(name).await?;
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    db.set_bar_no(bar, "B1").await;
    Some((db, issuer, party, t))
}

/// [`base`] plus invoice [`INVOICE_NO`] on the trade's booking with bar `B1`/300000, `net_paise` 0.
pub async fn linked(name: &str) -> Option<(TestDb, i64, i64, i64)> {
    let (db, issuer, party, t) = base(name).await?;
    let inv = db
        .seed_invoice_bars(
            INVOICE_NO,
            party,
            Some(t),
            r#"{"net_paise":0}"#,
            &[("B1", 300_000)],
        )
        .await;
    Some((db, issuer, t, inv))
}

#[tokio::test]
async fn cr082_link_happy_path() {
    let Some((db, issuer, t, inv)) = linked("cr082_happy").await else {
        return;
    };
    // Checks pass rules 6 (linked), 7 (bars) and 8 (totals); rule 9 has no collectors on main.
    assert_eq!(rule(&checks(&db, &[t]).await), COLLECTOR_MISMATCH);
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    assert_eq!(r.version, Version::INITIAL);
    assert_eq!(db.invoice_link(inv).await, (Some(r.id.get()), 3));
    assert_eq!(db.counts().await, (1, 1, 1));
    let number: String = sqlx::query_scalar("SELECT number FROM doc WHERE id = $1")
        .bind(r.id.get())
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(number, "77");
    // CR-094: no alert; the one event is the pack's `do_packed`.
    assert_eq!(db.alerts().await, (0, 1, 0));
    db.drop_schema().await;
}

/// One invoice by booking for one trade and by `invoice_line` for the other is one link.
#[tokio::test]
async fn cr082_invoice_line_covers_the_other_trade() {
    let Some((db, issuer, party, t1)) = base("cr082_line").await else {
        return;
    };
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let inv = db.seed_invoice(INVOICE_NO, party, Some(t1), "{}").await;
    db.seed_invoice_line(inv, t2).await;
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let got = s
        .invoice_no(&[TradeId::new(t1), TradeId::new(t2)])
        .await
        .unwrap();
    assert_eq!(got.as_deref(), Some(INVOICE_NO));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_no_invoice_blocks_and_writes_nothing() {
    let Some((db, issuer, _party, t)) = base("cr082_none").await else {
        return;
    };
    let err = service(&db, issuer)
        .pack(&ctx(), body(&[t]))
        .await
        .unwrap_err();
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_UNLINKED)
    );
    // CR-094: pack blocks in its re-run of the checks, with the preview's error.
    assert_eq!(err.detail, "DO check failed");
    let err = checks(&db, &[t]).await;
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_UNLINKED)
    );
    // The pack txn itself also refuses, and its doc rows roll back.
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let err = s
        .insert_do(&ctx(), new_do_for(t, "77", INVOICE_NO))
        .await
        .unwrap_err();
    assert_eq!(rule(&err), INVOICE_UNLINKED);
    assert_eq!(db.counts().await, (0, 0, 0));
    assert_eq!(db.alerts().await, (0, 0, 0));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_partial_link_blocks_like_no_invoice() {
    let Some((db, issuer, party, t1)) = base("cr082_partial").await else {
        return;
    };
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    db.seed_alloc(t2, 100, "COMMITTED").await;
    let inv = db.seed_invoice(INVOICE_NO, party, Some(t1), "{}").await;
    let err = service(&db, issuer)
        .pack(&ctx(), body(&[t1, t2]))
        .await
        .unwrap_err();
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_UNLINKED)
    );
    let err = checks(&db, &[t1, t2]).await;
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_UNLINKED)
    );
    assert_eq!(db.counts().await, (0, 0, 0));
    assert_eq!(db.invoice_link(inv).await, (None, 2));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_two_invoices_are_ambiguous() {
    let Some((db, issuer, party, t1)) = base("cr082_two").await else {
        return;
    };
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    db.seed_alloc(t2, 100, "COMMITTED").await;
    let a = db.seed_invoice(INVOICE_NO, party, Some(t1), "{}").await;
    let b = db.seed_invoice("GST/26-27/78", party, Some(t2), "{}").await;
    let err = service(&db, issuer)
        .pack(&ctx(), body(&[t1, t2]))
        .await
        .unwrap_err();
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_AMBIGUOUS)
    );
    assert_eq!(err.detail, "DO trades resolve to more than one invoice");
    let err = checks(&db, &[t1, t2]).await;
    assert_eq!(
        (err.code, rule(&err)),
        (ErrorCode::BlockedDo, INVOICE_AMBIGUOUS)
    );
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let mut nd = new_do_for(t1, "77", INVOICE_NO);
    nd.trade_ids.push(TradeId::new(t2));
    let err = s.insert_do(&ctx(), nd).await.unwrap_err();
    assert_eq!(rule(&err), INVOICE_AMBIGUOUS);
    assert_eq!(db.counts().await, (0, 0, 0));
    assert_eq!(
        (db.invoice_link(a).await, db.invoice_link(b).await),
        ((None, 2), (None, 2))
    );
    assert_eq!(db.alerts().await, (0, 0, 0));
    db.drop_schema().await;
}

/// The CR-082 link conflict: 2019 `INVOICE_STATE` (CR-095), detail `INVOICE_STATE: …`, rule
/// `do_invoice_conflict`.
pub fn assert_conflict(err: &Error) {
    assert_eq!(err.code, ErrorCode::InvoiceState);
    assert_eq!(err.code.num(), 2019);
    assert!(err.detail.starts_with("INVOICE_STATE"), "{}", err.detail);
    assert_eq!(rule(err), DO_INVOICE_CONFLICT);
}

/// CR-095: the invoice covers `t1` (booking) and `t2` (`invoice_line`); a DO of `[t1, t2]` is on
/// it, so a pack of `[t1]` alone is a genuinely different DO, not a replay: 2019 with one alert.
#[tokio::test]
async fn cr082_second_do_on_linked_invoice_is_conflict_with_one_alert() {
    let Some((db, issuer, party, t1)) = base("cr082_conflict").await else {
        return;
    };
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let inv = db
        .seed_invoice_bars(
            INVOICE_NO,
            party,
            Some(t1),
            r#"{"net_paise":0}"#,
            &[("B1", 300_000)],
        )
        .await;
    db.seed_invoice_line(inv, t2).await;
    let first = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t1, t2]))
        .await
        .unwrap();
    let linked_row = db.invoice_link(inv).await;
    assert_eq!(linked_row.0, Some(first.id.get()));
    let before = db.snapshot().await;
    let assets = db.pack_counts().await;
    assert_eq!(db.alerts().await, (0, 1, 0));

    // Through the service: the replay read finds a DO of other trades, so invoice_no sees the
    // link, before any write.
    let err = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t1]))
        .await
        .unwrap_err();
    assert_conflict(&err);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.invoice_link(inv).await, linked_row);
    let after_counts = db.pack_counts().await;
    assert_eq!(
        (after_counts.3, after_counts.4),
        (assets.3, assets.4),
        "no asset"
    );
    // Exactly one conflict event and one LKS outbox row; the other event is the first pack's.
    assert_eq!(db.alerts().await, (1, 2, 1));
    let (after, object): (String, String) = sqlx::query_as(
        "SELECT after::text, object_type || ':' || object_id FROM event \
         WHERE action = 'do_invoice_conflict'",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(object, format!("invoice:{inv}"));
    let want = format!(
        r#"{{"kind": "do_invoice_conflict", "invoice_id": {inv}, "invoice_no": "{INVOICE_NO}", "linked_do_id": {}, "trade_ids": [{t1}]}}"#,
        first.id.get()
    );
    let same: (bool, bool) =
        sqlx::query_as("SELECT $1::jsonb = $2::jsonb, (SELECT payload FROM outbox) = $2::jsonb")
            .bind(&after)
            .bind(&want)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(same, (true, true), "{after}");

    // Through the pack txn: the invoice step sees a DO already on it; the doc rows roll back.
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let err = s
        .insert_do(&ctx(), new_do_for(t1, "78", INVOICE_NO))
        .await
        .unwrap_err();
    assert_conflict(&err);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.invoice_link(inv).await, linked_row);
    assert_eq!(db.alerts().await, (2, 3, 2));
    db.drop_schema().await;
}

/// A snapshot whose `invoice_no` is not the locked invoice's number is the conflict.
#[tokio::test]
async fn cr082_snapshot_number_mismatch_is_conflict() {
    let Some((db, issuer, t, inv)) = linked("cr082_snapno").await else {
        return;
    };
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let err = s
        .insert_do(&ctx(), new_do_for(t, "77", "GST/26-27/99"))
        .await
        .unwrap_err();
    assert_conflict(&err);
    assert_eq!(db.counts().await, (0, 0, 0));
    assert_eq!(db.invoice_link(inv).await, (None, 2));
    assert_eq!(db.alerts().await, (1, 1, 1));
    db.drop_schema().await;
}

/// A second CURRENT invoice on the same `do_id` is `23505 uq_inv_live_do` (classify maps it to the
/// conflict: `pg::error` unit test `cr082_live_do_unique_is_invoice_state_conflict`).
#[tokio::test]
async fn cr082_second_current_same_do_id_is_23505() {
    let Some((db, issuer, t, _inv)) = linked("cr082_23505").await else {
        return;
    };
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    let party = db.seed_party().await;
    let id = db.seed_received_invoice("GST/26-27/80", party, "{}").await;
    sqlx::query("UPDATE invoice SET do_id = $2, version = version + 1 WHERE id = $1")
        .bind(id)
        .bind(r.id.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let err = sqlx::query(
        "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, \
         issued_at = clock_timestamp(), version = version + 1 WHERE id = $1",
    )
    .bind(id)
    .execute(&db.pool)
    .await
    .unwrap_err();
    let pg = err.as_database_error().unwrap();
    assert_eq!(
        (pg.code().as_deref(), pg.constraint()),
        (Some("23505"), Some("uq_inv_live_do"))
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_concurrent_pack_race_one_winner() {
    let Some((db, issuer, t, inv)) = linked("cr082_race").await else {
        return;
    };
    let (s1, s2) = (
        store(&db, FakeSettings::new(Some(issuer))),
        store(&db, FakeSettings::new(Some(issuer))),
    );
    let c = ctx();
    let (a, b) = tokio::join!(
        s1.insert_do(&c, new_do_for(t, "77", INVOICE_NO)),
        s2.insert_do(&c, new_do_for(t, "78", INVOICE_NO)),
    );
    let (win, lose) = match (a, b) {
        (Ok(w), Err(l)) | (Err(l), Ok(w)) => (w, l),
        other => panic!("exactly one pack must win: {other:?}"),
    };
    assert_conflict(&lose);
    assert_eq!(db.counts().await, (1, 1, 1));
    assert_eq!(db.invoice_link(inv).await, (Some(win.id.get()), 3));
    assert_eq!(db.alerts().await.0, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_supersede_inherits_do_id() {
    let Some((db, issuer, t, old)) = linked("cr082_supersede").await else {
        return;
    };
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    let party: i64 = sqlx::query_scalar("SELECT party_id FROM invoice WHERE id = $1")
        .bind(old)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let new: i64 = sqlx::query_scalar(
        "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id) \
         VALUES (1, 'GST/26-27/81', '2026-27', 'RECEIVED', false, $1, $2) RETURNING id",
    )
    .bind(party)
    .bind(t)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let (cas1, cas2) = (
        docs_sql("INVOICE_SUPERSEDE_OLD_CAS"),
        docs_sql("INVOICE_CURRENT_NEW_CAS"),
    );
    let mut tx = db.pool.begin().await.unwrap();
    let n1 = sqlx::query(sqlx::AssertSqlSafe(cas1))
        .bind(old)
        .bind(new)
        .bind(3_i32)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    let n2 = sqlx::query(sqlx::AssertSqlSafe(cas2))
        .bind(new)
        .bind(old)
        .bind(old)
        .bind(1_i32)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    tx.commit().await.unwrap();
    assert_eq!((n1, n2), (1, 1));
    let (status, do_id): (String, Option<i64>) =
        sqlx::query_as("SELECT status, do_id FROM invoice WHERE id = $1")
            .bind(new)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!((status.as_str(), do_id), ("CURRENT", Some(r.id.get())));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr082_rk_reissue_never_relinks() {
    let Some((db, issuer, t, inv)) = linked("cr082_rk").await else {
        return;
    };
    let r = service(&db, issuer)
        .pack(&ctx(), pack_body(&[t]))
        .await
        .unwrap();
    let before = db.invoice_link(inv).await;
    let s = store(&db, FakeSettings::new(Some(issuer)));
    let r2 = s
        .reissue_do(
            &ctx(),
            Reissue {
                doc: r,
                burned: "77".to_string(),
                base_number: "77".to_string(),
                revision: 1,
                number: "77-R1".to_string(),
                snapshot: snapshot_for(t, INVOICE_NO),
            },
        )
        .await
        .unwrap();
    assert_eq!(r2, DocRef::new(r.id, Version::new(2)));
    assert_eq!(db.invoice_link(inv).await, before);
    assert_eq!(before, (Some(r.id.get()), 3));
    db.drop_schema().await;
}

/// Bars: exact match passes rule 7; wrong `bar_no`, wrong weight, two allotted bars sharing the
/// invoice's `bar_no`, and no `invoice_bar` rows each fail it.
#[tokio::test]
async fn cr082_bars_match_and_mismatch() {
    let Some(db) = test_db("cr082_bars").await else {
        return;
    };
    let party = db.seed_party().await;
    // (allotted (bar_no, weight), invoice bars, expected rule)
    type Bars = &'static [(&'static str, i64)];
    let cases: [(Bars, Bars, &str); 5] = [
        (&[("B1", 300_000)], &[("B1", 300_000)], COLLECTOR_MISMATCH),
        (
            &[("B1", 300_000)],
            &[("B2", 300_000)],
            INVOICE_BARS_MISMATCH,
        ),
        (
            &[("B1", 300_000)],
            &[("B1", 300_001)],
            INVOICE_BARS_MISMATCH,
        ),
        (
            &[("B1", 300_000), ("B1", 300_000)],
            &[("B1", 300_000)],
            INVOICE_BARS_MISMATCH,
        ),
        (&[("B1", 300_000)], &[], INVOICE_BARS_MISMATCH),
    ];
    for (i, (allotted, bars, want)) in cases.into_iter().enumerate() {
        let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
        for (no, w) in allotted {
            let bar = db.seed_alloc(t, *w, "COMMITTED").await;
            db.set_bar_no(bar, no).await;
        }
        // Rule 8 compares weight only (CR-087), so only rule 7 decides.
        db.seed_invoice_bars(
            &format!("GST/26-27/9{i}"),
            party,
            Some(t),
            r#"{"net_paise":0}"#,
            bars,
        )
        .await;
        assert_eq!(rule(&checks(&db, &[t]).await), want, "case {i}");
    }
    db.drop_schema().await;
}

/// Totals: `qty` is the sum of `weight_e4`, `amount` is `payload.net_paise`; a missing or
/// non-integer `net_paise` is `INTERNAL`.
#[tokio::test]
async fn cr082_totals_from_bars_and_net_paise() {
    let Some((db, _issuer, party, t)) = base("cr082_totals").await else {
        return;
    };
    db.seed_invoice_bars(
        INVOICE_NO,
        party,
        Some(t),
        r#"{"net_paise":5}"#,
        &[("B1", 300_000)],
    )
    .await;
    // Rule 8 compares weight only (CR-087): net 5 paise passes it, and with a matching collector
    // and authority letter (CR-086) every check passes, with the amount warning (5 vs 270045000).
    let req = body(&[t]).with_collector(
        Some(Collector::new(
            " ramesh kumar ".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
        )),
        Some(AuthorityLetter::new(
            "Ramesh  Kumar".to_owned(),
            AadhaarLast4::parse("0912").unwrap(),
            "AL-1".to_owned(),
        )),
    );
    let warning = DoChecks::new(PgDoFactsLookup::new(db.pool.clone()))
        .checks(&req)
        .await
        .unwrap();
    assert_eq!(
        warning,
        Some(DoWarning::new(
            INVOICE_AMOUNT_MISMATCH,
            toolaah_types::Money::from_paise(5),
            toolaah_types::Money::from_paise(270_045_000)
        ))
    );
    let facts = toolaah_do::checks::DoFactsLookup::facts(
        &PgDoFactsLookup::new(db.pool.clone()),
        &[TradeId::new(t)],
        VaultId::new(1),
    )
    .await
    .unwrap();
    let inv = facts.invoice.unwrap();
    assert_eq!(inv.invoice_no, INVOICE_NO);
    assert_eq!(
        inv.totals,
        toolaah_do::checks::Totals::new(
            toolaah_types::Qty::from_e4(300_000),
            toolaah_types::Money::from_paise(5)
        )
    );
    for (no, payload) in [
        ("GST/26-27/97", "{}"),
        ("GST/26-27/98", r#"{"net_paise":"1.5"}"#),
    ] {
        let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
        db.seed_alloc(t2, 1, "COMMITTED").await;
        db.seed_invoice(no, party, Some(t2), payload).await;
        let err = checks(&db, &[t2]).await;
        assert_eq!(err.code, ErrorCode::Internal, "{payload}");
    }
    db.drop_schema().await;
}

/// `contracts/sql/lock_order.txt`, read at run time.
fn lock_order() -> Vec<String> {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let text = std::fs::read_to_string(dir.join("../../contracts/sql/lock_order.txt")).unwrap();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// First table and whether the statement is an UPDATE / a FOR UPDATE.
fn table_of(stmt: &str) -> (String, bool, bool) {
    let words: Vec<&str> = stmt.split_whitespace().collect();
    let after = |key: &str| {
        let i = words
            .iter()
            .position(|w| w.eq_ignore_ascii_case(key))
            .unwrap();
        words[i + 1].to_owned()
    };
    let upper = stmt.to_ascii_uppercase();
    match words[0].to_ascii_uppercase().as_str() {
        "SELECT" => (after("FROM"), false, upper.contains(" FOR UPDATE")),
        "INSERT" => (after("INTO"), false, false),
        "UPDATE" => (words[1].to_owned(), true, false),
        other => panic!("not a pack statement: {other}"),
    }
}

/// No DB: every pack statement's first table never goes to a lower F8 slot, except the final
/// `invoice` UPDATE, a re-touch of the row locked earlier. `do_number` is the `lock_order.txt`
/// entry right after `series` (CR-095).
#[test]
fn cr082_pack_lock_sequence_follows_lock_order() {
    let order = lock_order();
    let slot = |t: &str| {
        order
            .iter()
            .position(|o| o == t)
            .unwrap_or_else(|| panic!("{t} not in lock_order.txt"))
    };
    let mut high = 0;
    let mut locked: Vec<String> = Vec::new();
    for (i, stmt) in PACK_LOCK_SEQUENCE.iter().enumerate() {
        assert!(!stmt.to_ascii_uppercase().contains("FOR SHARE"), "{stmt}");
        let (table, update, for_update) = table_of(stmt);
        if update && locked.contains(&table) {
            assert_eq!(
                i,
                PACK_LOCK_SEQUENCE.len() - 1,
                "only the final stamp re-touches"
            );
            continue;
        }
        let at = slot(&table);
        assert!(
            at >= high,
            "step {i}: {table} (slot {at}) after slot {high}"
        );
        high = at;
        if for_update {
            locked.push(table);
        }
    }
    let tables: Vec<String> = PACK_LOCK_SEQUENCE.iter().map(|s| table_of(s).0).collect();
    assert_eq!(
        tables,
        [
            "trade",
            "doc",
            "doc_version",
            "invoice",
            "series",
            "series",
            "do_number",
            "invoice"
        ]
    );
    let trade = PACK_LOCK_SEQUENCE[0];
    assert!(
        trade.contains("FOR UPDATE") && trade.contains("ORDER BY id"),
        "{trade}"
    );
}

/// No DB: the alert's outbox statement is a byte-for-byte copy of toolaah-docs' LKS notice.
#[test]
fn cr082_outbox_statement_is_the_docs_copy() {
    assert_eq!(OUTBOX_NOTIFY_LKS, docs_sql("OUTBOX_NOTIFY_LKS"));
}
