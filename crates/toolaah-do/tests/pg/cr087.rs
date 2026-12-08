//! CR-087 (CR-082 (b)): rule 8 blocks on weight only, and the allotted amount, weight x (premium +
//! MCX) per trade rounded half-up to paise, feeds the non-blocking `invoice_amount_mismatch`
//! warning. The seeded trade is 300000 e4 at premium 1500 + MCX 9000000, so 270045000 paise.
//! CR-107: a missing rate gives the non-blocking `rate_missing` warning instead.

use std::sync::Arc;

use toolaah_do::checks::{
    DoChecks, DoFacts, DoFactsLookup, INVOICE_AMOUNT_MISMATCH, INVOICE_BARS_MISMATCH, RATE_MISSING,
    evaluate,
};
use toolaah_do::pg::{PgDoFactsLookup, PgDoService};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DoWarning, Error, ErrorCode,
    Source, WriteCtx,
};
use toolaah_types::{Money, Qty, TradeId, VaultId, Version};

use crate::adapters::{EventLedger, FakeAsks, FakeSettings, FixedClock, PgTestDb};
use crate::harness::{TestDb, test_db};
use crate::store::INVOICE_NO;

/// The seeded trade's allotted amount: (300000 x 9001500 + 5000) / 10000.
const ALLOTTED: i64 = 270_045_000;

