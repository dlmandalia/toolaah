//! CR-094: `pack` locks the trades, reads the facts and runs `evaluate` on the pack txn before any
//! other read, and a failing rule returns the preview's error with no insert.

use toolaah_do::checks::{
    Allotment, COLLECTOR_MISMATCH, DoFacts, INVOICE_BARS_MISMATCH, LinkedInvoice, LogisticsFirmId,
    Totals, TradeFacts, evaluate, set_request_collectors,
};
use toolaah_ports::{AadhaarLast4, Collector, DoCreate, Error, ErrorCode};
use toolaah_types::{BarId, IssuerId, Money, PartyId, Qty};

use crate::{FakeStore, Issuer, block_on, body, ctx, t, world};

/// A world with trade 1 on invoice 77.
fn seeded() -> (Issuer, FakeStore) {
    let (issuer, store, _) = world();
    store.trade(1, "GST/26-27/77");
    (issuer, store)
}

/// Facts for trade 1 with bar 1 allotted (amount `allotted`) and an invoice carrying bar
/// `invoice_bar` with net `net` paise; any bar but 1 fails rule 7.
fn facts(invoice_bar: i64, net: i64, allotted: Option<i64>) -> DoFacts {
    let qty = Qty::from_e4(1);
    DoFacts::new(
        vec![TradeFacts::new(
            t(1),
            true,
            IssuerId::new(1),
            PartyId::new(1),
            LogisticsFirmId::new(1),
        )],
        Some(Allotment::new(
            vec![BarId::new(1)],
            qty,
            allotted.map(Money::from_paise),
        )),
        Some(LinkedInvoice::new(
            "GST/26-27/77".to_owned(),
            vec![BarId::new(invoice_bar)],
            Totals::new(qty, Money::from_paise(net)),
        )),
        None,
        None,
    )
}

/// What `checks` returns for `req` on `f`: the collectors from the request, then `evaluate`.
fn preview(req: &DoCreate, mut f: DoFacts) -> Error {
    set_request_collectors(&mut f, req);
    evaluate(req, &f).unwrap_err()
}

#[test]
fn cr094_pack_runs_checks_first_and_in_order() {
    let (issuer, store) = seeded();
    block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    assert_eq!(
        store.calls(),
        [
            "open_pack",
            "facts",
            "replay",
            "invoice_no",
            "trade_terms",
            "number_state",
            "insert"
        ]
    );
    assert_eq!(store.writes(), 1);
}

#[test]
fn cr094_failing_rule_blocks_with_the_preview_error_and_no_insert() {
    let (issuer, store) = seeded();
    let bad = facts(2, 0, None);
    store.lock().facts = Some(bad.clone());
    let req = body(vec![t(1)]);
    let err = block_on(issuer.pack(&ctx(), req.clone())).unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(err.code.num(), 2006);
    let f: Vec<(&str, &str)> = err
        .fields
        .iter()
        .map(|f| (f.path.as_ref(), f.rule.as_ref()))
        .collect();
    assert_eq!(f, [("invoice.bars", INVOICE_BARS_MISMATCH)]);
    assert_eq!(err, preview(&req, bad));
    assert_eq!(store.calls(), ["open_pack", "facts"]);
    assert!(!store.calls().contains(&"insert"));
    assert_eq!(store.writes(), 0);
}

#[test]
fn cr094_collector_mismatch_blocks_in_pack() {
    let (issuer, store) = seeded();
    let mut req = body(vec![t(1)]);
    req.collector = Some(Collector::new(
        "Suresh Kumar".to_owned(),
        AadhaarLast4::parse("0912").unwrap(),
    ));
    let err = block_on(issuer.pack(&ctx(), req)).unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(err.fields.len(), 1);
    assert_eq!(
        (err.fields[0].path.as_ref(), err.fields[0].rule.as_ref()),
        ("collector", COLLECTOR_MISMATCH)
    );
    assert!(!format!("{err:?}").contains("0912"), "{err:?}");
    assert_eq!(store.calls(), ["open_pack", "facts"]);
    assert_eq!(store.writes(), 0);
}

#[test]
fn cr094_warning_does_not_block_pack() {
    let (issuer, store) = seeded();
    let warn = facts(1, 500, Some(100));
    let req = body(vec![t(1)]);
    let mut seen = warn.clone();
    set_request_collectors(&mut seen, &req);
    assert!(evaluate(&req, &seen).unwrap().is_some());
    store.lock().facts = Some(warn);
    block_on(issuer.pack(&ctx(), req)).unwrap();
    assert_eq!(store.calls().last(), Some(&"insert"));
    assert_eq!(store.writes(), 1);
}