/// A request for `trades` with a matching authority letter and presented collector (CR-086), so
/// rule 9 passes.
fn body(trades: &[i64]) -> DoCreate {
    DoCreate::new(
        trades.iter().map(|t| TradeId::new(*t)).collect(),
        VaultId::new(1),
    )
    .with_collector(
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

async fn facts(db: &TestDb, trades: &[i64]) -> DoFacts {
    let ids: Vec<TradeId> = trades.iter().map(|t| TradeId::new(*t)).collect();
    PgDoFactsLookup::new(db.pool.clone())
        .facts(&ids, VaultId::new(1))
        .await
        .unwrap()
}

async fn checks(db: &TestDb, trades: &[i64]) -> Result<Option<DoWarning>, Error> {
    DoChecks::new(PgDoFactsLookup::new(db.pool.clone()))
        .checks(&body(trades))
        .await
}

fn rule(res: &Result<Option<DoWarning>, Error>) -> &str {
    let e = res.as_ref().unwrap_err();
    assert_eq!((e.code, e.fields.len()), (ErrorCode::BlockedDo, 1), "{e:?}");
    e.fields[0].rule.as_ref()
}

/// `evaluate` on edited real facts, with the collector facts taken from [`body`] as
/// `DoChecks::checks` does.
fn evaluate_body(trades: &[i64], mut f: DoFacts) -> Result<Option<DoWarning>, Error> {
    let req = body(trades);
    f.expected_collector = req.authority_letter.clone();
    f.presented_collector = req.collector.clone();
    evaluate(&req, &f)
}

/// An issuer, party and priced trade with allotted bar `B1`/300000, and invoice [`INVOICE_NO`] on
/// its booking with bar `B1`/300000 and `net_paise` `net`.
async fn seeded(name: &str, net: i64) -> Option<(TestDb, i64, i64)> {
    let db = test_db(name).await?;
    let issuer = db.seed_issuer().await;
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    db.set_bar_no(bar, "B1").await;
    db.seed_invoice_bars(
        INVOICE_NO,
        party,
        Some(t),
        &format!(r#"{{"net_paise":{net}}}"#),
        &[("B1", 300_000)],
    )
    .await;
    Some((db, issuer, t))
}

async fn set_rates(db: &TestDb, trade: i64, premium: Option<i64>, mcx: Option<i64>) {
    sqlx::query("UPDATE trade SET premium_paise = $2, mcx_paise = $3 WHERE id = $1")
        .bind(trade)
        .bind(premium)
        .bind(mcx)
        .execute(&db.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn cr087_facts_carry_allotted_amount_and_invoice_net() {
    let Some((db, _issuer, t)) = seeded("cr087_facts", ALLOTTED + 101).await else {
        return;
    };
    let f = facts(&db, &[t]).await;
    let a = f.allotment.unwrap();
    assert_eq!(
        (a.qty, a.amount),
        (Qty::from_e4(300_000), Some(Money::from_paise(ALLOTTED)))
    );
    let inv = f.invoice.unwrap();
    assert_eq!(inv.totals.qty, Qty::from_e4(300_000));
    assert_eq!(inv.totals.amount, Money::from_paise(ALLOTTED + 101));
    db.drop_schema().await;
}

/// Each trade is rounded before the sum: two 1 e4 bars at rate 5000 are 1 paise each (2 in all),
/// where rounding the summed weight would give 1.
#[tokio::test]
async fn cr087_allotted_amount_rounds_per_trade() {
    let Some(db) = test_db("cr087_round").await else {
        return;
    };
    let party = db.seed_party().await;
    let t1 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let t2 = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    for t in [t1, t2] {
        set_rates(&db, t, Some(1000), Some(4000)).await;
        db.seed_alloc(t, 1, "COMMITTED").await;
    }
    // A reversed bar is not allotted and adds nothing.
    db.seed_alloc(t1, 100_000, "REVERSED").await;
    let a = facts(&db, &[t1, t2]).await.allotment.unwrap();
    assert_eq!(
        (a.qty, a.amount),
        (Qty::from_e4(2), Some(Money::from_paise(2)))
    );
    // Rate 4999: 0.4999 paise rounds down to 0.
    set_rates(&db, t2, Some(999), Some(4000)).await;
    let a = facts(&db, &[t1, t2]).await.allotment.unwrap();
    assert_eq!(a.amount, Some(Money::from_paise(1)));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr087_non_zero_net_passes_rule_8() {
    let Some((db, _issuer, t)) = seeded("cr087_rule8", ALLOTTED + 101).await else {
        return;
    };
    // Past rules 7 and 8 and, with the matching collector, rule 9: the 101 paise is only a warning.
    let want = DoWarning::new(
        INVOICE_AMOUNT_MISMATCH,
        Money::from_paise(ALLOTTED + 101),
        Money::from_paise(ALLOTTED),
    );
    assert_eq!(checks(&db, &[t]).await, Ok(Some(want)));
    db.drop_schema().await;
}

#[tokio::test]
async fn cr087_warning_only_over_100_paise() {
    let Some((db, _issuer, t)) = seeded("cr087_warn", ALLOTTED).await else {
        return;
    };
    let f = facts(&db, &[t]).await;
    for (net, warn) in [
        (ALLOTTED + 101, true),
        (ALLOTTED + 100, false),
        (ALLOTTED - 99, false),
        (ALLOTTED - 100, false),
        (ALLOTTED - 101, true),
        (ALLOTTED, false),
    ] {
        let mut f = f.clone();
        f.invoice.as_mut().unwrap().totals.amount = Money::from_paise(net);
        let want = warn.then(|| {
            DoWarning::new(
                INVOICE_AMOUNT_MISMATCH,
                Money::from_paise(net),
                Money::from_paise(ALLOTTED),
            )
        });
        assert_eq!(evaluate_body(&[t], f), Ok(want), "net {net}");
    }
    db.drop_schema().await;
}

/// The same check against invoices actually stored with each net.
#[tokio::test]
async fn cr087_stored_nets_101_100_minus_99() {
    for (name, net, warn) in [
        ("cr087_net101", ALLOTTED + 101, true),
        ("cr087_net100", ALLOTTED + 100, false),
        ("cr087_netm99", ALLOTTED - 99, false),
    ] {
        let Some((db, _issuer, t)) = seeded(name, net).await else {
            return;
        };
        let got = checks(&db, &[t]).await;
        assert_eq!(got.map(|w| w.is_some()), Ok(warn), "net {net}");
        db.drop_schema().await;
    }
}

#[tokio::test]
async fn cr087_pack_succeeds_with_warning_net() {
    let Some((db, issuer, t)) = seeded("cr087_pack", ALLOTTED + 101).await else {
        return;
    };
    let svc: Arc<dyn DoService> = Arc::new(PgDoService::new(
        db.pool.clone(),
        Arc::new(PgTestDb(db.pool.clone())),
        Arc::new(EventLedger::default()),
        Arc::new(FakeAsks),
        Arc::new(FixedClock),
        Arc::new(FakeSettings::new(Some(issuer))),
    ));
    // Every check passes, with the warning; pack then succeeds end to end.
    assert_eq!(
        svc.checks(&body(&[t])).await.unwrap().map(|w| w.name),
        Some(INVOICE_AMOUNT_MISMATCH)
    );
    let r = svc
        .pack(&WriteCtx::new(Source::Ui, "ui"), body(&[t]))
        .await
        .unwrap();
    assert_eq!(r.version, Version::INITIAL);
    assert_eq!(db.counts().await, (1, 1, 1));
    db.drop_schema().await;
}

/// CR-107: a missing rate leaves the amount unknown, so `checks` warns `rate_missing` with no
/// allotted amount, and pack (which re-runs the checks under the trade lock, CR-094) still packs.
#[tokio::test]
async fn cr107_missing_rate_warns_no_block() {
    let cases = [
        ("cr107_norate_m", Some(1500), None),
        ("cr107_norate_p", None, Some(9_000_000)),
        ("cr107_norate_pm", None, None),
    ];
    for (name, premium, mcx) in cases {
        let Some((db, issuer, t)) = seeded(name, ALLOTTED + 101).await else {
            return;
        };
        set_rates(&db, t, premium, mcx).await;
        let f = facts(&db, &[t]).await;
        assert_eq!(f.allotment.as_ref().unwrap().amount, None);
        assert_eq!(f.allotment.as_ref().unwrap().qty, Qty::from_e4(300_000));
        let want = DoWarning::without_allotted(RATE_MISSING, Money::from_paise(ALLOTTED + 101));
        assert_eq!(checks(&db, &[t]).await, Ok(Some(want)), "{name}");
        assert_eq!(evaluate_body(&[t], f), Ok(Some(want)), "{name}");
        let svc: Arc<dyn DoService> = Arc::new(PgDoService::new(
            db.pool.clone(),
            Arc::new(PgTestDb(db.pool.clone())),
            Arc::new(EventLedger::default()),
            Arc::new(FakeAsks),
            Arc::new(FixedClock),
            Arc::new(FakeSettings::new(Some(issuer))),
        ));
        assert_eq!(svc.checks(&body(&[t])).await, Ok(Some(want)), "{name}");
        let r = svc
            .pack(&WriteCtx::new(Source::Ui, "ui"), body(&[t]))
            .await
            .unwrap();
        assert_eq!(r.version, Version::INITIAL, "{name}");
        assert_eq!(db.counts().await, (1, 1, 1), "{name}");
        db.drop_schema().await;
    }
}

/// A different invoice bar weight still blocks (rule 7 matches bars by `bar_no` and weight, so
/// the weight mismatch is caught there before rule 8); the amount plays no part.
#[tokio::test]
async fn cr087_weight_mismatch_still_blocks() {
    let Some(db) = test_db("cr087_weight").await else {
        return;
    };
    let party = db.seed_party().await;
    let t = db.seed_trade(party, "OPEN_PRICED", "{}").await;
    let bar = db.seed_alloc(t, 300_000, "COMMITTED").await;
    db.set_bar_no(bar, "B1").await;
    db.seed_invoice_bars(
        INVOICE_NO,
        party,
        Some(t),
        &format!(r#"{{"net_paise":{ALLOTTED}}}"#),
        &[("B1", 300_001)],
    )
    .await;
    assert_eq!(rule(&checks(&db, &[t]).await), INVOICE_BARS_MISMATCH);
    db.drop_schema().await;
}
